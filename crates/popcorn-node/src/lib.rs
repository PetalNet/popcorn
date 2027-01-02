//! Local Popcorn daemon. Prompts only cross the worker and authenticated inference streams.
#![forbid(unsafe_code)]
pub mod http;
mod inference;
mod membership;
mod models;
mod peer;
mod phone;
mod state;
mod telemetry;
pub mod updater;
pub use iroh::{EndpointAddr, RelayMode};
pub use membership::{CollectiveSummary, InviteBundle};
pub use models::ModelSource;
pub use popcorn_core::*;
pub use popcorn_pqc::{AdmissionPolicy, ContactHint};
pub use popcorn_runtime::{HardwareSnapshot, PolicyClassifier};
pub use state::{CollectiveHandle, PopcornNode};

use chrono::{Local, Utc};
use popcorn_core::PopcornErrorCode as Code;
use popcorn_net as net;
use popcorn_pqc::*;
use popcorn_runtime as rt;
use popcorn_store as db;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
fn now() -> i64 {
    Utc::now().timestamp()
}

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("{0}")]
    Code(Code),
    #[error("{}", .0.message)]
    Wire(WireError),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("unknown resource")]
    Missing,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Pqc(#[from] PqcError),
    #[error(transparent)]
    Network(#[from] net::NetError),
    #[error(transparent)]
    Store(#[from] db::StoreError),
    #[error("invalid JSON")]
    Json(#[from] serde_json::Error),
    #[error("download failed")]
    Download(#[from] reqwest::Error),
    #[error(transparent)]
    Runtime(#[from] rt::RuntimeError),
}
impl NodeError {
    pub fn code(&self) -> Option<Code> {
        match self {
            Self::Code(c) => Some(*c),
            Self::Wire(w) => Some(w.code),
            Self::Runtime(e) => e.code(),
            Self::Store(db::StoreError::Gone) => Some(Code::BindingSuperseded),
            Self::Network(_) => Some(Code::PeerDisconnected),
            _ => None,
        }
    }
}
pub type Result<T> = std::result::Result<T, NodeError>;
use NodeError::{Invalid, Missing};
fn ensure(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Invalid("invalid or unauthorized operation"))
    }
}

#[derive(Clone)]
pub struct NodeConfig {
    pub data_dir: PathBuf,
    pub loopback_bind: SocketAddr,
    pub node_alias: String,
    pub sharing_profile: SharingProfile,
    /// Explicit command-line selection takes precedence over persisted preferences.
    pub sharing_profile_override: Option<SharingProfile>,
    pub quiet_hours: QuietHoursSchedule,
    pub storage_quota_bytes: u64,
    pub ntfy_webhook_url: Option<String>,
    pub policy_classifier: Option<Arc<dyn PolicyClassifier>>,
    pub p2p_bind_addr: Option<SocketAddr>,
    pub enable_mdns_lan: bool,
    pub relay_mode: RelayMode,
    pub enable_cpu: bool,
    pub household_lan: bool,
    /// Trusted, local-only per-workload process adapters. Never accepted over HTTP or P2P.
    pub workers: BTreeMap<WorkloadKind, rt::WorkerConfig>,
    pub activity_monitor: Arc<dyn rt::ActivityMonitor>,
    pub confirm_invite: Option<fn(&MlDsa65PublicKey) -> bool>,
}
fn default_node_alias() -> String {
    let hostname = ["COMPUTERNAME", "HOSTNAME"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|name| !name.trim().is_empty())
        .or_else(|| {
            let mut cmd = std::process::Command::new("hostname");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let output = cmd.output().ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        })
        .unwrap_or_default();
    let name = hostname.trim();
    let alias: String = name
        .strip_suffix(".local")
        .unwrap_or(name)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(36)
        .collect();
    if alias.is_empty() {
        "My Computer".into()
    } else {
        alias.trim_end().to_owned()
    }
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            data_dir: dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("popcorn"),
            loopback_bind: ([127, 0, 0, 1], 7410).into(),
            node_alias: default_node_alias(),
            sharing_profile: SharingProfile::Auto,
            sharing_profile_override: None,
            quiet_hours: Default::default(),
            storage_quota_bytes: 60_000_000_000,
            ntfy_webhook_url: None,
            policy_classifier: None,
            p2p_bind_addr: None,
            enable_mdns_lan: true,
            relay_mode: RelayMode::Disabled,
            enable_cpu: false,
            household_lan: false,
            workers: Default::default(),
            activity_monitor: Arc::new(rt::OsActivityMonitor::default()),
            confirm_invite: None,
        }
    }
}
