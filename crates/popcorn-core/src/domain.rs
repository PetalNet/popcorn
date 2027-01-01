use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{
    BindingId, CollectiveId, ComputeTargetId, MemberId, ModelRevisionId, NodeId, RequestId,
};

/// Ephemeral `AvailabilityOffer` renewal interval (30 seconds).
pub const AVAILABILITY_OFFER_RENEWAL_SECS: i64 = 30;
/// Ephemeral `AvailabilityOffer` expiry horizon (90 seconds).
pub const AVAILABILITY_OFFER_EXPIRY_SECS: i64 = 90;

/// Supported inference workload categories (Phase 1 LLM + Phase 3 non-LLM seams).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadKind {
    ChatCompletions,
    Embeddings,
    ImageGeneration,
    AudioTranscription,
}

impl WorkloadKind {
    /// OpenAI-compatible HTTP sub-path served under `/e/<binding_id>`.
    pub const fn openai_subpath(&self) -> &'static str {
        match self {
            Self::ChatCompletions => "/v1/chat/completions",
            Self::Embeddings => "/v1/embeddings",
            Self::ImageGeneration => "/v1/images/generations",
            Self::AudioTranscription => "/v1/audio/transcriptions",
        }
    }

    /// Default gentle OS wake drain grace period in seconds.
    /// Streaming LLMs, embeddings, and audio drain for 15s; atomic image generation drains for 45s.
    /// Fullscreen game detection and Manual `Stop Now` always hard-reap in 0s regardless of workload.
    pub const fn default_gentle_wake_grace_seconds(&self) -> u64 {
        match self {
            Self::ImageGeneration => 45,
            Self::ChatCompletions | Self::Embeddings | Self::AudioTranscription => 15,
        }
    }
}

/// Per-Compute-Target operating mode governing OS idle, gaming, and power gating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharingProfile {
    Auto,
    Dedicated,
    Manual,
}

/// 5-state privacy-preserving availability model for live `AvailabilityOffers` and durable history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilityState {
    Offered,
    Busy,
    Quiet,
    Paused,
    Unknown,
}

impl AvailabilityState {
    /// Cross-Collective privacy masking: when serving Collective A, Collective B MUST see
    /// `Paused` rather than `Busy` in both live `AvailabilityOffers` and durable history.
    pub const fn mask_for_other_collective(&self) -> Self {
        match self {
            Self::Busy => Self::Paused,
            other => *other,
        }
    }
}

/// Hardware execution backend for a `ComputeTarget`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputeBackend {
    Metal,
    Cuda,
    Vulkan,
    Rocm,
    Cpu,
}

/// Identifier for a physical memory pool (tracked once to prevent double-counting
/// across CUDA+Vulkan or CPU+Metal).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MemoryPoolId(pub String);

impl MemoryPoolId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MemoryPoolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for MemoryPoolId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for MemoryPoolId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

/// Physical memory pool backing one or more Compute Targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalMemoryPool {
    pub pool_id: MemoryPoolId,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub is_unified: bool,
    pub recommended_max_working_set_bytes: Option<u64>,
}

/// Individual execution path on a Node capable of running inference workloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeTarget {
    pub id: ComputeTargetId,
    pub label: String,
    pub backend: ComputeBackend,
    pub memory_pool_id: MemoryPoolId,
    pub vram_bytes: u64,
    pub sharing_profile: SharingProfile,
    pub enabled: bool,
    pub reserve_bytes: u64,
}

/// Startup runtime verification probe results for a model revision and backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityCanaryResult {
    pub chat: bool,
    pub stream: bool,
    pub tools: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub embeddings: bool,
    pub image_generation: bool,
    pub audio_transcription: bool,
    pub max_context_tokens: u32,
    pub verified_at_unix: i64,
}

/// Provenance of reported `start_s` / `tok_s` speed telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedBasis {
    Recent,
    Bench,
    Unknown,
}

/// Whether a model is currently resident in VRAM/unified memory or cold on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelResidency {
    Loaded,
    Cold,
}

/// Model advertised inside an `AvailabilityOffer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedModel {
    pub binding_id: BindingId,
    pub model_id: String,
    pub revision: ModelRevisionId,
    pub sha256: String,
    pub residency: ModelResidency,
    pub workload_kind: WorkloadKind,
    pub canaries: CapabilityCanaryResult,
}

