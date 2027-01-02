use anyhow::{Result, ensure};
use popcorn_pqc::{MlDsa65PublicKey, SignedReleaseManifest};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{env, path::PathBuf, time::Duration};

pub fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

#[cfg(windows)]
fn system_tool(name: &str) -> Option<PathBuf> {
    let root = PathBuf::from(env::var_os("SystemRoot")?);
    root.is_absolute().then(|| root.join("System32").join(name))
}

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
        std::process::Command::new(system_tool("reg.exe")?)
            .creation_flags(0x08000000)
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

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/PetalNet/popcorn/releases";
#[derive(Clone)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: String,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    pub html_url: String,
}
#[derive(Default, Clone)]
pub enum UpdateState {
    #[default]
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading,
    Installing,
    RestartRequired,
    Error(String),
}
impl UpdateState {
    pub fn label(&self) -> String {
        match self {
            Self::Checking => "Checking…".into(),
            Self::UpToDate => format!("Up to date (v{VERSION})"),
            Self::Available(info) => format!("v{} available", info.latest),
            Self::Downloading => "Downloading…".into(),
            Self::Installing => "Installing…".into(),
            Self::RestartRequired => "Restart Popcorn to finish updating.".into(),
            Self::Error(message) => message.clone(),
        }
    }
}
fn release_client(seconds: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .https_only(true)
        .user_agent(format!("Popcorn/{VERSION}"))
        .timeout(Duration::from_secs(seconds))
        .build()?)
}
fn signed_source() -> Option<(String, String)> {
    Some((
        env::var("POPCORN_UPDATE_MANIFEST_URL").ok()?,
        env::var("POPCORN_UPDATE_KEY_FILE").ok()?,
    ))
}
async fn signed_release(url: String, key: String) -> Result<SignedReleaseManifest> {
    let key: MlDsa65PublicKey = serde_json::from_slice(&fs::read(key)?)?;
    let mut response = release_response(release_client(15)?.get(url).send().await?)?;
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
    Ok(signed)
}
fn asset_rank(name: &str) -> Option<u8> {
    #[cfg(windows)]
    let managed = msi_managed();
    #[cfg(not(windows))]
    let managed = false;
    installer_rank(env::consts::OS, env::consts::ARCH, name, managed)
}

