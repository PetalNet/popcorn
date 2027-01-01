use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Crate-level error type for `popcorn-core` validation, serialization, and domain invariants.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("CBOR serialization failed: {0}")]
    CborEncode(String),

    #[error("CBOR deserialization failed: {0}")]
    CborDecode(String),

    #[error("CBOR payload is empty")]
    EmptyCborPayload,

    #[error("CBOR payload has {trailing} trailing byte(s)")]
    TrailingCborBytes { trailing: usize },

    #[error("CBOR map contains duplicate canonical key")]
    DuplicateCborMapKey,

    #[error("CBOR payload contains non-finite float (NaN)")]
    NonFiniteFloat,

    #[error("invalid hex identifier: {0}")]
    InvalidHexId(String),

    #[error("invalid identifier length: expected {expected} bytes, got {actual}")]
    InvalidIdLength { expected: usize, actual: usize },

    #[error("invalid quiet hours schedule: {0}")]
    InvalidSchedule(String),

    #[error("invalid binding ID, expected 1–64 ASCII letters, digits, underscores or hyphens")]
    InvalidBindingId,

    #[error("invalid model descriptor: {0}")]
    InvalidModelDescriptor(String),

    #[error("invalid model request: {0}")]
    InvalidModelRequest(String),
}

/// Canonical typed wire/HTTP/MCP interruption and error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopcornErrorCode {
    NodePreempted,
    QuietHours,
    PeerDisconnected,
    BindingSuperseded,
    QueueFull,
    UnsupportedCapability,
    PolicyRejected,
    ColdStartTimeout,
    TargetBusyOtherModel,
}

impl PopcornErrorCode {
    /// Wire/JSON string representation of the error code.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::NodePreempted => "node_preempted",
            Self::QuietHours => "quiet_hours",
            Self::PeerDisconnected => "peer_disconnected",
            Self::BindingSuperseded => "binding_superseded",
            Self::QueueFull => "queue_full",
            Self::UnsupportedCapability => "unsupported_capability",
            Self::PolicyRejected => "policy_rejected",
            Self::ColdStartTimeout => "cold_start_timeout",
            Self::TargetBusyOtherModel => "target_busy_other_model",
        }
    }

    /// Canonical HTTP status code associated with this Popcorn error code.
    pub const fn http_status(&self) -> u16 {
        match self {
            Self::NodePreempted => 503,
            Self::QuietHours => 503,
            Self::PeerDisconnected => 502,
            Self::BindingSuperseded => 410,
            Self::QueueFull => 429,
            Self::UnsupportedCapability => 400,
            Self::PolicyRejected => 403,
            Self::ColdStartTimeout => 504,
            Self::TargetBusyOtherModel => 409,
        }
    }

    /// Whether this error represents a mid-stream or mid-execution interruption
    /// that must close SSE streams without `[DONE]` and surface partial output to Harnesses.
    pub const fn is_interruption(&self) -> bool {
        matches!(
            self,
            Self::NodePreempted | Self::QuietHours | Self::PeerDisconnected
        )
    }
}

impl std::fmt::Display for PopcornErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured wire/HTTP error payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireError {
    pub code: PopcornErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_s: Option<u64>,
}

impl WireError {
    pub fn new(code: PopcornErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after_s: None,
        }
    }

    pub fn with_retry_after(mut self, seconds: u64) -> Self {
        self.retry_after_s = Some(seconds);
        self
    }
}

/// Typed interruption payload returned by MCP/CLI surfaces when a stream is interrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptionPayload {
    pub status: String,
    pub reason: PopcornErrorCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<InterruptionUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptionUsage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
}

impl InterruptionPayload {
    pub fn new(
        reason: PopcornErrorCode,
        partial_text: Option<String>,
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
    ) -> Self {
        Self {
            status: "interrupted".to_string(),
            reason,
            partial_text,
            usage: (input_tokens.is_some() || output_tokens.is_some()).then_some(
                InterruptionUsage {
                    input_tokens,
                    output_tokens,
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruption_nests_only_known_usage() {
        let payload = |input, output| {
            InterruptionPayload::new(
                PopcornErrorCode::QuietHours,
                Some("text".into()),
                input,
                output,
            )
        };
        let full = payload(Some(3), Some(2));
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"status":"interrupted","reason":"quiet_hours","partial_text":"text","usage":{"input_tokens":3,"output_tokens":2}})
        );
        assert_eq!(
            serde_json::from_value::<InterruptionPayload>(json).unwrap(),
            full
        );
        assert_eq!(
            serde_json::to_value(payload(None, Some(0))).unwrap()["usage"],
            serde_json::json!({"output_tokens":0})
        );
        assert!(
            serde_json::to_value(payload(None, None))
                .unwrap()
                .get("usage")
                .is_none()
        );
    }

    #[test]
    fn error_codes_serialize_to_exact_canonical_snake_case() {
        let cases = [
            (PopcornErrorCode::NodePreempted, "node_preempted", 503, true),
            (PopcornErrorCode::QuietHours, "quiet_hours", 503, true),
            (
                PopcornErrorCode::PeerDisconnected,
                "peer_disconnected",
                502,
                true,
            ),
            (
                PopcornErrorCode::BindingSuperseded,
                "binding_superseded",
                410,
                false,
            ),
            (PopcornErrorCode::QueueFull, "queue_full", 429, false),
            (
                PopcornErrorCode::UnsupportedCapability,
                "unsupported_capability",
                400,
                false,
            ),
            (
                PopcornErrorCode::PolicyRejected,
                "policy_rejected",
                403,
                false,
            ),
            (
                PopcornErrorCode::ColdStartTimeout,
                "cold_start_timeout",
                504,
                false,
            ),
            (
                PopcornErrorCode::TargetBusyOtherModel,
                "target_busy_other_model",
                409,
                false,
            ),
        ];

        for (code, expected_str, expected_status, expected_interruption) in cases {
            assert_eq!(code.as_str(), expected_str);
            assert_eq!(code.to_string(), expected_str);
            assert_eq!(code.http_status(), expected_status);
            assert_eq!(code.is_interruption(), expected_interruption);
            let json = serde_json::to_string(&code).expect("serialize");
            assert_eq!(json, format!("\"{expected_str}\""));
            let roundtrip: PopcornErrorCode = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(roundtrip, code);
        }
    }
}
