//! The chunked, parallel, crash-safe download engine (Plan.md §11).
//!
//! Shape of one transfer:
//!
//! ```text
//!   file size ──► chunk plan (512 KiB units) ──► shared pending queue
//!                                                      │
//!            ┌────────────┬────────────┬───────────────┤  workers pull
//!         worker 0     worker 1     worker 2  …        ▼  the next index
//!            │            │            │
//!            └──── seek + write into <name>.part ──────┘
//!                          │
//!                   manifest.json (which chunks are confirmed on disk)
//!                          │
//!            all chunks done ──► verify length ──► rename to <name>
//! ```
//!
//! Four design points worth stating, because each replaces an obvious-but-worse
//! alternative:
//!
//! 1. **A shared queue of chunk indices *is* the work-stealing scheme** (§11.5).
//!    Statically slicing the file into N ranges makes the whole job wait on its
//!    slowest range. Here a slow connection simply takes fewer chunks, and the
//!    tail of the file is picked up by whichever worker is free.
//! 2. **Chunks are a fixed 512 KiB at 512 KiB-aligned offsets**, including the
//!    final short one. Telegram requires `limit` to divide 1 MiB, `offset` to be
//!    a multiple of 4 KiB, and a request never to straddle a 1 MiB boundary;
//!    512 KiB alignment satisfies all three by construction, and the server
//!    simply returns fewer bytes at end-of-file.
//! 3. **The manifest is the source of truth for resume** (§11.7). It records
//!    only chunks whose bytes are already flushed to the `.part` file, so a
//!    kill -9 at any instant can at worst lose the in-flight chunks, never
//!    corrupt the ones it claims.
//! 4. **The real name only ever appears on a complete file** (§11.2). Everything
//!    happens on `.part`, and the rename is the last step after a length check.

use anyhow::{anyhow, Context, Result};
use grammers_client::media::Downloadable;
use grammers_client::{Client, InvocationError};
use grammers_session::types::PeerRef;
use grammers_tl_types as tl;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

mod concurrency;
mod history;

use super::{friendly, Telegram};
use crate::model::{
    EnqueueResult, FolderOrganization, Job, JobState, ProgressBatch, ProgressEntry, Settings, EV_JOB, EV_PROGRESS,
};
use crate::store;
use concurrency::WorkerTuner;

/// 512 KiB — grammers' own `MAX_CHUNK_SIZE`, and the largest value that keeps
/// every request inside a single 1 MiB window.
const CHUNK: u64 = 512 * 1024;
/// Hard ceiling on worker slots, independent of the user's setting.
const MAX_SLOTS: usize = 16;
/// §11.9 — batch progress to the UI instead of emitting per chunk.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);
/// How often the adaptive controller re-evaluates worker count.
const PROBE_INTERVAL: Duration = Duration::from_millis(2200);

/* ------------------------------------------------------------- manifest */

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    size: u64,
    chunk: u64,
    /// Indices of chunks confirmed written to the `.part` file.
    done: Vec<u32>,
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn manifest_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part.manifest.json");
    PathBuf::from(s)
}

/// Load the resume set, but only if it demonstrably describes *this* file:
/// same size, same chunking, and a `.part` already preallocated to full length.
/// Anything else is discarded rather than risking a silently corrupt merge.
async fn load_manifest(dest: &Path, size: u64) -> Vec<u32> {
    let mpath = manifest_path(dest);
    let ppath = part_path(dest);
    let Ok(text) = tokio::fs::read_to_string(&mpath).await else {
        return Vec::new();
    };
    let Ok(m) = serde_json::from_str::<Manifest>(&text) else {
        return Vec::new();
    };
    if m.version != 1 || m.size != size || m.chunk != CHUNK {
        return Vec::new();
    }
    match tokio::fs::metadata(&ppath).await {
        Ok(meta) if meta.len() == size => m.done,
        _ => Vec::new(),
    }
}

/// Written via temp-file + rename so a crash mid-write can never leave a
/// half-parsed manifest claiming chunks that aren't there.
async fn save_manifest(dest: &Path, size: u64, done: &[u32]) -> Result<()> {
    let mpath = manifest_path(dest);
    let tmp = mpath.with_extension("json.tmp");
    let text = serde_json::to_string(&Manifest {
        version: 1,
        size,
        chunk: CHUNK,
        done: done.to_vec(),
    })?;
    tokio::fs::write(&tmp, text).await?;
    tokio::fs::rename(&tmp, &mpath).await?;
    Ok(())
}

/* ------------------------------------------------------- DC migration */

/// Data centers this process has already copied its authorization to.
///
/// Large files frequently live on a different DC than the account's home one.
/// Telegram answers `upload.getFile` for those with `FILE_MIGRATE_X`, and the
/// connection to DC X starts out unauthenticated — asking it for the file
/// again would just yield `AUTH_KEY_UNREGISTERED`. The fix is to export an
/// authorization from the home DC and import it there, once per DC per
/// process. grammers does this internally for its own downloader, but
/// `copy_auth_to_dc` is `pub(crate)`, so the engine has to do it itself.
static DC_AUTH: OnceLock<Mutex<HashSet<i32>>> = OnceLock::new();

pub(super) async fn ensure_dc_auth(client: &Client, dc_id: i32) -> Result<()> {
    let done = DC_AUTH.get_or_init(|| Mutex::new(HashSet::new()));
    // The lock is held across the round-trip deliberately: two workers hitting
    // the same migration simultaneously should produce one import, not a race.
    let mut done = done.lock().await;
    if done.contains(&dc_id) {
        return Ok(());
    }

    let exported = client
        .invoke(&tl::functions::auth::ExportAuthorization { dc_id })
        .await
        .map_err(|e| anyhow!(friendly(&e.to_string())))
        .with_context(|| format!("exporting authorization for DC {dc_id}"))?;
    let tl::enums::auth::ExportedAuthorization::Authorization(auth) = exported;

    client
        .invoke_in_dc(
            dc_id,
            &tl::functions::auth::ImportAuthorization {
                id: auth.id,
                bytes: auth.bytes,
            },
        )
        .await
        .map_err(|e| anyhow!(friendly(&e.to_string())))
        .with_context(|| format!("importing authorization into DC {dc_id}"))?;

    done.insert(dc_id);
    Ok(())
}

/* --------------------------------------------------------------- control */

