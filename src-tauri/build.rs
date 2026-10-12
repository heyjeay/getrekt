fn main() {
    youtube_client();
    tiktok_client();
    // Only the .pdb's file name goes into the exe, not the path to this PC's build folder.
    println!("cargo:rustc-link-arg-bins=/PDBALTPATH:%_PDB%");
    tauri_build::build()
}

/// Reads a string field from a small JSON file without pulling in a JSON crate for the build.
fn json_field(text: &str, name: &str) -> Option<String> {
    let after = text.split(&format!("\"{name}\"")).nth(1)?;
    let value = after.split('"').nth(1)?;
    Some(value.to_string()).filter(|v| !v.is_empty())
}

/// Like `youtube_client`, for TikTok: `GETREKT_TIKTOK_CLIENT_FILE` names a JSON file with
/// `client_key` and `client_secret` (the Sandbox's while testing, Production's once approved).
fn tiktok_client() {
    println!("cargo:rerun-if-env-changed=GETREKT_TIKTOK_CLIENT_FILE");
    let Some(path) = std::env::var_os("GETREKT_TIKTOK_CLIENT_FILE") else { return };
    let path = std::path::PathBuf::from(path);
    println!("cargo:rerun-if-changed={}", path.display());
    let Ok(text) = std::fs::read_to_string(&path) else {
        println!("cargo:warning=GETREKT_TIKTOK_CLIENT_FILE can't be read; building without TikTok posting");
        return;
    };
    match (json_field(&text, "client_key"), json_field(&text, "client_secret")) {
        (Some(key), Some(secret)) => {
            println!("cargo:rustc-env=GETREKT_TIKTOK_CLIENT_KEY={key}");
            println!("cargo:rustc-env=GETREKT_TIKTOK_CLIENT_SECRET={secret}");
        }
        _ => println!("cargo:warning=The TikTok client file has no client_key/client_secret yet; building without TikTok posting"),
    }
}

/// Bakes GetRekt's Google OAuth client (for YouTube posting) into the build from the
/// `client_secret_*.json` Google Cloud gives you, named by `GETREKT_YOUTUBE_CLIENT_FILE` (set in
/// your personal `%USERPROFILE%\.cargo\config.toml`). The file stays outside the repo. Without it,
/// or with `GETREKT_YOUTUBE_CLIENT_ID` set directly instead, nothing is added here.
fn youtube_client() {
    println!("cargo:rerun-if-env-changed=GETREKT_YOUTUBE_CLIENT_FILE");
    let Some(path) = std::env::var_os("GETREKT_YOUTUBE_CLIENT_FILE") else { return };
    let path = std::path::PathBuf::from(path);
    println!("cargo:rerun-if-changed={}", path.display());
    let Ok(text) = std::fs::read_to_string(&path) else {
        println!("cargo:warning=GETREKT_YOUTUBE_CLIENT_FILE points at a file that can't be read; building without YouTube posting");
        return;
    };
    // {"installed": {"client_id": "...", "client_secret": "...", ...}}
    match (json_field(&text, "client_id"), json_field(&text, "client_secret")) {
        (Some(id), Some(secret)) => {
            println!("cargo:rustc-env=GETREKT_YOUTUBE_CLIENT_ID={id}");
            println!("cargo:rustc-env=GETREKT_YOUTUBE_CLIENT_SECRET={secret}");
        }
        _ => println!("cargo:warning=The YouTube client file has no client_id/client_secret; building without YouTube posting"),
    }
}
