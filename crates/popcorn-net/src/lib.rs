//! Hybrid QUIC transport and Popcorn's application authentication boundary.
#![forbid(unsafe_code)]

pub mod auth;
pub mod bootstrap;
pub mod protocol;
pub mod transport;

pub use auth::*;
pub use bootstrap::*;
pub use protocol::*;
pub use transport::*;

pub const POPCORN_PQ_ALPN: &[u8] = b"popcorn/pq/1";
pub const POPCORN_BOOTSTRAP_ALPN: &[u8] = b"popcorn/bootstrap/1";
pub const POPCORN_LAN_WEIGHTS_ALPN: &[u8] = b"popcorn/lan-weights/1";

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("transport failed")]
    Transport,
    #[error("hybrid TLS handshake or ALPN mismatch")]
    Handshake,
    #[error("unauthorized peer, operation or proof")]
    Unauthorized,
    #[error("session expired")]
    Expired,
    #[error("protocol timed out")]
    Timeout,
    #[error("invalid or oversized frame")]
    Frame,
    #[error("invalid model length or digest")]
    Integrity,
    #[error("bootstrap capability already claimed or cancelled")]
    Consumed,
    #[error("invalid offline command or validity interval")]
    Intent,
    #[error(transparent)]
    Pqc(#[from] popcorn_pqc::PqcError),
    #[error("invalid record")]
    Core(#[from] popcorn_core::CoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type NetResult<T> = Result<T, NetError>;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn require(ok: bool) -> NetResult<()> {
    if ok {
        Ok(())
    } else {
        Err(NetError::Unauthorized)
    }
}