struct Control {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

/// Live counters shared between a job's workers and the progress ticker.
struct Live {
    done: AtomicU64,
    total: u64,
    /// How many worker slots should currently be running. The adaptive
    /// controller moves this; workers whose slot index reaches it retire.
    target: AtomicU32,
    active_slots: AtomicU32,
    /// Cumulative bytes per slot; the ticker differentiates these to get each
    /// connection's real throughput.
    per_slot: Vec<AtomicU64>,
    flood_until: AtomicI64,
}

impl Live {
    fn new(total: u64, done: u64, start_workers: u32) -> Self {
        Self {
            done: AtomicU64::new(done),
            total,
            target: AtomicU32::new(start_workers),
            active_slots: AtomicU32::new(0),
            per_slot: (0..MAX_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            flood_until: AtomicI64::new(0),
        }
    }
}

struct Record {
    job: Job,
    account_id: i64,
    control: Arc<Control>,
    live: Option<Arc<Live>>,
    /// Kept so a paused job can be resumed without re-resolving the message.
    peer: PeerRef,
}

fn persistable_job(job: &Job) -> Option<Job> {
    if matches!(job.state, JobState::Cancelled | JobState::Done) { return None; }
    let mut saved = job.clone();
    saved.state = JobState::Paused;
    saved.speed_bps = 0;
    saved.eta_s = None;
    saved.workers = 0;
    saved.worker_fill.clear();
    Some(saved)
}

/* ---------------------------------------------------------------- engine */

pub struct Engine {
    app: AppHandle,
    tg: Arc<Telegram>,
    jobs: Mutex<HashMap<String, Record>>,
    /// Serializes saving, listing and clearing finished transfers without
    /// holding the live job lock during filesystem operations.
    history_lock: Mutex<()>,
    /// Insertion order, so the queue renders and promotes deterministically.
    order: Mutex<Vec<String>>,
    restored_accounts: Mutex<HashSet<i64>>,
    queue_lock: Mutex<()>,
    /// Nudges the scheduler to look for promotable work.
    ///
    /// Scheduling is a separate task rather than a direct call because the
    /// natural shape — `pump` starts a job, the job finishes, the finish
    /// promotes the next one — is a recursive async cycle, and `rustc` cannot
    /// prove such a cycle is `Send` (it would have to know the future's size
    /// before it has finished inferring it). One scheduler loop breaks the
    /// cycle and gives queue promotion a single, serialised owner.
    wake: tokio::sync::mpsc::UnboundedSender<()>,
}

impl Engine {
    pub fn new(app: AppHandle, tg: Arc<Telegram>) -> Arc<Self> {
        let (wake, mut wake_rx) = tokio::sync::mpsc::unbounded_channel();
        let engine = Arc::new(Self {
            app,
            tg,
            jobs: Mutex::new(HashMap::new()),
            history_lock: Mutex::new(()),
            order: Mutex::new(Vec::new()),
            restored_accounts: Mutex::new(HashSet::new()),
            queue_lock: Mutex::new(()),
            wake,
        });

        // `tauri::async_runtime::spawn`, not `tokio::spawn`: this constructor
        // runs inside Tauri's `setup` hook, which is on the main thread with no
        // runtime entered — a bare `tokio::spawn` there panics with "there is
        // no reactor running". Everything spawned later is already inside a
        // command or a task, where either would work.
        let ticker = Arc::clone(&engine);
        tauri::async_runtime::spawn(async move { ticker.progress_loop().await });

        let scheduler = Arc::clone(&engine);
        tauri::async_runtime::spawn(async move {
            while wake_rx.recv().await.is_some() {
                scheduler.pump().await;
            }
        });

        engine
    }

    /// Ask the scheduler to promote whatever it can. Never blocks, and is safe
    /// to call from inside a running job.
    fn nudge(&self) {
        let _ = self.wake.send(());
    }

    /* ---------------------------------------------------------- listing */

    pub async fn list(&self) -> Result<Vec<Job>> {
        let account_id = self.tg.account_id().await?;
        self.restore_queue(account_id).await;
        let _history = self.history_lock.lock().await;
        let mut completed = match history::account_dir(account_id) {
            Ok(dir) => history::load(&dir).await,
            Err(error) => Err(error),
        }
        .unwrap_or_else(|error| {
            log::warn!("Could not load completed downloads: {error:#}");
            Vec::new()
        });
        let saved_ids: HashSet<_> = completed.iter().map(|job| job.id.as_str()).collect();
        let jobs = self.jobs.lock().await;
        let order = self.order.lock().await;
        let current: Vec<_> = order
            .iter()
            .filter_map(|id| jobs.get(id))
            .filter(|rec| rec.account_id == account_id && !saved_ids.contains(rec.job.id.as_str()))
            .map(|rec| rec.job.clone())
            .collect();
        completed.extend(current);
        Ok(completed)
    }

    async fn restore_queue(&self, account_id: i64) {
        if self.restored_accounts.lock().await.contains(&account_id) { return; }
        let path = match store::download_queue_path(account_id) {
            Ok(path) => path,
            Err(error) => { log::warn!("Could not locate saved download queue: {error:#}"); return; }
        };
        let backup = path.with_extension("json.bak");
        let source = if tokio::fs::metadata(&path).await.is_ok() { &path } else { &backup };
        let saved_bytes = match tokio::fs::read(source).await {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => { log::warn!("Could not read saved download queue: {error}"); return; }
        };
        let jobs: Vec<Job> = match saved_bytes {
            Some(bytes) => match serde_json::from_slice(&bytes) {
                Ok(jobs) => jobs,
                Err(primary_error) if source == &path => {
                    match tokio::fs::read(&backup).await.ok().and_then(|data| serde_json::from_slice(&data).ok()) {
                        Some(jobs) => jobs,
                        None => { log::warn!("Ignoring invalid saved download queue and backup: {primary_error}"); return; }
                    }
                }
                Err(error) => { log::warn!("Ignoring invalid saved download queue: {error}"); return; }
            },
            None => Vec::new(),
        };
        let mut peer_missing = false;
        for mut job in jobs {
            if matches!(job.state, JobState::Cancelled | JobState::Done) { continue; }
            let Some(peer) = self.tg.peer(job.channel_id).await else { peer_missing = true; continue; };
            job.state = JobState::Paused;
            job.speed_bps = 0;
            job.eta_s = None;
            job.workers = 0;
            job.worker_fill.clear();
            let mut all = self.jobs.lock().await;
            if all.contains_key(&job.id) { continue; }
            self.order.lock().await.push(job.id.clone());
            all.insert(job.id.clone(), Record {
                job, account_id,
                control: Arc::new(Control { paused: AtomicBool::new(true), cancelled: AtomicBool::new(false) }),
                live: None, peer,
            });
        }
        if !peer_missing { self.restored_accounts.lock().await.insert(account_id); }
        if !peer_missing { self.persist_queue(account_id).await; }
    }

