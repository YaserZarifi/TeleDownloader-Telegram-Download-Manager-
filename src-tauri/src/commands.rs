//! The `#[tauri::command]` surface — the contract in Plan.md §9, kept
//! one-to-one with `src/lib/ipc.ts`.
//!
//! Every command returns `Result<T, String>`: Tauri rejects the JS promise with
//! that string, and `ipc.ts` turns it into a displayable `IpcError`. Errors are
//! formatted with `{:#}` so anyhow's context chain survives ("could not create
//! D:\...: access denied" rather than bare "access denied").
//!
//! Nothing here ever returns a session key, an api_hash, or a 2FA password.

use std::sync::Arc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::model::{
    AuthState, ChannelInfo, EnqueueResult, Job, MediaFilter, MediaPage, QrLogin, Settings, EV_AUTH,
};
use crate::store;
use crate::telegram::{channel, download::Engine, Telegram};

pub struct AppState {
    pub tg: Arc<Telegram>,
    pub engine: Arc<Engine>,
}

/// `anyhow::Error` → a message the UI can show.
fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[derive(Debug, Deserialize, Serialize)]
pub struct LatestRelease {
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub html_url: String,
}

const RELEASE_API: &str = "https://api.github.com/repos/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/releases/latest";
const RELEASE_PAGE: &str = "https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/releases/latest";

/// Fetch release information outside the WebView. If the API host is blocked,
/// GitHub's regular release page still redirects to the latest published tag.
#[tauri::command]
pub async fn get_latest_release() -> Result<LatestRelease, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("TeleWire/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(err)?;

    let api_result = async {
        let response = client
            .get(RELEASE_API)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(err)?
            .error_for_status()
            .map_err(err)?;
        response.json::<LatestRelease>().await.map_err(err)
    }
    .await;

    if let Ok(release) = api_result {
        if let Ok(url) = reqwest::Url::parse(&release.html_url) {
            if url.scheme() == "https" && url.host_str() == Some("github.com") {
                return Ok(release);
            }
        }
    }

    let response = client
        .get(RELEASE_PAGE)
        .send()
        .await
        .map_err(|_| "Could not reach GitHub's release API or releases page".to_owned())?
        .error_for_status()
        .map_err(|_| "GitHub's release API and releases page are unavailable".to_owned())?;
    let url = response.url().clone();
    if url.scheme() != "https" || url.host_str() != Some("github.com") {
        return Err("GitHub redirected to an unexpected release address".to_owned());
    }
    let segments: Vec<_> = url.path_segments().into_iter().flatten().collect();
    let tag_name = segments
        .windows(2)
        .find(|pair| pair[0] == "tag")
        .map(|pair| pair[1])
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| "GitHub did not redirect to a published release".to_owned())?;

    Ok(LatestRelease {
        tag_name: tag_name.to_owned(),
        name: None,
        body: Some("Release notes are available on the GitHub release page.".to_owned()),
        html_url: url.to_string(),
    })
}

/// Push auth transitions to the UI as well as returning them, so a state change
/// triggered from the backend (a revoked session, say) reaches the window even
/// when nothing called a command.
async fn broadcast(app: &AppHandle, state: &AuthState) {
    let _ = app.emit(EV_AUTH, state);
}

/* ------------------------------------------------------------------ auth */

#[tauri::command]
pub async fn get_auth_state(state: State<'_, AppState>) -> Result<AuthState, String> {
    Ok(state.tg.state().await)
}

#[tauri::command]
pub async fn login_qr(state: State<'_, AppState>) -> Result<QrLogin, String> {
    state.tg.qr_login().await.map_err(err)
}

#[tauri::command]
pub async fn login_cancel(state: State<'_, AppState>) -> Result<AuthState, String> {
    state.tg.cancel_login().await.map_err(err)
}

#[tauri::command]
pub async fn login_start(
    state: State<'_, AppState>,
    phone: String,
) -> Result<AuthState, String> {
    state.tg.start_login(phone.trim()).await.map_err(err)
}

#[tauri::command]
pub async fn login_submit_code(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
) -> Result<AuthState, String> {
    let next = state.tg.submit_code(code.trim()).await.map_err(err)?;
    broadcast(&app, &next).await;
    Ok(next)
}

#[tauri::command]
pub async fn login_submit_password(
    app: AppHandle,
    state: State<'_, AppState>,
    password: String,
) -> Result<AuthState, String> {
    // Not trimmed: leading/trailing spaces are legitimate password characters.
    let next = state.tg.submit_password(&password).await.map_err(err)?;
    broadcast(&app, &next).await;
    Ok(next)
}

#[tauri::command]
pub async fn logout(app: AppHandle, state: State<'_, AppState>) -> Result<AuthState, String> {
    let next = state.tg.logout().await.map_err(err)?;
    broadcast(&app, &next).await;
    Ok(next)
}

/* -------------------------------------------------------------- channels */

#[tauri::command]
pub async fn list_dialogs(state: State<'_, AppState>) -> Result<Vec<ChannelInfo>, String> {
    let client = state.tg.client().await.map_err(err)?;
    channel::list_dialogs(&state.tg, &client).await.map_err(err)
}

#[tauri::command]
pub async fn resolve_channel(
    state: State<'_, AppState>,
    query: String,
) -> Result<ChannelInfo, String> {
    let client = state.tg.client().await.map_err(err)?;
    channel::resolve(&state.tg, &client, &query).await.map_err(err)
}