#[cfg(windows)]
fn msi_managed() -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let registered: std::io::Result<String> = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Popcorn")
        .and_then(|key| key.get_value("Desktop"));
    // The same user can also run a portable copy from another directory.
    match registered {
        Ok(path) => match (
            fs::canonicalize(path),
            env::current_exe().and_then(fs::canonicalize),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => true,
        },
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn installer_rank(os: &str, arch: &str, name: &str, managed: bool) -> Option<u8> {
    let rank = rank_for(os, arch, name)?;
    if managed {
        return name.to_ascii_lowercase().ends_with(".msi").then_some(0);
    }
    Some(rank)
}
fn rank_for(os: &str, arch: &str, name: &str) -> Option<u8> {
    let name = name.to_ascii_lowercase();
    match (os, arch) {
        ("macos", "aarch64") if name.ends_with("arm64.dmg") || name.ends_with("aarch64.dmg") => {
            Some(0)
        }
        ("macos", "x86_64") if name.ends_with("x86_64.dmg") => Some(0),
        ("macos", _) if name.ends_with("universal.dmg") => Some(1),
        // The repository also ships per-user WiX installers.
        ("windows", "x86_64") if name.starts_with("popcorn-") && name.ends_with("-x64.msi") => {
            Some(2)
        }
        ("windows", "x86_64") if name.ends_with("windows-x64.zip") => Some(0),
        ("windows", "x86_64")
            if name.ends_with(".exe")
                && !name.contains("arm64")
                && !name.contains("x86.")
                && !name.contains("win32")
                && !name.contains("x32") =>
        {
            Some(1)
        }
        ("linux", "x86_64")
            if name.ends_with("x86_64.appimage") || name.ends_with("amd64.appimage") =>
        {
            Some(0)
        }
        ("linux", "x86_64") if name.ends_with("amd64.deb") || name.ends_with("x86_64.deb") => {
            Some(1)
        }
        ("linux", "aarch64")
            if name.ends_with("aarch64.appimage") || name.ends_with("arm64.appimage") =>
        {
            Some(0)
        }
        ("linux", "aarch64") if name.ends_with("arm64.deb") || name.ends_with("aarch64.deb") => {
            Some(1)
        }
        _ => None,
    }
}
fn platform(a: &popcorn_pqc::PlatformArtifact) -> bool {
    a.os == env::consts::OS
        && ((a.os == "macos" && a.arch == "universal")
            || a.arch == env::consts::ARCH
            || matches!(
                (a.arch.as_str(), env::consts::ARCH),
                ("arm64", "aarch64") | ("x64", "x86_64")
            ))
}
fn release_notes(raw: &str) -> String {
    let mut text = raw
        .lines()
        .map(|s| s.trim().trim_start_matches(['#', '-', '>', '*', '+']))
        .collect::<Vec<_>>()
        .join(" ");
    while let Some(i) = text.find("](")
        && let Some(end) = text[i + 2..].find(')')
    {
        text.replace_range(i..i + 3 + end, "");
    }
    text.replace(['*', '`', '[', ']'], "")
        .replace("__", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(160)
        .collect()
}
fn release_response(response: reqwest::Response) -> Result<reqwest::Response> {
    match response.status().as_u16() {
        403 => anyhow::bail!("Update access denied (403). Try again later."),
        429 => anyhow::bail!("Update rate limit reached (429). Try again later."),
        _ => Ok(response.error_for_status()?),
    }
}
fn release(tag: &str, notes: &str, html: &str, asset: Option<(&str, &str)>) -> Result<UpdateInfo> {
    let latest = tag.strip_prefix('v').unwrap_or(tag);
    let asset =
        asset.filter(|(name, url)| asset_rank(name).is_some() && url.starts_with("https://"));
    Ok(UpdateInfo {
        current: VERSION.into(),
        latest: latest.into(),
        available: newer(VERSION, latest)?,
        notes: release_notes(notes),
        asset_name: asset.map(|a| a.0.into()),
        download_url: asset.map(|a| a.1.into()),
        html_url: html.into(),
    })
}
pub async fn check_update() -> Result<UpdateInfo> {
    if let Some((url, key)) = signed_source() {
        let manifest = signed_release(url, key).await?.body;
        let asset = manifest
            .artifacts
            .iter()
            .filter(|a| platform(a))
            .filter_map(|a| {
                let name = a.url.split(['?', '#']).next()?.rsplit('/').next()?;
                Some((asset_rank(name)?, name, a.url.as_str()))
            })
            .min_by_key(|a| a.0)
            .map(|(_, name, url)| (name, url));
        return release(&manifest.version, "Verified release", "", asset);
    }
    let response = release_client(10)?
        .get("https://api.github.com/repos/PetalNet/popcorn/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return release(VERSION, "", RELEASES, None);
    }
    let doc: Value = release_response(response)?.json().await?;
    let asset = doc["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            url.starts_with("https://github.com/PetalNet/popcorn/releases/download/")
                .then_some((asset_rank(name)?, name, url))
        })
        .min_by_key(|a| a.0)
        .map(|(_, name, url)| (name, url));
    release(
        doc["tag_name"]
            .as_str()
            .context("Missing release version")?,
        doc["body"].as_str().unwrap_or_default(),
        doc["html_url"].as_str().unwrap_or(RELEASES),
        asset,
    )
}

pub async fn install_update(asset_name: &str, download_url: &str) -> Result<std::process::Child> {
    ensure!(asset_rank(asset_name).is_some(), "Unsupported installer");
    let signed = if let Some((url, key)) = signed_source() {
        let manifest = signed_release(url, key).await?.body;
        ensure!(
            newer(VERSION, manifest.version.trim_start_matches('v'))?,
            "Stale release"
        );
        Some(
            manifest
                .artifacts
                .into_iter()
                .find(|a| platform(a) && a.url == download_url)
                .context("Release changed")?,
        )
    } else {
        ensure!(
            download_url.starts_with("https://github.com/PetalNet/popcorn/releases/download/"),
            "Unknown release source"
        );
        None
    };
    let mut response = release_response(release_client(600)?.get(download_url).send().await?)?;
    let root = env::temp_dir().join("popcorn-update");
    fs::create_dir_all(&root)?;
    ensure!(
        !is_link(&fs::symlink_metadata(&root)?),
        "Invalid update directory"
    );
    let dir = root.join(format!(
        "{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let result = async {
        use tokio::io::AsyncWriteExt;
        let extension = asset_name
            .rsplit('.')
            .next()
            .context("Missing file type")?
            .to_ascii_lowercase();
        let path = dir.join(format!("update.{extension}"));
        let mut file = tokio::fs::File::create_new(&path).await?;
        let mut total = 0;
        while let Some(chunk) = response.chunk().await? {
            total += chunk.len() as u64;
            ensure!(
                total <= signed.as_ref().map_or(2 << 30, |a| a.size_bytes),
                "Unexpected download size"
            );
            file.write_all(&chunk).await?;
        }
        ensure!(total > 0, "Empty download");
        file.sync_all().await?;
        drop(file);
        if let Some(artifact) = signed {
            ensure!(
                artifact.matches(&tokio::fs::read(&path).await?),
                "Invalid update"
            );
        }
        launch_installer(&dir, &path)
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

fn launch_installer(dir: &Path, path: &Path) -> Result<std::process::Child> {
    #[cfg(any(target_os = "macos", windows))]
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let script = dir.join("install.sh");
        write_new(&script, include_bytes!("install.sh"))?;
        let exe = env::current_exe()?;
        let app = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .context("Run Popcorn from its installed app bundle.")?;
        let mut cmd = Command::new("/bin/sh");
        cmd.process_group(0)
            .arg(script)
            .arg(path)
            .arg(std::process::id().to_string())
            .arg(app);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        let script = dir.join("install.ps1");
        write_new(&script, include_bytes!("install.ps1"))?;
        let exe = env::current_exe()?;
        let install_dir = exe.parent().context("Missing installation directory")?;
        let mut cmd = Command::new(
            system_tool(r"WindowsPowerShell\v1.0\powershell.exe")
                .context("Missing Windows directory")?,
        );
        cmd.creation_flags(0x08000200)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(script)
            .arg(path)
            .arg(install_dir);
        cmd
    };
    #[cfg(any(target_os = "macos", windows))]
    {
        Ok(cmd
            .current_dir(dir.parent().context("Missing installer directory")?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (dir, path);
        anyhow::bail!("Unsupported installer")
    }
}
fn bin_dirs() -> Vec<PathBuf> {
    let mut paths = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    if let Some(home) = dirs::home_dir() {
        paths.extend(
            [
                ".local/bin",
                ".opencode/bin",
                ".npm-global/bin",
                ".bun/bin",
                ".cargo/bin",
            ]
            .map(|p| home.join(p)),
        );
    }
    #[cfg(unix)]
    paths.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    if let Some(dir) = env::var_os("APPDATA") {
        paths.push(Path::new(&dir).join("npm"));
    }
    paths.retain(|p| p.is_absolute());
    paths
}
fn binary(name: &str) -> Option<PathBuf> {
    let filename = format!("{name}{}", env::consts::EXE_SUFFIX);
    let sibling = env::current_exe().ok().map(|p| p.with_file_name(&filename));
    // Only native executables may run or be saved as MCP commands.
    find_binary_in(sibling, &bin_dirs(), name, cfg!(windows), false)
}

fn find_binary_in(
    sibling: Option<PathBuf>,
    dirs: &[PathBuf],
    name: &str,
    windows: bool,
    detect_scripts: bool,
) -> Option<PathBuf> {
    let usable = |path: &PathBuf| {
        if windows {
            path.symlink_metadata()
                .is_ok_and(|m| m.is_file() && !is_link(&m))
        } else {
            path.is_file()
        }
    };
    if sibling.as_ref().is_some_and(usable) {
        return sibling;
    }
    let suffixes: &[&str] = if windows && detect_scripts {
        &[".exe", ".com", ".cmd", ".bat"]
    } else if windows {
        &[".exe", ".com"]
    } else {
        &[""]
    };
    suffixes.iter().find_map(|suffix| {
        let filename = format!("{name}{suffix}");
        dirs.iter().map(|dir| dir.join(&filename)).find(usable)
    })
}

pub fn tools() -> Vec<(String, bool)> {
    let paths = bin_dirs();
    [
        ("OpenCode", "opencode"),
        ("Claude Code", "claude"),
        ("Codex", "codex"),
    ]
    .into_iter()
    .map(|(name, bin)| {
        let found = (bin == "opencode" && Path::new("/Applications/OpenCode.app").exists())
            || dirs::home_dir().is_some_and(|home| {
                home.join(match bin {
                    "opencode" => ".config/opencode",
                    "claude" => ".claude",
                    _ => ".codex",
                })
                .exists()
            })
            || find_binary_in(None, &paths, bin, cfg!(windows), true).is_some();
        (name.into(), found)
    })
    .collect()
}
use anyhow::Context;
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};
fn field<'a>(v: &'a Value, names: &[&str]) -> Result<&'a str> {
    [v, &v["binding"], &v["endpoint"]]
        .into_iter()
        .find_map(|obj| names.iter().find_map(|k| obj[k].as_str()))
        .filter(|s| !s.is_empty())
        .context("missing endpoint field")
}

fn api_key() -> String {
    let Some(dir) = data_dir() else {
        return "{env:POPCORN_LOCAL_TOKEN}".into();
    };
    let path = dir.join("local_token");
    #[cfg(unix)]
    if let Some(home) = dirs::home_dir()
        && let Ok(tail) = path.strip_prefix(home)
    {
        return format!("{{file:~/{}}}", tail.display());
    }
    format!(
        "{{file:{}}}",
        std::path::absolute(&path).unwrap_or(path).display()
    )
}
fn providers(base: &str, list: &Value) -> Result<Value> {
    let rows = list
        .as_array()
        .or_else(|| list["endpoints"].as_array())
        .or_else(|| list["bindings"].as_array())
        .context("expected endpoint list")?;
    let mut output = json!({});
    let mut entries = vec![];
    let mut counts = std::collections::HashMap::new();
    for row in rows {
        let binding = row.get("binding").unwrap_or(row);
        if !binding["superseded_at_unix"].is_null()
            || binding["workload_kind"]
                .as_str()
                .is_some_and(|w| w != "chat_completions")
        {
            continue;
        }
        let id = crate::client::segment(field(row, &["binding_id", "endpoint_id", "id"])?)?;
        let model = field(row, &["model_id", "model"])?;
        let alias = field(row, &["node_alias", "node"])?;
        let alias = crate::state::friendly(alias, "This Computer");
        let slug = alias
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        let key = if slug.is_empty() { id.to_owned() } else { slug };
        let max_ctx = binding
            .pointer("/canaries/max_context_tokens")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .unwrap_or(32768);
        let max_out = (max_ctx / 4).clamp(1024, 4096);
        let verified = binding
            .pointer("/canaries/verified_at_unix")
            .and_then(Value::as_i64)
            .is_some_and(|t| t > 0);
        let tools_disabled =
            verified && binding.pointer("/canaries/tools").and_then(Value::as_bool) == Some(false);
        *counts.entry(key.clone()).or_insert(0) += 1;
        entries.push((key, id, model, alias, max_ctx, max_out, tools_disabled));
    }
    for (key, id, model, alias, max_ctx, max_out, tools_disabled) in entries {
        let short = crate::state::friendly(
            model
                .rsplit('/')
                .next()
                .unwrap_or(model)
                .trim_end_matches(".gguf"),
            "Model",
        )
        .chars()
        .take(48)
        .collect::<String>();
        let name = if counts[&key] > 1 {
            format!("Popcorn · {alias} · {short}")
        } else {
            format!("Popcorn · {alias}")
        };
        let key = if counts[&key] > 1 {
            format!("{key}-{id}")
        } else {
            key
        };
        let key = format!("popcorn-{key}");
        ensure!(output.get(&key).is_none(), "ambiguous provider ID {key}");
        let mut entry = json!({"name":model,"limit":{"context":max_ctx,"output":max_out}});
        if tools_disabled {
            entry["tool_call"] = json!(false);
        }
        output[key] = json!({"name":name,"npm":"@ai-sdk/openai-compatible",
            "options":{"baseURL":format!("{base}/e/{id}/v1"),"apiKey":api_key()},
            "models":{(model):entry}});
    }
    Ok(output)
}

pub fn sync_opencode(list: &Value) -> Result<String> {
    let path = dirs::home_dir()
        .context("Missing home directory")?
        .join(".config/opencode/opencode.json");
    merge(&path, list)
}
fn merge(path: &Path, list: &Value) -> Result<String> {
    let base = "http://127.0.0.1:7410";
    let providers = providers(base, list)?;
    let empty = providers == json!({});
    if empty && !path.exists() {
        return Ok("Add a chat model before syncing to OpenCode.".into());
    }
    ensure!(!path.is_symlink(), "Invalid configuration path");
    let old = match fs::read(path) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut doc: Value = serde_json::from_slice(old.as_deref().unwrap_or(b"{}"))?;
    let registry = doc
        .as_object_mut()
        .context("expected JSON object")?
        .entry("provider")
        .or_insert(json!({}))
        .as_object_mut()
        .context("expected provider object")?;
    let before = registry.len();
    let prefix = format!("{base}/e/");
    registry.retain(|_, v| {
        !v["options"]["baseURL"].as_str().is_some_and(|url| {
            url.starts_with(&prefix) || url.starts_with("http://127.0.0.1:7410/e/")
        })
    });
    if empty && before == registry.len() {
        return Ok("Add a chat model before syncing to OpenCode.".into());
    }
    for (key, entry) in providers.as_object().unwrap() {
        if let Some(existing) = registry.get(key) {
            ensure!(
                existing == entry,
                "refusing to replace existing provider {key}"
            );
        }
        registry.insert(key.clone(), entry.clone());
    }
    let text = serde_json::to_string_pretty(&doc)?;

    save_config(path, old, &text)?;
    Ok(if empty {
        "Old Popcorn providers removed. Add a chat model to sync."
    } else {
        "OpenCode synced. Pick Popcorn in OpenCode."
    }
    .into())
}
fn save_config(path: &Path, old: Option<Vec<u8>>, text: &str) -> Result<()> {
    if old.as_deref() == Some(text.as_bytes()) {
        return Ok(());
    }
    fs::create_dir_all(path.parent().context("Missing directory")?)?;
    if let Some(original) = old {
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        let mut backup = path.with_extension(format!("{ext}.bak"));
        if backup.exists() {
            backup = path.with_extension(format!(
                "{ext}.{}.bak",
                chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
            ));
        }
        write_new(&backup, &original)?;
        let stage = path.with_extension(format!("{}.tmp", std::process::id()));
        write_new(&stage, text.as_bytes())?;
        let result = (|| -> Result<()> {
            ensure!(fs::read(path)? == original, "Configuration changed");
            fs::rename(&stage, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(stage);
        }
        result?;
    } else {
        write_new(path, text.as_bytes())?
    }
    Ok(())
}
pub fn connect_tool(tool: &str) -> Result<String> {
    let home = dirs::home_dir().context("Missing home directory")?;
    let popcorn = binary("popcorn").context("Install the Popcorn CLI first.")?;
    configure_tool(tool, &home, &popcorn)
}
fn configure_tool(tool: &str, home: &Path, popcorn: &Path) -> Result<String> {
    let (name, path) = match tool {
        "claude" => ("Claude Code", home.join(".claude.json")),
        "codex" => ("Codex", home.join(".codex/config.toml")),
        _ => anyhow::bail!("Unknown tool"),
    };
    ensure!(!path.is_symlink(), "Invalid configuration path");
    let old = match fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let text = if tool == "claude" {
        let mut doc: Value = serde_json::from_slice(old.as_deref().unwrap_or(b"{}"))?;
        let servers = doc
            .as_object_mut()
            .context("Invalid Claude config")?
            .entry("mcpServers")
            .or_insert(json!({}))
            .as_object_mut()
            .context("Invalid MCP settings")?;
        servers.insert(
            "popcorn".into(),
            json!({"type":"stdio","command":popcorn,"args":["mcp"]}),
        );
        serde_json::to_string_pretty(&doc)?
    } else {
        codex_config(old.as_deref().unwrap_or_default(), popcorn)?
    };
    save_config(&path, old, &text)?;
    Ok(format!("{name} connected. Restart {name} to use Popcorn."))
}
// Let Codex parse TOML on a private copy, then commit with the same backup
// and concurrent edit checks as the JSON integrations.
fn codex_config(old: &[u8], popcorn: &Path) -> Result<String> {
    let Some(codex) = binary("codex").or_else(|| {
        let bundled = Path::new("/Applications/Codex.app/Contents/Resources/codex");
        (cfg!(target_os = "macos") && bundled.is_file()).then(|| bundled.to_path_buf())
    }) else {
        let mut text = std::str::from_utf8(old)?.to_owned();
        ensure!(
            text.lines().all(|line| {
                let trimmed = line
                    .split('#')
                    .next()
                    .unwrap_or_default()
                    .replace([' ', '\t', '"', '\''], "");
                !trimmed.contains("mcp_servers.popcorn")
                    && !trimmed.starts_with("mcp_servers=")
                    && !trimmed.starts_with("popcorn=")
            }),
            "Install the Codex CLI to merge existing MCP settings."
        );
        text.push_str(&format!(
            "\n[mcp_servers.popcorn]\ncommand = {}\nargs = [\"mcp\"]\n",
            serde_json::to_string(popcorn)?
        ));
        return Ok(text);
    };
    let dir = env::temp_dir().join(format!(
        "popcorn-codex-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let result = (|| {
        let config = dir.join("config.toml");
        write_new(&config, old)?;
        let mut cmd = std::process::Command::new(codex);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let status = cmd
            .env("CODEX_HOME", &dir)
            .current_dir(&dir)
            .args(["mcp", "add", "popcorn", "--"])
            .arg(popcorn)
            .arg("mcp")
            .output()?;
        ensure!(status.status.success(), "Couldn’t merge Codex settings.");
        let text = fs::read_to_string(config)?;
        ensure!(
            text.contains("[mcp_servers.popcorn]"),
            "Codex didn’t add Popcorn."
        );
        Ok(text)
    })();
    fs::remove_dir_all(dir)?;
    result
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}
#[test]
fn same_alias_different_bindings() {
    let config = providers(
        "http://127.0.0.1:7410",
        &json!([{"node":"desk","id":"a","model":"x"},{"node":"desk","id":"b","model":"x"}]),
    )
    .unwrap();
    for id in ["a", "b"] {
        assert_eq!(
            config[format!("popcorn-desk-{id}")]["options"]["baseURL"],
            format!("http://127.0.0.1:7410/e/{id}/v1")
        );
    }
}

#[test]
fn opencode_merge_preserves_config_and_rejects_collisions() -> Result<()> {
    let dir = env::temp_dir().join(format!(
        "popcorn-desktop-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&dir)?;
    let path = dir.join("opencode.json");
    let original = br#"{"theme":"light","provider":{"popcorn-other":{"name":"Other"}}}"#;
    fs::write(&path, original)?;
    let endpoints = json!({"bindings":[
        {"binding":{"node_alias":"My Desk","binding_id":"a","model_id":"example","workload_kind":"chat_completions","canaries":{"max_context_tokens":16384}}},
        {"node":"old","id":"b","model":"y","superseded_at_unix":123},
        {"node":"embed","id":"c","model":"z","workload_kind":"embeddings"}
    ]});
    merge(&path, &endpoints)?;
    assert_eq!(fs::read(dir.join("opencode.json.bak"))?, original);
    let saved = fs::read(&path)?;
    let doc: Value = serde_json::from_slice(&saved)?;
    assert_eq!(doc["theme"], "light");
    assert_eq!(doc["provider"].as_object().unwrap().len(), 2);
    let desk = &doc["provider"]["popcorn-my-desk"];
    assert_eq!(desk["options"]["apiKey"], api_key());
    assert_eq!(desk["name"], "Popcorn · My Desk");
    if data_dir().is_some() {
        assert!(api_key().starts_with("{file:") && api_key().ends_with("local_token}"));
    }
    assert_eq!(desk["models"]["example"]["limit"]["output"], 4096);
    merge(&path, &endpoints)?;
    assert!(merge(&path, &json!([{"node":"other","id":"a","model":"y"}])).is_err());
    assert_eq!(fs::read(&path)?, saved);
    merge(
        &path,
        &json!([{"node":"My Desk","id":"changed","model":"y"}]),
    )?;
    let changed: Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(
        changed["provider"]["popcorn-my-desk"]["options"]["baseURL"],
        "http://127.0.0.1:7410/e/changed/v1"
    );
    merge(&path, &json!([]))?;
    let cleared: Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(
        cleared["provider"],
        json!({"popcorn-other":{"name":"Other"}})
    );
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn release_precedence() -> Result<()> {
    assert!(newer("0.1.0", "0.2.0")?);
    assert!(!newer("0.1.0", "0.1.0")?);
    assert!(!newer("0.1.0", "0.1.0+build")?);
    assert!(newer("0.1.0-rc.2", "0.1.0-rc.10")?);
    assert!(!newer("0.1.0", "0.1.0-rc")?);
    assert!(newer("0.1.0", "0.01.0").is_err());
    Ok(())
}

// Build metadata doesn't affect precedence. A final release outranks every prerelease.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'a> {
    Number(usize, &'a str),
    Text(&'a str),
}
fn newer(current: &str, latest: &str) -> Result<bool> {
    fn parse(raw: &str) -> Result<([u64; 3], bool, Vec<Identifier<'_>>)> {
        let valid =
            |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let raw = if let Some((s, build)) = raw.split_once('+') {
            ensure!(build.split('.').all(valid), "Invalid build");
            s
        } else {
            raw
        };
        let (core, pre) = raw
            .split_once('-')
            .map_or((raw, None), |(c, p)| (c, Some(p)));
        let mut parts = core.split('.');
        let mut numbers = [0; 3];
        for n in &mut numbers {
            let part = parts.next().context("Missing version number")?;
            ensure!(
                part.bytes().all(|b| b.is_ascii_digit()) && (part == "0" || !part.starts_with('0')),
                "Invalid version"
            );
            *n = part.parse()?;
        }
        ensure!(parts.next().is_none(), "Invalid version");
        let mut ids = Vec::new();
        if let Some(pre) = pre {
            for part in pre.split('.') {
                ensure!(valid(part), "Invalid prerelease");
                ids.push(if part.bytes().all(|b| b.is_ascii_digit()) {
                    ensure!(part == "0" || !part.starts_with('0'), "Invalid prerelease");
                    Identifier::Number(part.len(), part)
                } else {
                    Identifier::Text(part)
                });
            }
        }
        Ok((numbers, pre.is_none(), ids))
    }
    Ok(parse(latest)? > parse(current)?)
}

#[test]
fn desktop_preferences_round_trip() -> Result<()> {
    let dir = env::temp_dir().join(format!(
        "pop-prefs-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let prefs = DesktopPrefs {
        auto_update: true,
        banner_dismissed: true,
        dark_mode: Some(false),
        onboarding_step: Some(3),
        onboarding_paused: true,
    };
    prefs.save(&dir)?;
    assert_eq!(DesktopPrefs::load(&dir), prefs);
    fs::remove_dir_all(dir)?;
    Ok(())
}

pub fn data_dir() -> Option<std::path::PathBuf> {
    env::var_os("POPCORN_DATA_DIR")
        .map(Into::into)
        .or_else(|| dirs::data_local_dir().map(|d| d.join("popcorn")))
}

#[derive(Default, Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DesktopPrefs {
    pub auto_update: bool,
    pub banner_dismissed: bool,
    pub dark_mode: Option<bool>,
    #[serde(default)]
    pub onboarding_step: Option<usize>,
    #[serde(default)]
    pub onboarding_paused: bool,
}
impl DesktopPrefs {
    pub fn load(dir: &Path) -> Self {
        fs::read(dir.join("desktop_prefs.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        let stage = dir.join(format!(
            ".prefs-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        write_new(&stage, &serde_json::to_vec_pretty(self)?)?;
        fs::rename(stage, dir.join("desktop_prefs.json"))?;
        Ok(())
    }
}

#[test]
fn platform_matching_prioritizes_native_packages() {
    assert_eq!(rank_for("macos", "aarch64", "Popcorn-aarch64.dmg"), Some(0));
    assert_eq!(
        rank_for("macos", "x86_64", "Popcorn-universal.dmg"),
        Some(1)
    );
    assert_eq!(rank_for("macos", "aarch64", "Popcorn-1-arm64.dmg"), Some(0));
    assert_eq!(rank_for("macos", "x86_64", "Popcorn-1-arm64.dmg"), None);
    assert_eq!(rank_for("macos", "x86_64", "Popcorn-1-x86_64.dmg"), Some(0));
    assert_eq!(
        rank_for("windows", "x86_64", "Popcorn-windows-x64.zip"),
        Some(0)
    );
    assert_eq!(rank_for("windows", "x86_64", "Popcorn.exe"), Some(1));
    assert_eq!(
        rank_for("windows", "x86_64", "Popcorn-1.2.3-x64.msi"),
        Some(2)
    );
    assert_eq!(rank_for("windows", "x86_64", "Popcorn-arm64.exe"), None);
    assert_eq!(
        rank_for("linux", "x86_64", "Popcorn-linux-x86_64.AppImage"),
        Some(0)
    );
    assert_eq!(
        rank_for("linux", "x86_64", "popcorn-linux-amd64.deb"),
        Some(1)
    );
    assert_eq!(
        rank_for("linux", "x86_64", "popcorn_0.1.11_amd64.deb"),
        Some(1)
    );
    assert_eq!(rank_for("linux", "x86_64", "popcorn-linux-arm64.deb"), None);
    assert_eq!(
        rank_for("linux", "aarch64", "Popcorn-0.1.11-aarch64.AppImage"),
        Some(0)
    );
    assert_eq!(
        rank_for("linux", "aarch64", "popcorn-linux-arm64.deb"),
        Some(1)
    );
    assert_eq!(
        rank_for("macos", "aarch64", "Popcorn-macos-arm64.dmg"),
        Some(0)
    );
    assert_eq!(
        rank_for("macos", "x86_64", "Popcorn-macos-x86_64.dmg"),
        Some(0)
    );
    assert_eq!(
        rank_for("windows", "x86_64", "Popcorn-windows-x64.msi"),
        Some(2)
    );
}

#[test]
fn release_notes_are_plain_text() {
    assert_eq!(
        release_notes("## Changes\n- **Better** [sync](https://example.test)"),
        "Changes Better sync"
    );
}

#[test]
fn claude_merge_preserves_servers_and_invalid_config() -> Result<()> {
    let home = env::temp_dir().join(format!(
        "popcorn-test-claude-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&home)?;
    let path = home.join(".claude.json");
    let bin = home.join("Popcorn Tools/popcorn");
    let original = br#"{"theme":"dark","mcpServers":{"demo":{"command":"demo"}}}"#;
    fs::write(&path, original)?;
    configure_tool("claude", &home, &bin)?;
    let saved: Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(fs::read(home.join(".claude.json.bak"))?, original);
    assert_eq!(saved["theme"], "dark");
    assert_eq!(saved["mcpServers"]["demo"]["command"], "demo");
    assert_eq!(saved["mcpServers"]["popcorn"]["command"], json!(bin));
    assert_eq!(saved["mcpServers"]["popcorn"]["args"], json!(["mcp"]));
    fs::write(&path, b"{")?;
    assert!(configure_tool("claude", &home, &bin).is_err());
    assert_eq!(fs::read(&path)?, b"{");
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn windows_binary_precedence() -> Result<()> {
    let root = env::temp_dir().join(format!(
        "popcorn-test-bin-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let dirs = [root.join("npm"), root.join("bin")];
    fs::create_dir(&root)?;
    for dir in &dirs {
        fs::create_dir(dir)?;
    }
    let sibling = root.join("codex.exe");
    let lookup = || find_binary_in(Some(sibling.clone()), &dirs, "codex", true, true);
    fs::create_dir(dirs[0].join("codex.exe"))?;
    assert_eq!(lookup(), None);
    for path in [
        dirs[0].join("codex.bat"),
        dirs[0].join("codex.cmd"),
        dirs[1].join("codex.com"),
        dirs[1].join("codex.exe"),
        sibling.clone(),
    ] {
        fs::write(&path, b"")?;
        let native = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("exe" | "com")
        );
        assert_eq!(
            find_binary_in(Some(sibling.clone()), &dirs, "codex", true, false),
            native.then(|| path.clone())
        );
        assert_eq!(lookup(), Some(path));
    }
    assert_eq!(find_binary_in(None, &dirs, "codex", false, false), None);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn msi_updates_never_fall_back_to_file_copy() {
    let rank = |name, managed| installer_rank("windows", "x86_64", name, managed);
    assert_eq!(rank("Popcorn-windows-x64.msi", true), Some(0));
    assert_eq!(rank("Popcorn-windows-x64.zip", true), None);
    assert_eq!(rank("Popcorn.exe", true), None);
    assert_eq!(rank("Popcorn-windows-arm64.msi", true), None);
    assert_eq!(rank("Popcorn-windows-x64.zip", false), Some(0));
}