    async fn persist_queue(&self, account_id: i64) {
        let _queue_guard = self.queue_lock.lock().await;
        let path = match store::download_queue_path(account_id) {
            Ok(path) => path,
            Err(error) => { log::warn!("Could not save download queue: {error:#}"); return; }
        };
        let jobs = {
            let jobs = self.jobs.lock().await;
            let order = self.order.lock().await;
            order.iter().filter_map(|id| jobs.get(id))
                .filter(|record| record.account_id == account_id && !matches!(record.job.state, JobState::Cancelled | JobState::Done))
                .filter_map(|record| persistable_job(&record.job)).collect::<Vec<_>>()
        };
        let bytes = match serde_json::to_vec(&jobs) {
            Ok(bytes) => bytes,
            Err(error) => { log::warn!("Could not encode saved download queue: {error}"); return; }
        };
        let mut temp = path.clone(); temp.set_extension("json.tmp");
        let backup = path.with_extension("json.bak");
        let displaced = path.with_extension("json.bad");
        let result = async {
            tokio::fs::write(&temp, bytes).await?;
            let backup_exists = tokio::fs::metadata(&backup).await.is_ok();
            if tokio::fs::metadata(&path).await.is_ok() {
                if backup_exists {
                    let _ = tokio::fs::remove_file(&displaced).await;
                    tokio::fs::rename(&path, &displaced).await?;
                } else {
                    tokio::fs::rename(&path, &backup).await?;
                }
            }
            if let Err(error) = tokio::fs::rename(&temp, &path).await {
                if backup_exists {
                    if tokio::fs::metadata(&displaced).await.is_ok() { let _ = tokio::fs::rename(&displaced, &path).await; }
                } else if tokio::fs::metadata(&backup).await.is_ok() { let _ = tokio::fs::rename(&backup, &path).await; }
                return Err(error);
            }
            let _ = tokio::fs::remove_file(&backup).await;
            let _ = tokio::fs::remove_file(&displaced).await;
            Ok::<(), std::io::Error>(())
        }.await;
        if let Err(error) = result {
            log::warn!("Could not persist download queue: {error}");
            let _ = tokio::fs::remove_file(temp).await;
        } else {
            store::restrict_permissions(&path);
        }
    }

    async fn persist_job_queue(&self, id: &str) {
        let account = self.jobs.lock().await.get(id).map(|record| record.account_id);
        if let Some(account) = account { self.persist_queue(account).await; }
    }

    async fn emit_job(&self, job: &Job) {
        let _ = self.app.emit(EV_JOB, job);
    }

    /// Snapshot every live job's counters and push one batched event (§11.9).
    async fn progress_loop(self: Arc<Self>) {
        let mut last_done: HashMap<String, u64> = HashMap::new();
        // Smoothed rate per job. A 400 ms sampling window over a bursty
        // network reads as a speed that leaps and collapses; an EMA shows the
        // figure a person actually wants — "about how fast is this going".
        let mut smooth: HashMap<String, f64> = HashMap::new();
        let mut last_tick = Instant::now();
        // True while the previous tick had anything to say. Used to emit one
        // final all-zero batch when the last transfer ends, so the wire and
        // the readout settle to idle instead of freezing on stale numbers.
        let mut was_live = false;
        let mut last_queue_save = Instant::now();

        loop {
            tokio::time::sleep(PROGRESS_INTERVAL).await;
            let dt = last_tick.elapsed().as_secs_f64().max(0.001);
            last_tick = Instant::now();

            let mut entries = Vec::new();
            let mut total_bps = 0u64;
            {
                let mut jobs = self.jobs.lock().await;
                for (id, rec) in jobs.iter_mut() {
                    let Some(live) = rec.live.as_ref() else { continue };
                    if rec.job.state != JobState::Running {
                        continue;
                    }

                    let done = live.done.load(Ordering::Relaxed);
                    let prev = last_done.get(id).copied().unwrap_or(done);
                    let inst = (done.saturating_sub(prev)) as f64 / dt;
                    last_done.insert(id.clone(), done);

                    // EMA over ~4 windows. The number a person wants from a
                    // speed readout is "roughly how fast", and a raw 400 ms
                    // sample makes it whipsaw between spikes and zero.
                    let s = smooth.entry(id.clone()).or_insert(inst);
                    *s = *s * 0.65 + inst * 0.35;
                    let bps = *s as u64;

                    let active_slots = live.active_slots.load(Ordering::Relaxed);
                    let active = active_slots.count_ones();

                    // Each bar is a connection's CUMULATIVE haul this transfer,
                    // relative to the busiest one — so the strip only ever
                    // fills. An earlier version showed per-tick throughput,
                    // which refilled from empty every 400 ms and read as the
                    // download restarting; monotonic is what "progress" means.
                    let slots: Vec<u64> = live
                        .per_slot
                        .iter()
                        .enumerate()
                        .filter(|(slot, _)| active_slots & (1 << *slot) != 0)
                        .map(|(_, bytes)| bytes.load(Ordering::Relaxed))
                        .collect();
                    let peak = slots.iter().copied().max().unwrap_or(0).max(1);
                    let worker_fill: Vec<f32> = slots
                        .iter()
                        .map(|c| (*c as f32 / peak as f32).clamp(0.0, 1.0))
                        .collect();

                    let eta_s = if bps > 0 {
                        Some(live.total.saturating_sub(done) / bps.max(1))
                    } else {
                        None
                    };

                    rec.job.done = done;
                    rec.job.speed_bps = bps;
                    rec.job.eta_s = eta_s;
                    rec.job.workers = active;
                    rec.job.worker_fill = worker_fill.clone();
                    let flood = live.flood_until.load(Ordering::Relaxed);
                    rec.job.flood_wait_until =
                        (flood > chrono::Utc::now().timestamp()).then_some(flood);

                    total_bps = total_bps.saturating_add(bps);
                    entries.push(ProgressEntry {
                        id: id.clone(),
                        done,
                        speed_bps: bps,
                        eta_s,
                        workers: active,
                        worker_fill,
                    });
                }
            }

            // One extra all-zero batch after the last live tick, so the wire
            // and the "N active" readout settle to idle instead of freezing at
            // whatever the final live numbers happened to be.
            let live_now = !entries.is_empty();
            if live_now || was_live {
                if !live_now {
                    last_done.clear();
                    smooth.clear();
                }
                let _ = self.app.emit(
                    EV_PROGRESS,
                    ProgressBatch {
                        jobs: entries,
                        total_bps,
                    },
                );
            }
            was_live = live_now;
            if last_queue_save.elapsed() >= Duration::from_secs(10) {
                let accounts: HashSet<i64> = self.jobs.lock().await.values().map(|r| r.account_id).collect();
                for account in accounts { self.persist_queue(account).await; }
                last_queue_save = Instant::now();
            }
        }
    }

