//! Durable Collective history and separate, private Node state.
#![forbid(unsafe_code)]
pub mod collective_db;
pub mod forecast;
mod governance;
pub mod node_state;
pub mod requests_store;
mod retention;
pub use collective_db::*;
pub use forecast::*;
pub use node_state::*;
pub use requests_store::*;
pub use retention::*;

pub const DEFAULT_COLLECTIVE_DB_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
pub const GOVERNANCE_RESERVE_BYTES: u64 = 16 * 1024 * 1024;
pub const WAL_COMPACTION_RESERVE_BYTES: u64 = 24 * 1024 * 1024;
pub const HISTORY_BUDGET_BYTES: u64 = 88 * 1024 * 1024;
pub const SAMPLE_INTERVAL_SECS: i64 = 300;
const DAY: i64 = 86400;
pub const RAW_RETENTION_SECS: i64 = 30 * DAY;
pub const HOURLY_RETENTION_SECS: i64 = 90 * DAY;
pub const DAILY_RETENTION_SECS: i64 = 395 * DAY;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] popcorn_core::CoreError),
    #[error(transparent)]
    Pqc(#[from] popcorn_pqc::PqcError),
    #[error("invalid store operation: {0}")]
    Invalid(&'static str),
    #[error("seal pending leaves before continuing")]
    SealRequired,
    #[error("missing previous signed batch")]
    Gap,
    #[error("five open requests already present")]
    RequestLimit,
    #[error("model storage quota exceeded")]
    Quota,
    #[error("410 Gone")]
    Gone,
    #[error("budget cannot hold protected data")]
    Budget,
}
pub type Result<T> = std::result::Result<T, StoreError>;
fn connect(path: &std::path::Path) -> Result<rusqlite::Connection> {
    let db = rusqlite::Connection::open(path)?;
    db.execute_batch(
        "PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON; PRAGMA auto_vacuum=FULL; 
         PRAGMA journal_mode=WAL; PRAGMA temp_store=MEMORY; PRAGMA journal_size_limit=4194304;",
    )?;
    Ok(db)
}
