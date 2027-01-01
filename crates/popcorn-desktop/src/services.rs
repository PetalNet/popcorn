use anyhow::{Result, ensure};
use popcorn_pqc::{MlDsa65PublicKey, SignedReleaseManifest};
use std::{env, time::Duration};

pub fn autostart() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        Some(
            dirs::home_dir()?
                .join("Library/LaunchAgents/ai.popcorn.node.plist")
                .is_file(),
        )
    }
    #[cfg(target_os = "linux")]
    {
        Some(
            dirs::config_dir()?
                .join("systemd/user/graphical-session.target.wants/popcorn-node.service")
                .exists()
                || std::path::Path::new(
                    "/etc/systemd/user/graphical-session.target.wants/popcorn-node.service",
                )
                .exists(),
        )
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("reg.exe")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "PopcornNode",
            ])
            .output()
            .ok()
            .map(|r| r.status.success())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Discovery is opt-in. The release key is provisioned independently from the manifest.
pub async fn check_update() -> Result<String> {
    let (Ok(url), Ok(key)) = (
        env::var("POPCORN_UPDATE_MANIFEST_URL"),
        env::var("POPCORN_UPDATE_KEY_FILE"),
    ) else {
        return Ok("Release source and signing key not configured".into());
    };
    let key: MlDsa65PublicKey = serde_json::from_slice(&std::fs::read(key)?)?;
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 1024 * 1024,
            "Manifest too large"
        );
        data.extend_from_slice(&chunk);
    }
    let signed: SignedReleaseManifest = serde_json::from_slice(&data)?;
    signed.verify(&[key])?;
    Ok(format!(
        "Installed {} · Signed release {}",
        env!("CARGO_PKG_VERSION"),
        signed.body.version
    ))
}