    /* --------------------------------------------------------- enqueue */

    pub async fn enqueue(
        self: &Arc<Self>,
        channel_id: i64,
        channel_title: String,
        message_ids: Vec<i32>,
    ) -> Result<EnqueueResult> {
        let account_id = self.tg.account_id().await?;
        let client = self.tg.client().await?;
        let peer = self
            .tg
            .peer(channel_id)
            .await
            .ok_or_else(|| anyhow!("That channel is no longer open. Select it again."))?;

        let requested_count = message_ids.len();
        let message_ids = unique_message_ids(message_ids);
        let duplicate_selection_count = requested_count.saturating_sub(message_ids.len()) as u32;
        let messages = client
            .get_messages_by_id(peer, &message_ids)
            .await
            .map_err(|e| anyhow!(friendly(&e.to_string())))?;

        let settings = store::load_settings();
        let mut created = Vec::new();
        let mut skipped_existing = duplicate_selection_count;
        let completed = match history::account_dir(account_id) {
            Ok(dir) => match history::load(&dir).await {
                Ok(jobs) => jobs,
                Err(error) => {
                    log::warn!("Could not check completed downloads for duplicates: {error:#}");
                    Vec::new()
                }
            },
            Err(error) => {
                log::warn!("Could not check completed downloads for duplicates: {error:#}");
                Vec::new()
            }
        };
        let mut seen_sources = HashSet::new();
        let mut seen_destinations = HashSet::new();

        for message in messages.into_iter().flatten() {
            let Some(media) = message.media() else { continue };
            let Some((name, _mime, size)) = super::channel::describe(&media, message.id()) else {
                continue;
            };
            // Nothing without a raw file location can be range-fetched.
            if media.to_raw_input_location().is_none() {
                continue;
            }

            let dest = destination(&settings, &channel_title, &name, message.date().timestamp())?;

            let source = (channel_id, message.id());
            if !seen_sources.insert(source) {
                skipped_existing += 1;
                continue;
            }
            if !seen_destinations.insert((dest.clone(), size)) {
                skipped_existing += 1;
                continue;
            }

            // A completed history entry identifies the exact Telegram message,
            // including files whose final name had a collision suffix. Only
            // suppress it while its downloaded file is still on disk.
            let previously_downloaded = completed.iter().any(|done| {
                (done.channel_id, done.message_id) == source
                    && std::path::Path::new(&done.dest_path).is_file()
            });
            let destination_exists = match tokio::fs::metadata(&dest).await {
                Ok(metadata) => metadata.is_file() && metadata.len() == size,
                Err(_) => false,
            };

            let job = {
                let mut jobs = self.jobs.lock().await;
                let destination_string = dest.to_string_lossy();
                let already_queued = jobs.values().any(|record| {
                    if record.account_id != account_id {
                        return false;
                    }
                    let active = matches!(
                        record.job.state,
                        JobState::Queued | JobState::Running | JobState::Paused
                    );
                    let same_source = (record.job.channel_id, record.job.message_id) == source;
                    let same_destination = record.job.dest_path == destination_string.as_ref()
                        && record.job.size == size;
                    (active && (same_source || same_destination))
                        || (same_source
                            && record.job.state == JobState::Done
                            && std::path::Path::new(&record.job.dest_path).is_file())
                });
                if already_queued || previously_downloaded || destination_exists {
                    skipped_existing += 1;
                    continue;
                }

                let job = Job {
                    id: uuid::Uuid::new_v4().to_string(),
                    channel_id,
                    channel_title: channel_title.clone(),
                    message_id: message.id(),
                    name,
                    dest_path: dest.to_string_lossy().into_owned(),
                    size,
                    done: 0,
                    state: JobState::Queued,
                    speed_bps: 0,
                    eta_s: None,
                    workers: 0,
                    worker_fill: Vec::new(),
                    error: None,
                    flood_wait_until: None,
                    created_at: chrono::Utc::now().timestamp(),
                };
                let mut order = self.order.lock().await;
                order.push(job.id.clone());
                jobs.insert(
                    job.id.clone(),
                    Record {
                        job: job.clone(),
                        account_id,
                        control: Arc::new(Control {
                            paused: AtomicBool::new(false),
                            cancelled: AtomicBool::new(false),
                        }),
                        live: None,
                        peer,
                    },
                );
                job
            };
            self.emit_job(&job).await;
            created.push(job);
        }

        self.pump().await;
        self.persist_queue(account_id).await;
        Ok(EnqueueResult {
            jobs: created,
            skipped_existing,
        })
    }

    /// Promote queued jobs into free slots, respecting `max_concurrent_jobs`.
    async fn pump(self: &Arc<Self>) {
        let settings = store::load_settings();
        let mut to_start = Vec::new();
        {
            let jobs = self.jobs.lock().await;
            let order = self.order.lock().await;
            let running = jobs
                .values()
                .filter(|r| r.job.state == JobState::Running)
                .count();
            let mut free = settings.max_concurrent_jobs as usize - running.min(settings.max_concurrent_jobs as usize);
            for id in order.iter() {
                if free == 0 {
                    break;
                }
                if jobs.get(id).map(|r| r.job.state) == Some(JobState::Queued) {
                    to_start.push(id.clone());
                    free -= 1;
                }
            }
        }
        for id in to_start {
            self.start(id).await;
        }
    }

    async fn start(self: &Arc<Self>, id: String) {
        let (control, peer, job) = {
            let mut jobs = self.jobs.lock().await;
            let Some(rec) = jobs.get_mut(&id) else { return };
            if rec.job.state == JobState::Running {
                return;
            }
            rec.control.paused.store(false, Ordering::SeqCst);
            rec.control.cancelled.store(false, Ordering::SeqCst);
            rec.job.state = JobState::Running;
            rec.job.error = None;
            (Arc::clone(&rec.control), rec.peer, rec.job.clone())
        };
        self.emit_job(&job).await;
        let account_id = self.jobs.lock().await.get(&id).map(|record| record.account_id);
        if let Some(account_id) = account_id { self.persist_queue(account_id).await; }

        let engine = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = engine.run_job(&id, peer, control).await;
            engine.finish(&id, outcome).await;
        });
    }

