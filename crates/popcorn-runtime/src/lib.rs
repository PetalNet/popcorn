//! Local compute inventory, admission, model storage and inference supervision.
pub mod catalog;
pub mod classifier;
pub mod hardware;
pub mod idle;
pub mod worker;

pub use catalog::*;
pub use classifier::*;
pub use hardware::*;
pub use idle::*;
use popcorn_core::{InterruptionPayload, PopcornErrorCode};
pub use worker::*;

pub type Result<T> = std::result::Result<T, RuntimeError>;

#[derive(thiserror::Error)]
pub enum RuntimeError {
    #[error("I/O failure: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP request failed")]
    Http(#[from] reqwest::Error),
    #[error("invalid JSON")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("model storage quota exceeded")]
    QuotaExceeded,
    #[error("SHA-256 mismatch")]
    HashMismatch,
    #[error("{0}")]
    Code(PopcornErrorCode),
    #[error("interrupted: {}", .0.reason)]
    Interrupted(InterruptionPayload),
}
// Never include partial completions, response bodies or request URLs in Debug.
impl std::fmt::Debug for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl RuntimeError {
    pub fn code(&self) -> Option<PopcornErrorCode> {
        match self {
            Self::Code(c) => Some(*c),
            Self::Interrupted(p) => Some(p.reason),
            _ => None,
        }
    }
}
pub(crate) fn local_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
fn probe(command: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd.args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