/// Short-lived ephemeral readiness advertisement (30s renewal / 90s expiry; never persisted to SQLite).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AvailabilityOffer {
    pub collective_id: CollectiveId,
    pub node_alias: String,
    pub node_id: NodeId,
    pub target_id: ComputeTargetId,
    pub target_label: String,
    #[serde(default)]
    pub available_vram_bytes: u64,
    pub workload_kind: WorkloadKind,
    pub state: AvailabilityState,
    pub models: Vec<OfferedModel>,
    pub queue_depth: u8,
    pub max_queue: u8,
    pub start_s: Option<f32>,
    pub tok_s: Option<f32>,
    pub basis: SpeedBasis,
    pub quiet_in_s: Option<u64>,
    pub next_open_s: Option<u64>,
    pub policy_filtered: bool,
    pub issued_at_unix: i64,
    pub expires_at_unix: i64,
    pub seq: u64,
}

impl AvailabilityOffer {
    /// Hide activity from other Collectives without changing the source offer.
    pub fn projected_for_collective(&self, target_collective: &CollectiveId) -> AvailabilityOffer {
        self.projected_for_collective_with_identity(
            *target_collective,
            NodeId([0; 48]),
            String::new(),
            Vec::new(),
        )
    }

    /// Use only identity and bindings scoped to the destination for foreign offers.
    pub fn projected_for_collective_with_identity(
        &self,
        target_collective: CollectiveId,
        target_node_id: NodeId,
        target_node_alias: String,
        target_models: Vec<OfferedModel>,
    ) -> Self {
        if self.collective_id == target_collective {
            return self.clone();
        }
        Self {
            collective_id: target_collective,
            node_id: target_node_id,
            node_alias: target_node_alias,
            models: target_models,
            state: self.state.mask_for_other_collective(),
            queue_depth: 0,
            start_s: None,
            tok_s: None,
            basis: SpeedBasis::Unknown,
            ..self.clone()
        }
    }

    pub fn is_expired_at(&self, now_unix: i64) -> bool {
        now_unix < self.issued_at_unix
            || now_unix
                >= self.expires_at_unix.min(
                    self.issued_at_unix
                        .saturating_add(AVAILABILITY_OFFER_EXPIRY_SECS),
                )
    }
}

/// Measurement basis for token counts on a `UsageReceipt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenCountBasis {
    Measured,
    Estimated,
    Missing,
}

/// Terminal outcome recorded in a `UsageReceipt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageOutcome {
    Completed,
    Preempted,
    Failed,
    PolicyRejected,
}

/// Role of the Node sealing a `UsageReceipt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptRole {
    Provider,
    Consumer,
}

/// Signed Collective-scoped accounting record sealed independently by provider and consumer.
/// Explicitly contains ZERO prompt, completion, or generated media fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageReceipt {
    pub request_id: RequestId,
    pub collective_id: CollectiveId,
    pub role: ReceiptRole,
    pub provider_alias: String,
    pub consumer_alias: String,
    pub target_id: ComputeTargetId,
    pub model_id: String,
    pub model_revision: ModelRevisionId,
    pub workload_kind: WorkloadKind,
    pub started_at_unix: i64,
    pub ended_at_unix: i64,
    pub compute_seconds: f64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub token_basis: TokenCountBasis,
    pub request_count: u32,
    pub outcome: UsageOutcome,
}

/// Pairing reconciliation result for provider and consumer `UsageReceipts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReceiptPairStatus {
    Confirmed,
    Pending,
    Disputed { reason: String },
}

const RECEIPT_TOLERANCE: f64 = 0.05;
const FLOAT_EPSILON: f64 = 1e-12;

fn within_tolerance_f64(a: f64, b: f64) -> bool {
    if !a.is_finite() || !b.is_finite() || a < 0.0 || b < 0.0 {
        return false;
    }
    let max_v = a.max(b);
    if max_v == 0.0 {
        return true;
    }
    ((a - b).abs() / max_v) <= RECEIPT_TOLERANCE + FLOAT_EPSILON
}

fn within_tolerance_u64(a: u64, b: u64) -> bool {
    u128::from(a.abs_diff(b)) * 100 <= u128::from(a.max(b)) * 5
}