    async fn finish(self: &Arc<Self>, id: &str, outcome: Result<Outcome>) {
        let history_guard = if matches!(&outcome, Ok(Outcome::Complete)) {
            Some(self.history_lock.lock().await)
        } else {
            None
        };
        let (job, account_id) = {
            let mut jobs = self.jobs.lock().await;
            let Some(rec) = jobs.get_mut(id) else { return };
            rec.live = None;
            rec.job.speed_bps = 0;
            rec.job.worker_fill.clear();
            rec.job.workers = 0;
            match outcome {
                Ok(Outcome::Complete) => {
                    rec.job.state = JobState::Done;
                    rec.job.done = rec.job.size;
                    rec.job.eta_s = None;
                    rec.job.flood_wait_until = None;
                }
                Ok(Outcome::Paused) => rec.job.state = JobState::Paused,
                Ok(Outcome::Cancelled) => rec.job.state = JobState::Cancelled,
                Err(e) => {
                    // A cancel and a worker failure can race; the user's
                    // explicit action wins over an error they no longer care
                    // about.
                    if rec.job.state != JobState::Cancelled {
                        rec.job.state = JobState::Error;
                        rec.job.error = Some(readable_transfer_error(&format!("{e:#}")));
                    }
                }
            }
            (rec.job.clone(), rec.account_id)
        };
        if history_guard.is_some() {
            let saved = match history::account_dir(account_id) {
                Ok(dir) => history::record(&dir, &job).await,
                Err(error) => Err(error),
            };
            if let Err(error) = saved {
                log::warn!("Could not save completed download: {error:#}");
            }
        }
        if self.tg.account_id().await.ok() == Some(account_id) {
            self.emit_job(&job).await;
        }
        self.persist_queue(account_id).await;
        drop(history_guard);
        self.nudge();
    }

    /* --------------------------------------------------------- controls */

    /// State flips are reflected to the UI *immediately*, not when the workers
    /// finish draining. Draining can take a couple of seconds (each connection
    /// finishes its in-flight 512 KiB chunk first), and a button that does
    /// nothing for that long invites the double-click that restarts the job.
    pub async fn pause(&self, id: &str) -> Result<()> {
        let job = {
            let mut jobs = self.jobs.lock().await;
            let rec = jobs.get_mut(id).ok_or_else(|| anyhow!("No such download."))?;
            if !matches!(rec.job.state, JobState::Running | JobState::Queued) {
                return Ok(());
            }
            rec.control.paused.store(true, Ordering::SeqCst);
            rec.job.state = JobState::Paused;
            rec.job.speed_bps = 0;
            rec.job.eta_s = None;
            rec.job.clone()
        };
        self.emit_job(&job).await;
        self.persist_job_queue(&job.id).await;
        Ok(())
    }

    /// Pause every job waiting in the queue or currently transferring.
    pub async fn pause_all(&self) -> Result<()> {
        let changed = {
            let mut jobs = self.jobs.lock().await;
            jobs.values_mut()
                .filter_map(|rec| {
                    if !matches!(rec.job.state, JobState::Running | JobState::Queued) {
                        return None;
                    }
                    rec.control.paused.store(true, Ordering::SeqCst);
                    rec.job.state = JobState::Paused;
                    rec.job.speed_bps = 0;
                    rec.job.eta_s = None;
                    Some(rec.job.clone())
                })
                .collect::<Vec<_>>()
        };
        for job in changed {
            self.emit_job(&job).await;
        }
        let accounts: HashSet<i64> = self.jobs.lock().await.values().map(|r| r.account_id).collect();
        for account in accounts { self.persist_queue(account).await; }
        Ok(())
    }

    /// Resume every paused transfer while preserving its queue position.
    pub async fn resume_all(self: &Arc<Self>) -> Result<()> {
        let changed = {
            let mut jobs = self.jobs.lock().await;
            jobs.values_mut()
                .filter_map(|rec| {
                    if rec.job.state != JobState::Paused {
                        return None;
                    }
                    rec.control.paused.store(false, Ordering::SeqCst);
                    rec.job.state = JobState::Queued;
                    rec.job.error = None;
                    Some(rec.job.clone())
                })
                .collect::<Vec<_>>()
        };
        for job in &changed {
            self.emit_job(job).await;
        }
        if !changed.is_empty() {
            self.nudge();
        }
        let accounts: HashSet<i64> = self.jobs.lock().await.values().map(|r| r.account_id).collect();
        for account in accounts { self.persist_queue(account).await; }
        Ok(())
    }

    /// Retry all failed jobs in their original queue positions.
    pub async fn retry_all(self: &Arc<Self>) -> Result<()> {
        let changed = {
            let mut jobs = self.jobs.lock().await;
            jobs.values_mut()
                .filter_map(|rec| {
                    if rec.job.state != JobState::Error {
                        return None;
                    }
                    rec.control.paused.store(false, Ordering::SeqCst);
                    rec.control.cancelled.store(false, Ordering::SeqCst);
                    rec.job.state = JobState::Queued;
                    rec.job.error = None;
                    Some(rec.job.clone())
                })
                .collect::<Vec<_>>()
        };
        for job in &changed {
            self.emit_job(job).await;
        }
        if !changed.is_empty() {
            self.nudge();
        }
        let accounts: HashSet<i64> = self.jobs.lock().await.values().map(|r| r.account_id).collect();
        for account in accounts { self.persist_queue(account).await; }
        Ok(())
    }

    /// Move a waiting job to the front of the queue so it receives the next
    /// available transfer slot.
    pub async fn prioritize(&self, id: &str) -> Result<()> {
        let jobs = self.jobs.lock().await;
        let rec = jobs.get(id).ok_or_else(|| anyhow!("No such download."))?;
        if rec.job.state != JobState::Queued {
            return Ok(());
        }
        let mut order = self.order.lock().await;
        order.retain(|queued| queued != id);
        order.insert(0, id.to_owned());
        drop(order);
        drop(jobs);
        self.nudge();
        Ok(())
    }

    pub async fn resume(self: &Arc<Self>, id: &str) -> Result<()> {
        let job = {
            let mut jobs = self.jobs.lock().await;
            let rec = jobs.get_mut(id).ok_or_else(|| anyhow!("No such download."))?;
            // Cancelled is resumable on purpose: the queue shows Retry on a
            // cancelled row, and the manifest makes a restart cheap anyway.
            if !matches!(
                rec.job.state,
                JobState::Paused | JobState::Error | JobState::Cancelled
            ) {
                return Ok(());
            }
            rec.job.state = JobState::Queued;
            rec.job.error = None;
            rec.job.clone()
        };
        self.emit_job(&job).await;
        self.persist_job_queue(&job.id).await;
        self.nudge();
        Ok(())
    }

    pub async fn retry(self: &Arc<Self>, id: &str) -> Result<()> {
        self.resume(id).await
    }