/// Lazily-fetched chat avatar, cached in the client so the rail can request one
/// per visible row without refetching on every scroll.
#[tauri::command]
pub async fn get_chat_photo(
    state: State<'_, AppState>,
    channel_id: i64,
) -> Result<Option<String>, String> {
    if let Some(cached) = state.tg.cached_photo(channel_id).await {
        return Ok(cached);
    }
    let client = state.tg.client().await.map_err(err)?;
    // A chat with no avatar caches as `None` so it is asked for exactly once.
    let photo = channel::photo_for(&client, channel_id, &state.tg)
        .await
        .unwrap_or(None);
    state.tg.cache_photo(channel_id, photo.clone()).await;
    Ok(photo)
}

#[tauri::command]
pub async fn list_media(
    state: State<'_, AppState>,
    channel_id: i64,
    offset_id: i32,
    limit: usize,
    filter: MediaFilter,
) -> Result<MediaPage, String> {
    let client = state.tg.client().await.map_err(err)?;
    let peer = state
        .tg
        .peer(channel_id)
        .await
        .ok_or_else(|| "That channel is no longer open. Select it again.".to_string())?;
    channel::list_media(&client, peer, offset_id, limit, filter)
        .await
        .map_err(err)
}

/// Fetch a small thumbnail only when a grid tile is visible and the message
/// did not already include an inline preview.
#[tauri::command]
pub async fn get_media_thumbnail(
    state: State<'_, AppState>,
    channel_id: i64,
    message_id: i32,
) -> Result<Option<String>, String> {
    let client = state.tg.client().await.map_err(err)?;
    let peer = state
        .tg
        .peer(channel_id)
        .await
        .ok_or_else(|| "That channel is no longer open. Select it again.".to_string())?;
    channel::thumbnail_for_message(&client, peer, message_id)
        .await
        .map_err(err)
}

/* ------------------------------------------------------------- downloads */

#[tauri::command]
pub async fn enqueue_download(
    state: State<'_, AppState>,
    channel_id: i64,
    message_ids: Vec<i32>,
) -> Result<EnqueueResult, String> {
    // The engine needs a channel name for the folder layout; it is cheaper to
    // look it up here than to thread it through the UI payload.
    let title = state
        .tg
        .channel_title(channel_id)
        .await
        .unwrap_or_else(|| "Telegram".to_string());
    state
        .engine
        .enqueue(channel_id, title, message_ids)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn pause_download(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.engine.pause(&job_id).await.map_err(err)
}

#[tauri::command]
pub async fn resume_download(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.engine.resume(&job_id).await.map_err(err)
}

#[tauri::command]
pub async fn cancel_download(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.engine.cancel(&job_id).await.map_err(err)
}

#[tauri::command]
pub async fn retry_download(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.engine.retry(&job_id).await.map_err(err)
}

#[tauri::command]
pub async fn pause_all_downloads(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.pause_all().await.map_err(err)
}

#[tauri::command]
pub async fn resume_all_downloads(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.resume_all().await.map_err(err)
}

#[tauri::command]
pub async fn retry_failed_downloads(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.retry_all().await.map_err(err)
}

#[tauri::command]
pub async fn prioritize_download(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.engine.prioritize(&job_id).await.map_err(err)
}

#[tauri::command]
pub async fn list_jobs(state: State<'_, AppState>) -> Result<Vec<Job>, String> {
    state.engine.list().await.map_err(err)
}

/// Temporarily allow a completed, app-managed media file through Tauri's asset
/// protocol so the built-in WebView image/video player can display it.
#[tauri::command]
pub async fn allow_media_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
) -> Result<String, String> {
    let job = state
        .engine
        .list()
        .await
        .map_err(err)?
        .into_iter()
        .find(|job| job.id == job_id)
        .ok_or_else(|| "That download is no longer in the transfer history.".to_owned())?;
    if job.state != crate::model::JobState::Done {
        return Err("Finish the download before opening its media preview.".to_owned());
    }
    let path = std::path::Path::new(&job.dest_path);
    let extension = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "ts" | "flv" | "wmv"
            | "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "avif"
    ) {
        return Err("This file type cannot be previewed in TeleWire.".to_owned());
    }
    if !path.is_file() {
        return Err("The completed media file is no longer in its download folder.".to_owned());
    }
    app.asset_protocol_scope().allow_file(path).map_err(err)?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn clear_finished(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.clear_finished().await.map_err(err)
}

/* ---------------------------------------------------------------- system */

#[tauri::command]
pub async fn get_settings() -> Result<Settings, String> {
    Ok(store::load_settings())
}

#[tauri::command]
pub async fn set_settings(settings: Settings) -> Result<Settings, String> {
    store::save_settings(&settings).map_err(err)
}

#[tauri::command]
pub async fn pick_directory(app: AppHandle) -> Result<Option<String>, String> {
    // The dialog plugin is callback-based; bridge it onto the async command.
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |path| {
        let _ = tx.send(path);
    });
    let picked = rx
        .await
        .map_err(|_| "The folder picker closed unexpectedly.".to_string())?;
    Ok(picked.map(|p| p.to_string()))
}

#[tauri::command]
pub async fn reveal_in_folder(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().reveal_item_in_dir(&path).map_err(err)
}

#[tauri::command]
pub async fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    // Only ever called with the my.telegram.org link from the login screen.
    // Refusing anything non-https keeps a compromised frontend from turning
    // this into a launcher for arbitrary local programs.
    if !url.starts_with("https://") {
        return Err("Refusing to open a non-HTTPS link.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(err)
}