/// Reconcile a provider and consumer `UsageReceipt` pair sharing a `request_id`.
/// - Missing either side with valid token metadata -> `Pending`
/// - Matching roles/IDs/outcome and ±5% tolerance on `compute_seconds` and token counts -> `Confirmed`
/// - Any mismatch beyond ±5% or outcome/identity conflict -> `Disputed { reason }`
pub fn reconcile_receipt_pair(
    provider: Option<&UsageReceipt>,
    consumer: Option<&UsageReceipt>,
) -> ReceiptPairStatus {
    for receipt in provider.into_iter().chain(consumer) {
        let missing = receipt.input_tokens.is_none() && receipt.output_tokens.is_none();
        if missing != (receipt.token_basis == TokenCountBasis::Missing) {
            return ReceiptPairStatus::Disputed {
                reason: "token_basis contradicts token counts".into(),
            };
        }
    }
    let (Some(p), Some(c)) = (provider, consumer) else {
        return ReceiptPairStatus::Pending;
    };

    if p.role != ReceiptRole::Provider || c.role != ReceiptRole::Consumer {
        return ReceiptPairStatus::Disputed {
            reason: "receipt roles must be provider and consumer".to_string(),
        };
    }

    for (field, matches) in [
        ("request_id", p.request_id == c.request_id),
        ("collective_id", p.collective_id == c.collective_id),
        ("provider_alias", p.provider_alias == c.provider_alias),
        ("consumer_alias", p.consumer_alias == c.consumer_alias),
        ("target_id", p.target_id == c.target_id),
        ("model_id", p.model_id == c.model_id),
        ("model_revision", p.model_revision == c.model_revision),
        ("workload_kind", p.workload_kind == c.workload_kind),
        ("request_count", p.request_count == c.request_count),
    ] {
        if !matches {
            return ReceiptPairStatus::Disputed {
                reason: format!("{field} mismatch"),
            };
        }
    }

    if p.outcome != c.outcome {
        return ReceiptPairStatus::Disputed {
            reason: format!(
                "outcome mismatch: provider={:?}, consumer={:?}",
                p.outcome, c.outcome
            ),
        };
    }

    if !within_tolerance_f64(p.compute_seconds, c.compute_seconds) {
        return ReceiptPairStatus::Disputed {
            reason: format!(
                "compute_seconds outside 5% tolerance: provider={:.3}, consumer={:.3}",
                p.compute_seconds, c.compute_seconds
            ),
        };
    }

    if let (Some(pt), Some(ct)) = (p.input_tokens, c.input_tokens) {
        if !within_tolerance_u64(pt, ct) {
            return ReceiptPairStatus::Disputed {
                reason: format!("input_tokens outside 5% tolerance: provider={pt}, consumer={ct}"),
            };
        }
    } else if p.input_tokens.is_some() != c.input_tokens.is_some() {
        let missing_side_marked_missing = (p.input_tokens.is_none()
            && p.token_basis == TokenCountBasis::Missing)
            || (c.input_tokens.is_none() && c.token_basis == TokenCountBasis::Missing);
        if !missing_side_marked_missing {
            return ReceiptPairStatus::Disputed {
                reason: "input_tokens present on only one receipt".to_string(),
            };
        }
    }

    if let (Some(pt), Some(ct)) = (p.output_tokens, c.output_tokens) {
        if !within_tolerance_u64(pt, ct) {
            return ReceiptPairStatus::Disputed {
                reason: format!("output_tokens outside 5% tolerance: provider={pt}, consumer={ct}"),
            };
        }
    } else if p.output_tokens.is_some() != c.output_tokens.is_some() {
        let missing_side_marked_missing = (p.output_tokens.is_none()
            && p.token_basis == TokenCountBasis::Missing)
            || (c.output_tokens.is_none() && c.token_basis == TokenCountBasis::Missing);
        if !missing_side_marked_missing {
            return ReceiptPairStatus::Disputed {
                reason: "output_tokens present on only one receipt".to_string(),
            };
        }
    }

    ReceiptPairStatus::Confirmed
}

/// Extensible external identity link (ATProto / Bluesky DID seam) on a `MemberProfile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalLink {
    pub kind: String,
    pub handle: String,
    pub uri: String,
    pub proof: Option<String>,
}

/// Optional descriptive grouping tag for Members and Nodes sharing a physical location or LAN.
/// Confers no implicit cross-Collective authorization.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HouseholdTag(pub String);