    pub async fn cancel(self: &Arc<Self>, id: &str) -> Result<()> {
        let (dest, was_running, job) = {
            let mut jobs = self.jobs.lock().await;
            let rec = jobs.get_mut(id).ok_or_else(|| anyhow!("No such download."))?;
            rec.control.cancelled.store(true, Ordering::SeqCst);
            let running = rec.job.state == JobState::Running;
            // Reflected immediately either way — the workers still drain in the
            // background, but the user's click has already landed.
            rec.job.state = JobState::Cancelled;
            rec.job.speed_bps = 0;
            rec.job.eta_s = None;
            (PathBuf::from(&rec.job.dest_path), running, rec.job.clone())
        };
        self.emit_job(&job).await;
        self.persist_job_queue(&job.id).await;

        // A running job tears its own partial file down when its workers see
        // the cancel flag; a queued/paused one has no task to do it.
        if !was_running {
            let _ = tokio::fs::remove_file(part_path(&dest)).await;
            let _ = tokio::fs::remove_file(manifest_path(&dest)).await;
        }
        Ok(())
    }

    pub async fn clear_finished(&self) -> Result<()> {
        let account_id = self.tg.account_id().await?;
        let _history = self.history_lock.lock().await;
        history::clear(&history::account_dir(account_id)?).await?;
        let mut jobs = self.jobs.lock().await;
        let mut order = self.order.lock().await;
        jobs.retain(|_, r| r.account_id != account_id || !r.job.state.is_terminal());
        order.retain(|id| jobs.contains_key(id));
        drop(order);
        drop(jobs);
        self.persist_queue(account_id).await;
        Ok(())
    }

    /* ------------------------------------------------------- the transfer */

    async fn run_job(
        self: &Arc<Self>,
        id: &str,
        _peer: PeerRef,
        control: Arc<Control>,
    ) -> Result<Outcome> {
        let (job, settings) = {
            let jobs = self.jobs.lock().await;
            let rec = jobs.get(id).ok_or_else(|| anyhow!("No such download."))?;
            (rec.job.clone(), store::load_settings())
        };

        let client = self.tg.client().await?;
        let dest = PathBuf::from(&job.dest_path);
        // The file may have appeared while this job waited for a free slot
        // (for example, the same item was queued from two windows). Treat a
        // complete same-size destination as finished without downloading it.
        if let Ok(metadata) = tokio::fs::metadata(&dest).await {
            if metadata.is_file() && metadata.len() == job.size {
                return Ok(Outcome::Complete);
            }
        }
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .with_context(|| format!("could not create {}", parent.display()))?;
        }

        let location = self.resolve_location(&client, &job).await?;
        let part = part_path(&dest);
        let size = job.size;
        let total_chunks = size.div_ceil(CHUNK) as u32;

        // Preallocate so every worker can write at its own offset without the
        // file growing underneath it (§11.2).
        {
            let file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&part)
                .await
                .with_context(|| format!("could not open {}", part.display()))?;
            file.set_len(size).await?;
        }
        store::restrict_permissions(&part);

        let already = load_manifest(&dest, size).await;
        let done_set = Arc::new(Mutex::new(already.clone()));
        let mut pending: Vec<u32> = (0..total_chunks).filter(|i| !already.contains(i)).collect();
        // Hand the lowest offsets out first: sequential-ish access is friendlier
        // to the filesystem and makes a partially-downloaded file useful sooner.
        pending.sort_unstable();
        let ceiling = settings
            .max_workers
            .clamp(1, MAX_SLOTS as u32)
            .min(pending.len() as u32);
        let mut tuner = WorkerTuner::new(ceiling, settings.adaptive);
        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(pending)));

        let live = Arc::new(Live::new(
            size,
            already.len() as u64 * CHUNK,
            tuner.target(),
        ));
        {
            let mut jobs = self.jobs.lock().await;
            if let Some(rec) = jobs.get_mut(id) {
                rec.live = Some(Arc::clone(&live));
            }
        }

        let mut set = tokio::task::JoinSet::new();
        let mut running = [false; MAX_SLOTS];
        // Shared so the first worker to discover a migration spares the rest.
        let dc = Arc::new(AtomicI32::new(0));

        let spawn_worker = |set: &mut tokio::task::JoinSet<(usize, Result<()>)>, slot: usize| {
            let worker = Worker {
                slot: slot as u32,
                client: client.clone(),
                dc: Arc::clone(&dc),
                location: location.clone(),
                part: part.clone(),
                dest: dest.clone(),
                size,
                queue: Arc::clone(&queue),
                done_set: Arc::clone(&done_set),
                live: Arc::clone(&live),
                control: Arc::clone(&control),
            };
            set.spawn(async move { (slot, worker.run().await) });
        };

        // Periodically flush the manifest so a crash costs at most a couple of
        // seconds of work rather than the whole transfer.
        let flusher = {
            let done_set = Arc::clone(&done_set);
            let dest = dest.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let snapshot = done_set.lock().await.clone();
                    let _ = save_manifest(&dest, size, &snapshot).await;
                }
            })
        };

        let mut probe_ticks = tokio::time::interval_at(
            tokio::time::Instant::now() + PROBE_INTERVAL,
            PROBE_INTERVAL,
        );
        probe_ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_bytes = live.done.load(Ordering::Relaxed);
        let mut last_sample = Instant::now();
        let mut failure: Option<anyhow::Error> = None;
        loop {
            let stopped = control.cancelled.load(Ordering::Relaxed)
                || control.paused.load(Ordering::Relaxed);
            let target = tuner.target() as usize;
            if !stopped && running[..target].contains(&false) {
                let mut pending = queue.lock().await.len();
                for (slot, active) in running[..target].iter_mut().enumerate() {
                    if pending == 0 {
                        break;
                    }
                    if !*active {
                        spawn_worker(&mut set, slot);
                        *active = true;
                        pending -= 1;
                    }
                }
            }
            if set.is_empty() {
                break;
            }

            tokio::select! {
                result = set.join_next() => match result {
                    Some(Ok((slot, result))) => {
                        running[slot] = false;
                        if let Err(e) = result {
                            failure.get_or_insert(e);
                            control.cancelled.store(true, Ordering::SeqCst);
                        }
                    }
                    Some(Err(e)) => {
                        failure.get_or_insert(anyhow!("worker panicked: {e}"));
                        control.cancelled.store(true, Ordering::SeqCst);
                    }
                    None => break,
                },
                _ = probe_ticks.tick(), if settings.adaptive && !stopped => {
                    let now = Instant::now();
                    let bytes = live.done.load(Ordering::Relaxed);
                    let rate = bytes.saturating_sub(last_bytes) as f64
                        / now.duration_since(last_sample).as_secs_f64();
                    last_bytes = bytes;
                    last_sample = now;

                    // The tail and an explicit Telegram wait are not useful
                    // samples for deciding whether another worker helps.
                    if live.flood_until.load(Ordering::Relaxed) <= chrono::Utc::now().timestamp()
                        && queue.lock().await.len() > target
                        && running[..target].iter().all(|active| *active)
                    {
                        live.target.store(tuner.sample(rate), Ordering::Relaxed);
                    }
                }
            }
        }

        flusher.abort();

        let final_done = done_set.lock().await.clone();
        let _ = save_manifest(&dest, size, &final_done).await;

        if let Some(e) = failure {
            return Err(e);
        }
        if control.cancelled.load(Ordering::SeqCst) {
            let _ = tokio::fs::remove_file(&part).await;
            let _ = tokio::fs::remove_file(manifest_path(&dest)).await;
            return Ok(Outcome::Cancelled);
        }
        if control.paused.load(Ordering::SeqCst) {
            return Ok(Outcome::Paused);
        }

        if (final_done.len() as u32) < total_chunks {
            return Ok(Outcome::Paused);
        }

        // §11.10 — verify before the file is allowed to wear its real name.
        let meta = tokio::fs::metadata(&part).await?;
        if meta.len() != size {
            return Err(anyhow!(
                "size check failed: expected {size} bytes on disk, found {}",
                meta.len()
            ));
        }

        let final_path = unique_path(&dest).await;
        tokio::fs::rename(&part, &final_path).await.with_context(|| {
            format!("could not move the finished file into place at {}", final_path.display())
        })?;
        let _ = tokio::fs::remove_file(manifest_path(&dest)).await;

        if final_path != dest {
            let mut jobs = self.jobs.lock().await;
            if let Some(rec) = jobs.get_mut(id) {
                rec.job.dest_path = final_path.to_string_lossy().into_owned();
            }
        }
        Ok(Outcome::Complete)
    }

    /// File references go stale (Telegram rotates them), so the location is
    /// fetched fresh at the start of every attempt rather than cached at
    /// enqueue time.
    async fn resolve_location(
        &self,
        client: &Client,
        job: &Job,
    ) -> Result<tl::enums::InputFileLocation> {
        let peer = self
            .tg
            .peer(job.channel_id)
            .await
            .ok_or_else(|| anyhow!("That channel is no longer open. Select it again."))?;
        let messages = client
            .get_messages_by_id(peer, &[job.message_id])
            .await
            .map_err(|e| anyhow!(friendly(&e.to_string())))?;
        let media = messages
            .into_iter()
            .flatten()
            .next()
            .and_then(|m| m.media())
            .ok_or_else(|| anyhow!("That message no longer exists in the channel."))?;
        media
            .to_raw_input_location()
            .ok_or_else(|| anyhow!("That media can't be downloaded directly."))
    }
}

