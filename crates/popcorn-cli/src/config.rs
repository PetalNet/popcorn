use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, Item, Table, value};

pub fn save_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let file = staged(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.persist_noclobber(path)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(())
}

fn staged(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let parent = path.parent().context("missing parent")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    ensure!(!path.is_symlink(), "refusing symlink: {}", path.display());
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn replace(path: &Path, old: Option<&[u8]>, bytes: &[u8], timestamp: bool) -> Result<()> {
    let Some(old) = old else {
        return save_new(path, bytes);
    };
    if bytes == old {
        return Ok(());
    }
    let mut backup = path.as_os_str().to_owned();
    if timestamp || PathBuf::from(format!("{}.bak", path.display())).exists() {
        backup.push(format!(
            ".{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
        ));
    }
    backup.push(".bak");
    save_new(Path::new(&backup), old)?;
    let file = staged(path, bytes)?;
    ensure!(
        read(path)?.as_deref() == Some(old),
        "configuration changed, aborting"
    );
    file.persist(path)?;
    Ok(())
}

pub fn link(dir: &Path, url: &str, interactive: bool) -> Result<()> {
    let home = dirs::home_dir().context("cannot locate home directory")?;
    let paths = std::env::var_os("PATH").unwrap_or_default();
    link_in(dir, url, interactive, &home, &paths)
}

fn link_in(
    dir: &Path,
    url: &str,
    interactive: bool,
    home: &Path,
    paths: &std::ffi::OsStr,
) -> Result<()> {
    let args = [
        "--data-dir",
        dir.to_str().context("non-UTF8 data directory")?,
        "--node-url",
        url,
        "mcp",
    ];
    for (name, path, key) in [
        ("claude", home.join(".claude.json"), "mcpServers"),
        (
            "opencode",
            home.join(".config/opencode/opencode.json"),
            "mcp",
        ),
        ("codex", home.join(".codex/config.toml"), "mcp_servers"),
    ] {
        if !std::env::split_paths(paths).any(|p| {
            p.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                .is_file()
        }) {
            continue;
        }
        let old = read(&path)?;
        let (new, diff) = if name == "codex" {
            let mut doc =
                std::str::from_utf8(old.as_deref().unwrap_or_default())?.parse::<DocumentMut>()?;
            if !doc.contains_key(key) {
                doc[key] = Item::Table(Table::new());
            }
            let servers = doc[key].as_table_mut().context("invalid mcp_servers")?;
            if servers.contains_key("popcorn") {
                continue;
            }
            let mut entry = Table::new();
            entry["command"] = value("popcorn");
            entry["args"] = value(args.into_iter().collect::<toml_edit::Array>());
            let diff = format!("[mcp_servers.popcorn]\n{entry}");
            servers["popcorn"] = Item::Table(entry);
            (doc.to_string(), diff)
        } else {
            let mut doc: Value = serde_json::from_slice(old.as_deref().unwrap_or(b"{}"))?;
            let servers = doc
                .as_object_mut()
                .context("expected JSON object")?
                .entry(key)
                .or_insert(json!({}))
                .as_object_mut()
                .context("invalid MCP servers")?;
            if servers.contains_key("popcorn") {
                continue;
            }
            let entry = if name == "opencode" {
                json!({"type":"local","command":std::iter::once("popcorn").chain(args).collect::<Vec<_>>()})
            } else {
                json!({"command":"popcorn","args":args})
            };
            let diff = format!("{key}.popcorn = {entry}");
            servers.insert("popcorn".into(), entry);
            (serde_json::to_string_pretty(&doc)?, diff)
        };
        eprintln!("{}\n+ {diff}", path.display());
        if !interactive || crate::init::ask("Apply this addition? (yes/no)", "no")? == "yes" {
            replace(&path, old.as_deref(), new.as_bytes(), true)?;
        }
    }
    eprintln!(
        "Starter prompt: Check popcorn_availability, then inspect my selected binding before calling popcorn_chat."
    );
    Ok(())
}

#[test]
fn harness_additions_are_scoped_and_backed_up() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let url = "http://127.0.0.1:7777";
    for name in ["opencode", "codex", "claude"] {
        fs::write(
            home.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            [],
        )
        .unwrap();
    }
    let codex = home.join(".codex/config.toml");
    let original = "# preserve\nmodel = 'mine'\n";
    save_new(&codex, original.as_bytes()).unwrap();
    link_in(home, url, false, home, home.as_os_str()).unwrap();
    let doc = fs::read_to_string(&codex).unwrap();
    assert!(doc.starts_with(original));
    let parsed = doc.parse::<DocumentMut>().unwrap();
    assert_eq!(
        parsed["mcp_servers"]["popcorn"]["command"].as_str(),
        Some("popcorn")
    );
    let backup = fs::read_dir(home.join(".codex"))
        .unwrap()
        .flatten()
        .find(|f| f.path().extension().unwrap() == "bak")
        .unwrap();
    assert_eq!(fs::read_to_string(backup.path()).unwrap(), original);
    for (path, k) in [
        (".claude.json", "mcpServers"),
        (".config/opencode/opencode.json", "mcp"),
    ] {
        let doc: Value = serde_json::from_slice(&fs::read(home.join(path)).unwrap()).unwrap();
        assert!(doc[k]["popcorn"].to_string().contains(url));
    }
    link_in(home, url, false, home, home.as_os_str()).unwrap();
    assert_eq!(fs::read_dir(home.join(".codex")).unwrap().count(), 2);
}
