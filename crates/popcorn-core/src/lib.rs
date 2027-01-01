pub mod catalog;
pub mod cbor;
pub mod domain;
pub mod errors;
pub mod ids;
pub mod policy;
pub mod priority;
pub mod requests;
pub mod schedule;

pub use catalog::{
    DISCRETE_MIN_RESERVE_BYTES, FitAssessment, FitTier, ModelCatalogOrigin, ModelDescriptor,
    UNIFIED_MIN_RESERVE_BYTES, evaluate_fit, kv_bytes_per_token,
};
pub use cbor::{
    from_canonical_cbor_strict, sha256_bytes, sha256_hex, sha384_hex, to_canonical_cbor,
};
pub use domain::{
    AVAILABILITY_OFFER_EXPIRY_SECS, AVAILABILITY_OFFER_RENEWAL_SECS, AvailabilityOffer,
    AvailabilityState, CapabilityCanaryResult, ComputeBackend, ComputeTarget, EndpointBinding,
    ExternalLink, HouseholdTag, MemberProfile, MemoryPoolId, ModelResidency, OfferedModel,
    PhysicalMemoryPool, ReceiptPairStatus, ReceiptRole, SharingProfile, SpeedBasis,
    TokenCountBasis, UsageOutcome, UsageReceipt, WorkloadKind, reconcile_receipt_pair,
};
pub use errors::{CoreError, InterruptionPayload, InterruptionUsage, PopcornErrorCode, WireError};
pub use ids::{
    BindingId, CollectiveId, ComputeTargetId, MemberId, ModelRevisionId, NodeId, RequestId,
};
pub use policy::{
    CollectivePolicyOverride, PolicyDenial, PolicyRequestContext, ResourceCaps, TargetModelPolicy,
};
pub use priority::{
    ActiveSlot, AdmissionDecision, AdmissionRank, PriorityAdmissionGate, PriorityTierConfig,
};
pub use requests::{
    DEFAULT_FULFILLMENT_CLAIM_LEASE_SECS, DEFAULT_MODEL_REQUEST_TTL_SECS, FulfillmentClaim,
    MAX_DESIRED_NODE_COUNT, MAX_FULFILLMENT_CLAIM_LEASE_SECS, MAX_MODEL_REQUEST_CANDIDATES,
    ModelRequest, ModelRequestStatus, is_already_claimed, select_best_candidate,
    select_best_candidate_at,
};
pub use schedule::{ManualPause, QuietHoursSchedule, QuietWindow};