enum Outcome {
    Complete,
    Paused,
    Cancelled,
}

/// Convert transport, Telegram, and filesystem details into instructions a
/// person can act on. The detailed error chain stays out of the transfer list.
fn readable_transfer_error(raw: &str) -> String {
    let message = raw.to_ascii_lowercase();
    if message.contains("unreachable network")
        || message.contains("network is unreachable")
        || message.contains("os error 10051")
        || message.contains("connection refused")
        || message.contains("connection reset")
        || message.contains("broken pipe")
    {
        "Can't reach Telegram right now. Check your internet connection, then retry the download.".into()
    } else if message.contains("timed out") || message.contains("timeout") {
        "The connection to Telegram timed out. Check your connection, then retry the download.".into()
    } else if message.contains("dns") || message.contains("name or service not known") {
        "TeleWire couldn't find Telegram on the network. Check your connection or DNS settings, then retry.".into()
    } else if message.contains("flood_wait") {
        "Telegram is temporarily limiting requests. Wait a little, then retry the download.".into()
    } else if message.contains("file_reference") || message.contains("file reference") {
        "Telegram's link to this file has expired. Retry the download to refresh it.".into()
    } else if message.contains("message_id_invalid") || message.contains("message no longer exists") {
        "This file is no longer available in the chat.".into()
    } else if message.contains("no space") || message.contains("disk full") || message.contains("os error 112") {
        "There isn't enough free space to save this file. Free some space, then retry.".into()
    } else if message.contains("permission denied") || message.contains("os error 5") {
        "TeleWire can't save files to this folder. Choose a folder you can write to, then retry.".into()
    } else if message.contains("auth_key_unregistered") || message.contains("session_revoked") {
        "Telegram signed this session out. Sign in again, then retry the download.".into()
    } else if message.contains("channel_private") {
        "This chat is private or your account no longer has access to it.".into()
    } else if message.contains("cdn") {
        "Telegram sent this file through a download route TeleWire doesn't support yet.".into()
    } else {
        "The download couldn't be completed. Check your connection and available disk space, then retry.".into()
    }
}

/* ---------------------------------------------------------------- worker */

struct Worker {
    slot: u32,
    client: Client,
    /// Which data center this file actually lives on. 0 = the account's home
    /// DC; set once a `FILE_MIGRATE` reply tells us otherwise. Shared across
    /// the job's workers so only the first one to hit it pays the redirect.
    dc: Arc<AtomicI32>,
    location: tl::enums::InputFileLocation,
    part: PathBuf,
    dest: PathBuf,
    size: u64,
    queue: Arc<Mutex<std::collections::VecDeque<u32>>>,
    done_set: Arc<Mutex<Vec<u32>>>,
    live: Arc<Live>,
    control: Arc<Control>,
}

impl Worker {
    async fn run(self) -> Result<()> {
        // Each worker holds its own handle so seek+write never races another
        // worker's file cursor.
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&self.part)
            .await
            .with_context(|| format!("could not open {}", self.part.display()))?;

