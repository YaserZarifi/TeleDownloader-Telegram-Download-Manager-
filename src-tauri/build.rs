use std::path::{Path, PathBuf};

/// Compile the app registration into the desktop build. Official releases use
/// CI secrets. Local builds can use the gitignored telewire.credentials file.
fn main() {
    println!("cargo:rerun-if-env-changed=TELEWIRE_API_ID");
    println!("cargo:rerun-if-env-changed=TELEWIRE_API_HASH");
    println!("cargo:rerun-if-env-changed=TELEWIRE_REQUIRE_CREDENTIALS");
    println!("cargo:rerun-if-changed=telewire.credentials");

    let mut api_id = std::env::var("TELEWIRE_API_ID").unwrap_or_default();
    let mut api_hash = std::env::var("TELEWIRE_API_HASH").unwrap_or_default();

    if api_id.trim().is_empty() && api_hash.trim().is_empty() {
        if let Ok(text) = std::fs::read_to_string(Path::new("telewire.credentials")) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                // Tolerate quoting, since people paste these out of shells.
                let value = value.trim().trim_matches(['"', '\'']).to_owned();
                match key.trim() {
                    "TELEWIRE_API_ID" | "api_id" => api_id = value,
                    "TELEWIRE_API_HASH" | "api_hash" => api_hash = value,
                    _ => {}
                }
            }
        }
    }

    let api_id = api_id.trim();
    let api_hash = api_hash.trim();
    let valid = api_id.parse::<i32>().is_ok_and(|id| id > 0)
        && api_hash.len() == 32
        && api_hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !valid
        && (std::env::var("TELEWIRE_REQUIRE_CREDENTIALS").as_deref() == Ok("1")
            || !api_id.is_empty()
            || !api_hash.is_empty())
    {
        panic!("Configure TELEWIRE_API_ID and TELEWIRE_API_HASH before building TeleWire.");
    }

    tauri_build::build();

    // Cargo dumps build-script stdout on failure. Keep the pair in OUT_DIR
    // so it does not appear in that output.
    let credentials = if valid {
        let id = api_id.parse::<i32>().expect("validated Telegram API ID");
        format!("Some(({id}, {api_hash:?}))")
    } else {
        "None".to_owned()
    };
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"));
    std::fs::write(out_dir.join("telewire_credentials.rs"), credentials)
        .expect("write generated Telegram app credentials");
}