impl HouseholdTag {
    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HouseholdTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for HouseholdTag {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for HouseholdTag {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

/// Signed, Collective-scoped display metadata record for a Member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberProfile {
    pub collective_id: CollectiveId,
    pub member_id: MemberId,
    pub display_name: String,
    pub avatar_hash: Option<String>,
    pub node_labels: BTreeMap<String, String>,
    pub household_tag: Option<String>,
    pub external_links: Vec<ExternalLink>,
    pub revision: u64,
    pub updated_at_unix: i64,
}

/// Immutable local 1:1 loopback mapping to exactly one `(Collective, Node, Compute Target, model revision)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointBinding {
    pub binding_id: BindingId,
    pub collective_id: CollectiveId,
    pub node_id: NodeId,
    pub node_alias: String,
    pub target_id: ComputeTargetId,
    pub model_id: String,
    pub model_revision: ModelRevisionId,
    pub model_sha256: String,
    pub workload_kind: WorkloadKind,
    pub canaries: CapabilityCanaryResult,
    pub created_at_unix: i64,
    pub superseded_at_unix: Option<i64>,
}

impl EndpointBinding {
    /// Returns the local 1:1 loopback base URL `http://127.0.0.1:{port}/e/{binding_id}/v1`.
    pub fn loopback_url(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}/e/{}/v1", self.binding_id.as_str())
    }

