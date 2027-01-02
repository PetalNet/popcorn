#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use popcorn_node::*;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};

#[derive(Parser)]
#[command(version, about = "Popcorn local inference Node")]
struct Args {
    #[arg(long, env = "POPCORN_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, default_value = "127.0.0.1:7410")]
    listen: SocketAddr,
    #[arg(long)]
    p2p_port: Option<u16>,
    #[arg(long)]
    node_alias: Option<String>,
    #[arg(long,value_parser=["auto","dedicated","manual"])]
    sharing_profile: Option<String>,
    #[arg(long)]
    no_mdns: bool,
    #[arg(long)]
    no_relay: bool,
    #[arg(long)]
    enable_classifier: bool,
    #[arg(long, default_value = "http://127.0.0.1:7411/classify")]
    classifier_url: String,
    #[arg(long)]
    enable_cpu: bool,
    #[arg(long)]
    household_lan: bool,
    /// Opt in to a background release check against a static HTTPS manifest.
    #[arg(long, requires = "release_keys")]
    update_manifest: Option<String>,
    /// JSON array of pinned ML-DSA-65 public keys in hexadecimal.
    #[arg(long)]
    release_keys: Option<PathBuf>,
}
#[cfg(windows)]
fn attach_parent_console() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const ERROR_ACCESS_DENIED: i32 = 5; // Already attached (e.g. a debug build).
    // SAFETY: The sentinel requires no process handle. Attach before starting
    // runtime threads, since Windows may replace the process standard handles.
    (unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 })
        || std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED)
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    let has_console = attach_parent_console();
    #[cfg(not(windows))]
    let has_console = true;
    run(has_console)
}

#[tokio::main]
async fn run(has_console: bool) -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter("popcorn_node=info")
        .init();
    let args = Args::parse();
    let defaults = NodeConfig::default();
    let config = NodeConfig {
        data_dir: args.data_dir.unwrap_or(defaults.data_dir),
        loopback_bind: args.listen,
        node_alias: args.node_alias.unwrap_or(defaults.node_alias),
        p2p_bind_addr: args.p2p_port.map(|p| ([0, 0, 0, 0], p).into()),
        enable_mdns_lan: !args.no_mdns,
        relay_mode: if args.no_relay {
            RelayMode::Disabled
        } else {
            RelayMode::Default
        },
        sharing_profile_override: args
            .sharing_profile
            .map(|p| serde_json::from_value(serde_json::Value::String(p)))
            .transpose()?,
        ntfy_webhook_url: std::env::var("POPCORN_NTFY_WEBHOOK_URL").ok(),
        enable_cpu: args.enable_cpu,
        household_lan: args.household_lan,
        policy_classifier: if args.enable_classifier {
            Some(Arc::new(popcorn_runtime::LocalHttpClassifier::new(
                &args.classifier_url,
            )?))
        } else {
            None
        },
        ..defaults
    };
    let node = PopcornNode::new(config).await?;
    let addr = node.bind_http().await?;
    tracing::info!(%addr,"loopback ready");
    if let (Some(url), Some(path)) = (args.update_manifest, args.release_keys) {
        tokio::spawn(async move {
            let check = async {
                let pins = serde_json::from_slice(&tokio::fs::read(path).await?)?;
                updater::Updater::new(pins)?.check(&url).await
            };
            match check.await {
                Ok(manifest) => {
                    tracing::info!(version=%manifest.body.version,"verified release manifest")
                }
                Err(_) => tracing::warn!("release check unavailable"),
            }
        });
    }
    // A detached desktop or startup launch has no console to deliver Ctrl+C.
    // Keep serving until stopped externally, retaining any inherited pipes.
    if !has_console {
        std::future::pending::<()>().await;
    }
    tokio::signal::ctrl_c().await?;
    node.shutdown().await;
    Ok(())
}