        let mask = 1 << self.slot;
        self.live.active_slots.fetch_or(mask, Ordering::Relaxed);
        let result = self.pump(&mut file).await;
        self.live.active_slots.fetch_and(!mask, Ordering::Relaxed);
        let _ = file.flush().await;
        result
    }

    async fn pump(&self, file: &mut tokio::fs::File) -> Result<()> {
        loop {
            if self.control.cancelled.load(Ordering::Relaxed)
                || self.control.paused.load(Ordering::Relaxed)
            {
                return Ok(());
            }
            // Retire when the adaptive controller has lowered the target below
            // this slot index.
            if self.slot >= self.live.target.load(Ordering::Relaxed) {
                return Ok(());
            }

            let Some(index) = self.queue.lock().await.pop_front() else {
                return Ok(());
            };

            match self.fetch(index).await {
                Ok(bytes) => {
                    let offset = index as u64 * CHUNK;
                    file.seek(std::io::SeekFrom::Start(offset)).await?;
                    file.write_all(&bytes).await?;
                    // Flush before claiming the chunk: the manifest must never
                    // promise bytes the OS hasn't been handed yet (§11.7).
                    file.flush().await?;

                    self.done_set.lock().await.push(index);
                    let n = bytes.len() as u64;
                    self.live.done.fetch_add(n, Ordering::Relaxed);
                    self.live.per_slot[self.slot as usize].fetch_add(n, Ordering::Relaxed);
                }
                Err(e) => {
                    // Put the chunk back so another worker (or a later retry)
                    // can take it — losing it would silently truncate the file.
                    self.queue.lock().await.push_front(index);
                    return Err(e);
                }
            }
        }
    }

    /// One `upload.getFile` call, with flood-wait and retry handling.
    async fn fetch(&self, index: u32) -> Result<Vec<u8>> {
        let offset = index as u64 * CHUNK;
        // Always request a full aligned chunk; at end-of-file the server
        // simply returns the remaining bytes.
        let request = tl::functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: self.location.clone(),
            offset: offset as i64,
            limit: CHUNK as i32,
        };

        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let dc = self.dc.load(Ordering::Relaxed);
            let sent = if dc > 0 {
                self.client.invoke_in_dc(dc, &request).await
            } else {
                self.client.invoke(&request).await
            };
            match sent {
                Ok(tl::enums::upload::File::File(f)) => {
                    let expected = (self.size - offset).min(CHUNK) as usize;
                    if f.bytes.len() < expected {
                        return Err(anyhow!(
                            "Telegram returned {} bytes for a {expected}-byte chunk",
                            f.bytes.len()
                        ));
                    }
                    return Ok(f.bytes.into_iter().take(expected).collect());
                }
                Ok(tl::enums::upload::File::CdnRedirect(_)) => {
                    // We never set `cdn_supported`, so this should be
                    // unreachable; treat it as a hard error rather than
                    // pretending we handled it.
                    return Err(anyhow!("Telegram redirected this file to a CDN, which TeleWire does not support yet."));
                }
                // The file lives on another data center. Copy the
                // authorization there once, remember the DC for the rest of
                // this job, and retry the same chunk — this is the difference
                // between "large files fail" and "large files work", since
                // Telegram routinely stores them off the home DC.
                Err(InvocationError::Rpc(ref rpc)) if rpc.is("FILE_MIGRATE") => {
                    let Some(target) = rpc.value.map(|v| v as i32) else {
                        return Err(anyhow!("Telegram asked for a data center it didn't name"));
                    };
                    ensure_dc_auth(&self.client, target).await?;
                    self.dc.store(target, Ordering::Relaxed);
                    continue;
                }
                Err(InvocationError::Rpc(ref rpc)) if rpc.is("FLOOD_WAIT") => {
                    // §11.8 — back off exactly this task for exactly as long as
                    // Telegram asked, then carry on. The rest of the job keeps
                    // running.
                    let secs = rpc.value.unwrap_or(5).min(600) as u64;
                    self.live.flood_until.fetch_max(
                        chrono::Utc::now().timestamp() + secs as i64,
                        Ordering::Relaxed,
                    );
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                    if self.control.cancelled.load(Ordering::Relaxed) {
                        return Err(anyhow!("cancelled"));
                    }
                    continue;
                }
                Err(e) if attempt < 4 => {
                    // Transient transport hiccups are normal on a long
                    // multi-connection transfer; a short backoff beats failing
                    // a 4 GB download over one dropped packet.
                    tokio::time::sleep(Duration::from_millis(400 * attempt as u64)).await;
                    let _ = e;
                    continue;
                }
                Err(e) => {
                    return Err(anyhow!(friendly(&e.to_string())))
                        .with_context(|| format!("chunk {index} of {}", self.dest.display()))
                }
            }
        }
    }
}

/* ------------------------------------------------------------ file paths */

/// Select a destination layout from the user's folder organization setting.
fn destination(
    settings: &Settings,
    channel_title: &str,
    name: &str,
    date_unix: i64,
) -> Result<PathBuf> {
    let mut path = PathBuf::from(&settings.download_root);
    match settings.folder_organization {
        FolderOrganization::Flat => {},
        FolderOrganization::ByChannel => {
            path.push(sanitize_filename::sanitize(channel_title));
            let dt = chrono::DateTime::from_timestamp(date_unix, 0).unwrap_or_else(chrono::Utc::now);
            path.push(dt.format("%Y-%m").to_string());
        },
        FolderOrganization::ByFileType => {
            let category = match name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref() {
                Some("mp4" | "mkv" | "avi" | "mov" | "webm" | "m4v" | "ts" | "flv" | "wmv") => "Videos",
                Some("mp3" | "flac" | "m4a" | "ogg" | "opus" | "wav" | "aac" | "wma") => "Audio",
                Some("jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "avif") => "Images",
                _ => "Documents",
            };
            path.push(category);
        }
    }
    path.push(sanitize_filename::sanitize(name));
    Ok(path)
}

/// Telegram can receive the same selected message more than once from a
/// multiselect gesture. Keep its first occurrence and let enqueue report the
/// rest as skipped duplicates.
fn unique_message_ids(message_ids: Vec<i32>) -> Vec<i32> {
    let mut seen = HashSet::new();
    message_ids
        .into_iter()
        .filter(|id| seen.insert(*id))
        .collect()
}

/// Never overwrite: an existing file with the real name is, by this engine's
/// own invariant, a complete download.
async fn unique_path(dest: &Path) -> PathBuf {
    if tokio::fs::metadata(dest).await.is_err() {
        return dest.to_path_buf();
    }
    let stem = dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = dest.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let parent = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    for n in 2..10_000 {
        let candidate = parent.join(format!("{stem} ({n}){ext}"));
        if tokio::fs::metadata(&candidate).await.is_err() {
            return candidate;
        }
    }
    dest.to_path_buf()
}

#[cfg(test)]
mod queue_persistence_tests {
    use super::persistable_job;
    use crate::model::{Job, JobState};

    fn job(state: JobState) -> Job {
        Job { id: "job".into(), channel_id: 1, channel_title: "chat".into(), message_id: 1,
            name: "file.bin".into(), dest_path: "/tmp/file.bin".into(), size: 100, done: 25,
            state, speed_bps: 12, eta_s: Some(6), workers: 2, worker_fill: vec![1.0],
            error: None, flood_wait_until: None, created_at: 1 }
    }

    #[test]
    fn persisted_running_jobs_restore_paused_and_cancelled_jobs_are_omitted() {
        let saved = persistable_job(&job(JobState::Running)).unwrap();
        assert_eq!(saved.state, JobState::Paused);
        assert_eq!(saved.done, 25);
        assert_eq!(saved.speed_bps, 0);
        assert_eq!(saved.eta_s, None);
        assert!(persistable_job(&job(JobState::Cancelled)).is_none());
        assert!(persistable_job(&job(JobState::Done)).is_none());
    }
}