    pub fn is_superseded(&self) -> bool {
        self.superseded_at_unix.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_receipt(
        role: ReceiptRole,
        compute_seconds: f64,
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        outcome: UsageOutcome,
    ) -> UsageReceipt {
        UsageReceipt {
            request_id: RequestId::new("req-123"),
            collective_id: CollectiveId([1u8; 32]),
            role,
            provider_alias: "billy-4090".to_string(),
            consumer_alias: "parker-mac".to_string(),
            target_id: ComputeTargetId::new("cuda-0"),
            model_id: "qwen2.5-coder-32b".to_string(),
            model_revision: ModelRevisionId::new("rev-1"),
            workload_kind: WorkloadKind::ChatCompletions,
            started_at_unix: 1_700_000_000,
            ended_at_unix: 1_700_000_010,
            compute_seconds,
            input_tokens,
            output_tokens,
            token_basis: TokenCountBasis::Measured,
            request_count: 1,
            outcome,
        }
    }

    #[test]
    fn cross_collective_busy_masking() {
        assert_eq!(
            AvailabilityState::Busy.mask_for_other_collective(),
            AvailabilityState::Paused
        );
        assert_eq!(
            AvailabilityState::Offered.mask_for_other_collective(),
            AvailabilityState::Offered
        );
        assert_eq!(
            AvailabilityState::Quiet.mask_for_other_collective(),
            AvailabilityState::Quiet
        );
        assert_eq!(
            AvailabilityState::Paused.mask_for_other_collective(),
            AvailabilityState::Paused
        );
        assert_eq!(
            AvailabilityState::Unknown.mask_for_other_collective(),
            AvailabilityState::Unknown
        );
    }

    #[test]
    fn workload_kind_subpaths_and_grace_periods() {
        assert_eq!(
            WorkloadKind::ChatCompletions.openai_subpath(),
            "/v1/chat/completions"
        );
        assert_eq!(WorkloadKind::Embeddings.openai_subpath(), "/v1/embeddings");
        assert_eq!(
            WorkloadKind::ImageGeneration.openai_subpath(),
            "/v1/images/generations"
        );
        assert_eq!(
            WorkloadKind::AudioTranscription.openai_subpath(),
            "/v1/audio/transcriptions"
        );

        assert_eq!(
            WorkloadKind::ChatCompletions.default_gentle_wake_grace_seconds(),
            15
        );
        assert_eq!(
            WorkloadKind::Embeddings.default_gentle_wake_grace_seconds(),
            15
        );
        assert_eq!(
            WorkloadKind::AudioTranscription.default_gentle_wake_grace_seconds(),
            15
        );
        assert_eq!(
            WorkloadKind::ImageGeneration.default_gentle_wake_grace_seconds(),
            45
        );
    }

    fn sample_canaries() -> CapabilityCanaryResult {
        CapabilityCanaryResult {
            chat: true,
            stream: true,
            tools: true,
            json_schema: true,
            vision: false,
            embeddings: false,
            image_generation: false,
            audio_transcription: false,
            max_context_tokens: 32768,
            verified_at_unix: 1_700_000_000,
        }
    }

    fn sample_offer() -> AvailabilityOffer {
        AvailabilityOffer {
            collective_id: CollectiveId([1; 32]),
            node_alias: "node".into(),
            node_id: NodeId([2; 48]),
            target_id: ComputeTargetId::new("gpu"),
            target_label: "GPU".into(),
            available_vram_bytes: 0,
            workload_kind: WorkloadKind::ChatCompletions,
            state: AvailabilityState::Busy,
            models: vec![OfferedModel {
                binding_id: BindingId::new("foreign"),
                model_id: "private".into(),
                revision: ModelRevisionId::new("rev"),
                sha256: "a".repeat(64),
                residency: ModelResidency::Loaded,
                workload_kind: WorkloadKind::ChatCompletions,
                canaries: sample_canaries(),
            }],
            queue_depth: 1,
            max_queue: 1,
            start_s: Some(1.0),
            tok_s: Some(2.0),
            basis: SpeedBasis::Recent,
            quiet_in_s: None,
            next_open_s: None,
            policy_filtered: false,
            issued_at_unix: 0,
            expires_at_unix: 90,
            seq: 1,
        }
    }

    #[test]
    fn offer_lifetime_is_bounded() {
        let mut offer = sample_offer();
        offer.expires_at_unix = i64::MAX;
        assert!(offer.is_expired_at(-1));
        assert!(!offer.is_expired_at(0));
        assert!(!offer.is_expired_at(89));
        assert!(offer.is_expired_at(90));
        offer.expires_at_unix = 5;
        assert!(offer.is_expired_at(5));
    }

    #[test]
    fn foreign_offer_masks_busy_and_all_queue_depths() {
        let mut offer = sample_offer();
        assert_eq!(offer.projected_for_collective(&offer.collective_id), offer);
        let other = CollectiveId([3; 32]);
        let projected = offer.projected_for_collective(&other);
        assert_eq!(projected.collective_id, other);
        assert_eq!(projected.state, AvailabilityState::Paused);
        assert_eq!(projected.queue_depth, 0);
        assert_eq!(projected.node_id, NodeId([0; 48]));
        assert!(projected.node_alias.is_empty() && projected.models.is_empty());
        assert_eq!(
            (projected.start_s, projected.tok_s, projected.basis),
            (None, None, SpeedBasis::Unknown)
        );
        let models = vec![OfferedModel {
            binding_id: BindingId::new("local"),
            model_id: "public".into(),
            ..offer.models[0].clone()
        }];
        let scoped = offer.projected_for_collective_with_identity(
            other,
            NodeId([4; 48]),
            "local".into(),
            models.clone(),
        );
        assert_eq!(
            scoped,
            AvailabilityOffer {
                node_id: NodeId([4; 48]),
                node_alias: "local".into(),
                models,
                ..projected.clone()
            }
        );
        offer.state = AvailabilityState::Offered;
        let projected = offer.projected_for_collective(&other);
        assert_eq!(
            projected,
            AvailabilityOffer {
                state: AvailabilityState::Offered,
                ..sample_offer().projected_for_collective(&other)
            }
        );
        assert_eq!(projected.queue_depth, 0);
    }

    #[test]
    fn contradictory_token_basis_is_disputed() {
        for (basis, input, output) in [
            (TokenCountBasis::Measured, None, None),
            (TokenCountBasis::Estimated, None, None),
            (TokenCountBasis::Missing, Some(0), None),
            (TokenCountBasis::Missing, None, Some(1)),
        ] {
            let mut p = sample_receipt(
                ReceiptRole::Provider,
                1.0,
                input,
                output,
                UsageOutcome::Completed,
            );
            p.token_basis = basis;
            let c = UsageReceipt {
                role: ReceiptRole::Consumer,
                ..p.clone()
            };
            assert!(matches!(
                reconcile_receipt_pair(Some(&p), Some(&c)),
                ReceiptPairStatus::Disputed { .. }
            ));
        }
    }

    #[test]
    fn receipt_identity_and_request_count_must_match() {
        let p = sample_receipt(
            ReceiptRole::Provider,
            1.0,
            Some(1),
            Some(1),
            UsageOutcome::Completed,
        );
        let c = UsageReceipt {
            role: ReceiptRole::Consumer,
            ..p.clone()
        };
        for changed in [
            UsageReceipt {
                provider_alias: "other".into(),
                ..c.clone()
            },
            UsageReceipt {
                consumer_alias: "other".into(),
                ..c.clone()
            },
            UsageReceipt {
                target_id: ComputeTargetId::new("other"),
                ..c.clone()
            },
            UsageReceipt {
                model_id: "other".into(),
                ..c.clone()
            },
            UsageReceipt {
                model_revision: ModelRevisionId::new("other"),
                ..c.clone()
            },
            UsageReceipt {
                workload_kind: WorkloadKind::Embeddings,
                ..c.clone()
            },
            UsageReceipt {
                request_count: 2,
                ..c.clone()
            },
        ] {
            assert!(matches!(
                reconcile_receipt_pair(Some(&p), Some(&changed)),
                ReceiptPairStatus::Disputed { .. }
            ));
        }
    }

    #[test]
    fn token_tolerance_is_exact_near_u64_max() {
        let max = u64::MAX - u64::MAX % 20;
        let boundary = max - max / 20;
        assert!(within_tolerance_u64(max, boundary));
        assert!(!within_tolerance_u64(boundary - 1, max));
        assert!(within_tolerance_u64(0, 0));
    }

    #[test]
    fn receipt_reconciliation_confirmed_pending_and_disputed() {
        let p = sample_receipt(
            ReceiptRole::Provider,
            100.0,
            Some(1000),
            Some(500),
            UsageOutcome::Completed,
        );
        let c_within_5pct = sample_receipt(
            ReceiptRole::Consumer,
            95.0,
            Some(950),
            Some(475),
            UsageOutcome::Completed,
        );
        assert_eq!(
            reconcile_receipt_pair(Some(&p), Some(&c_within_5pct)),
            ReceiptPairStatus::Confirmed
        );

        // Unilateral -> Pending
        assert_eq!(
            reconcile_receipt_pair(Some(&p), None),
            ReceiptPairStatus::Pending
        );
        assert_eq!(
            reconcile_receipt_pair(None, Some(&c_within_5pct)),
            ReceiptPairStatus::Pending
        );

        // Beyond 5% on compute_seconds -> Disputed
        let c_too_far = sample_receipt(
            ReceiptRole::Consumer,
            94.0,
            Some(1000),
            Some(500),
            UsageOutcome::Completed,
        );
        assert!(matches!(
            reconcile_receipt_pair(Some(&p), Some(&c_too_far)),
            ReceiptPairStatus::Disputed { .. }
        ));

        // Beyond 5% on tokens -> Disputed
        let c_tok_far = sample_receipt(
            ReceiptRole::Consumer,
            100.0,
            Some(900),
            Some(500),
            UsageOutcome::Completed,
        );
        assert!(matches!(
            reconcile_receipt_pair(Some(&p), Some(&c_tok_far)),
            ReceiptPairStatus::Disputed { .. }
        ));

        // Outcome mismatch -> Disputed
        let c_preempted = sample_receipt(
            ReceiptRole::Consumer,
            100.0,
            Some(1000),
            Some(500),
            UsageOutcome::Preempted,
        );
        assert!(matches!(
            reconcile_receipt_pair(Some(&p), Some(&c_preempted)),
            ReceiptPairStatus::Disputed { .. }
        ));
    }

    #[test]
    fn endpoint_binding_loopback_url_format() {
        let binding = EndpointBinding {
            binding_id: BindingId::new("b_abc123"),
            collective_id: CollectiveId([2u8; 32]),
            node_id: NodeId([3u8; 48]),
            node_alias: "billy-4090".into(),
            target_id: ComputeTargetId::new("cuda-0"),
            model_id: "qwen2.5-coder-32b".into(),
            model_revision: ModelRevisionId::new("q4_k_m"),
            model_sha256: "deadbeef".into(),
            workload_kind: WorkloadKind::ChatCompletions,
            canaries: sample_canaries(),
            created_at_unix: 1_700_000_000,
            superseded_at_unix: None,
        };
        assert_eq!(
            binding.loopback_url(7410),
            "http://127.0.0.1:7410/e/b_abc123/v1"
        );
        assert!(!binding.is_superseded());
    }
}
