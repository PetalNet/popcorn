use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::catalog::{FitAssessment, FitTier, ModelDescriptor, evaluate_fit};
use crate::domain::{ComputeTarget, PhysicalMemoryPool};
use crate::errors::CoreError;
use crate::ids::{CollectiveId, MemberId, NodeId, RequestId};
use crate::policy::TargetModelPolicy;

/// Default TTL for a Collective-scoped `ModelRequest` (14 days).
pub const DEFAULT_MODEL_REQUEST_TTL_SECS: u64 = 14 * 24 * 3600;
/// Default soft-lease duration for a `FulfillmentClaim` (30 minutes).
pub const DEFAULT_FULFILLMENT_CLAIM_LEASE_SECS: u64 = MAX_FULFILLMENT_CLAIM_LEASE_SECS;
/// Maximum permitted fulfillment lease, in seconds.
pub const MAX_FULFILLMENT_CLAIM_LEASE_SECS: u64 = 30 * 60;
/// Maximum ranked candidate descriptors per `ModelRequest`.
pub const MAX_MODEL_REQUEST_CANDIDATES: usize = 10;
/// Maximum desired hosting Node count per `ModelRequest`.
pub const MAX_DESIRED_NODE_COUNT: u8 = 5;

/// Lifecycle state of a Collective-scoped `ModelRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRequestStatus {
    Open,
    Fulfilled,
    Cancelled,
    Expired,
}

/// Phase 2 Collective-scoped proposal listing a ranked set of canonical `ModelDescriptors`,
/// a desired hosting Node count (`1..=5`), and an expiration window (default 14 days).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub request_id: RequestId,
    pub collective_id: CollectiveId,
    pub requester_member_id: MemberId,
    /// Ranked candidate list (1..=10 items, index 0 = highest preference).
    pub candidates: Vec<ModelDescriptor>,
    /// Desired hosting Node count (1..=5).
    pub desired_node_count: u8,
    pub ttl_seconds: u64,
    pub created_at_unix: i64,
    pub expires_at_unix: i64,
    pub status: ModelRequestStatus,
    pub note: Option<String>,
}

impl ModelRequest {
    /// Validate canonical Phase 2 `ModelRequest` bounds.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.candidates.is_empty() || self.candidates.len() > MAX_MODEL_REQUEST_CANDIDATES {
            return Err(CoreError::InvalidModelRequest(format!(
                "candidates length {} must be in 1..={}",
                self.candidates.len(),
                MAX_MODEL_REQUEST_CANDIDATES
            )));
        }
        if self.desired_node_count == 0 || self.desired_node_count > MAX_DESIRED_NODE_COUNT {
            return Err(CoreError::InvalidModelRequest(format!(
                "desired_node_count {} must be in 1..={}",
                self.desired_node_count, MAX_DESIRED_NODE_COUNT
            )));
        }
        if self.ttl_seconds == 0 {
            return Err(CoreError::InvalidModelRequest(
                "ttl_seconds must be greater than 0".to_string(),
            ));
        }
        if self.expires_at_unix <= self.created_at_unix {
            return Err(CoreError::InvalidModelRequest(
                "expires_at_unix must be strictly after created_at_unix".to_string(),
            ));
        }
        let ttl = i64::try_from(self.ttl_seconds)
            .map_err(|_| CoreError::InvalidModelRequest("ttl_seconds exceeds i64 range".into()))?;
        if self.created_at_unix.checked_add(ttl) != Some(self.expires_at_unix) {
            return Err(CoreError::InvalidModelRequest(
                "expires_at_unix must match created_at_unix plus ttl_seconds".into(),
            ));
        }
        for candidate in &self.candidates {
            candidate.validate()?;
        }
        Ok(())
    }

    pub fn is_open_at(&self, now_unix: i64) -> bool {
        self.status == ModelRequestStatus::Open
            && now_unix >= self.created_at_unix
            && now_unix < self.expires_at_unix
    }
}

/// Short-lived signed soft lease broadcast by a Node upon accepting a `ModelRequest`
/// (30m default lease), preventing redundant downloads across the Collective.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FulfillmentClaim {
    pub request_id: RequestId,
    pub collective_id: CollectiveId,
    pub claimed_sha256: String,
    pub node_id: NodeId,
    pub issued_at_unix: i64,
    pub expires_at_unix: i64,
}

impl FulfillmentClaim {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.expires_at_unix <= self.issued_at_unix
            || self.expires_at_unix.abs_diff(self.issued_at_unix) > MAX_FULFILLMENT_CLAIM_LEASE_SECS
        {
            return Err(CoreError::InvalidModelRequest(
                "claim lease must be positive and at most 30 minutes".into(),
            ));
        }
        if self.claimed_sha256.len() != 64
            || !self.claimed_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(CoreError::InvalidModelRequest(
                "invalid claim SHA-256".into(),
            ));
        }
        Ok(())
    }

    pub fn matches_request(&self, request: &ModelRequest, now_unix: i64) -> bool {
        self.collective_id == request.collective_id
            && self.request_id == request.request_id
            && self.is_active_at(now_unix)
            && request
                .candidates
                .iter()
                .any(|candidate| candidate.sha256.eq_ignore_ascii_case(&self.claimed_sha256))
    }

    pub fn is_active_at(&self, now_unix: i64) -> bool {
        self.issued_at_unix <= now_unix
            && now_unix < self.expires_at_unix
            && self.validate().is_ok()
    }
}

/// Evaluate at creation time. Use `select_best_candidate_at` for live requests.
pub fn select_best_candidate<'a>(
    request: &'a ModelRequest,
    target: &ComputeTarget,
    pool: &PhysicalMemoryPool,
    remaining_quota_bytes: u64,
    installed_hashes: &HashSet<String>,
    policy: &TargetModelPolicy,
) -> Option<(&'a ModelDescriptor, FitAssessment)> {
    select_best_candidate_at(
        request,
        target,
        pool,
        remaining_quota_bytes,
        installed_hashes,
        policy,
        request.created_at_unix,
    )
}

/// Select the highest-ranked `GreatFit` candidate from `request` that:
/// 1. Is not already installed on this Node (`installed_hashes`),
/// 2. Fits within `remaining_quota_bytes`,
/// 3. Is not blocked by `policy` (target-level or Collective-level),
/// 4. Scores `FitTier::GreatFit` on `(target, pool)`.
pub fn select_best_candidate_at<'a>(
    request: &'a ModelRequest,
    target: &ComputeTarget,
    pool: &PhysicalMemoryPool,
    remaining_quota_bytes: u64,
    installed_hashes: &HashSet<String>,
    policy: &TargetModelPolicy,
    now_unix: i64,
) -> Option<(&'a ModelDescriptor, FitAssessment)> {
    if !target.enabled || !request.is_open_at(now_unix) || request.validate().is_err() {
        return None;
    }
    for candidate in &request.candidates {
        if installed_hashes
            .iter()
            .any(|hash| hash.eq_ignore_ascii_case(&candidate.sha256))
        {
            continue;
        }
        if candidate.size_bytes > remaining_quota_bytes {
            continue;
        }
        if policy.is_model_blocked(
            Some(&request.collective_id),
            &candidate.id,
            &candidate.sha256,
            candidate.workload_kind,
            &candidate.tags,
        ) {
            continue;
        }
        let fit = evaluate_fit(candidate, pool, target, 1);
        if matches!(fit.tier, FitTier::GreatFit) {
            return Some((candidate, fit));
        }
    }
    None
}

/// Anti-thundering-herd check: returns `true` when existing hosts plus active `FulfillmentClaims`
/// already satisfy `desired_node_count`.
pub fn is_already_claimed(
    hosting_count: usize,
    active_claims_count: usize,
    desired_node_count: u8,
) -> bool {
    hosting_count.saturating_add(active_claims_count) >= desired_node_count as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ModelCatalogOrigin;
    use crate::domain::{ComputeBackend, MemoryPoolId, SharingProfile, WorkloadKind};
    use crate::ids::{ComputeTargetId, ModelRevisionId};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn descriptor(id: &str, sha: &str, size_gib: u64) -> ModelDescriptor {
        ModelDescriptor {
            id: id.to_string(),
            name: id.to_string(),
            family: "qwen".to_string(),
            quantization: "Q4_K_M".to_string(),
            revision: ModelRevisionId::new("rev-1"),
            sha256: sha.to_string(),
            size_bytes: size_gib * GIB,
            workload_kind: WorkloadKind::ChatCompletions,
            recommended_context: 8_192,
            min_context: 4_096,
            n_layers: 32,
            n_kv_heads: 8,
            head_dim: 128,
            supports_vision: false,
            supports_tools: true,
            tags: vec!["coding".to_string()],
            source_urls: vec!["https://example.invalid/model.gguf".to_string()],
            catalog_origin: ModelCatalogOrigin::HuggingFace,
        }
    }

    fn selection_fixture() -> (ModelRequest, ComputeTarget, PhysicalMemoryPool) {
        let pool = PhysicalMemoryPool {
            pool_id: MemoryPoolId::new("apple-unified-0"),
            total_bytes: 24 * GIB,
            available_bytes: 24 * GIB,
            is_unified: true,
            recommended_max_working_set_bytes: Some(18 * GIB),
        };
        let target = ComputeTarget {
            id: ComputeTargetId::new("metal-0"),
            label: "Apple M4".to_string(),
            backend: ComputeBackend::Metal,
            memory_pool_id: MemoryPoolId::new("apple-unified-0"),
            vram_bytes: 24 * GIB,
            sharing_profile: SharingProfile::Auto,
            enabled: true,
            reserve_bytes: 0,
        };

        // Rank 0: 32B (19 GiB) -> WontFit on 24 GiB unified
        // Rank 1: 14B (9 GiB) -> already installed
        // Rank 2: 10B (7 GiB) -> blocked by policy
        // Rank 3: 8B  (5 GiB) -> GreatFit, fits quota -> SELECTED!
        // Rank 4: 3B  (2 GiB) -> lower rank
        let req = ModelRequest {
            request_id: RequestId::new("mreq-1"),
            collective_id: CollectiveId([1u8; 32]),
            requester_member_id: MemberId([2u8; 48]),
            candidates: vec![
                descriptor("qwen-32b", &"0".repeat(64), 19),
                descriptor("qwen-14b", &"1".repeat(64), 9),
                descriptor("qwen-10b", &"2".repeat(64), 7),
                descriptor("qwen-8b", &"3".repeat(64), 5),
                descriptor("qwen-3b", &"4".repeat(64), 2),
            ],
            desired_node_count: 2,
            ttl_seconds: DEFAULT_MODEL_REQUEST_TTL_SECS,
            created_at_unix: 1_700_000_000,
            expires_at_unix: 1_700_000_000 + DEFAULT_MODEL_REQUEST_TTL_SECS as i64,
            status: ModelRequestStatus::Open,
            note: Some("Need a coding model".to_string()),
        };
        (req, target, pool)
    }

    #[test]
    fn claim_is_active_only_during_lease() {
        let claim = FulfillmentClaim {
            request_id: RequestId::new("r"),
            collective_id: CollectiveId([1; 32]),
            claimed_sha256: "a".repeat(64),
            node_id: NodeId([2; 48]),
            issued_at_unix: 10,
            expires_at_unix: 20,
        };
        assert!(!claim.is_active_at(9));
        assert!(claim.is_active_at(10));
        assert!(claim.is_active_at(19));
        assert!(!claim.is_active_at(20));
    }

    #[test]
    fn claim_requires_bounded_lease_and_matching_scope_and_hash() {
        let (mut request, _, _) = selection_fixture();
        request.candidates[1].sha256 = "ab".repeat(32);
        let now = request.created_at_unix;
        let mut claim = FulfillmentClaim {
            request_id: request.request_id.clone(),
            collective_id: request.collective_id,
            claimed_sha256: "AB".repeat(32),
            node_id: NodeId([2; 48]),
            issued_at_unix: now,
            expires_at_unix: now + 1800,
        };
        assert!(claim.validate().is_ok());
        assert!(claim.matches_request(&request, now));
        assert!(!claim.matches_request(&request, now + 1800));
        for end in [now - 1, now, now + 1801, i64::MAX] {
            let invalid = FulfillmentClaim {
                expires_at_unix: end,
                ..claim.clone()
            };
            assert!(invalid.validate().is_err());
            assert!(!invalid.is_active_at(now));
        }
        claim.collective_id = CollectiveId([9; 32]);
        assert!(!claim.matches_request(&request, now));
        claim.collective_id = request.collective_id;
        claim.request_id = RequestId::new("other");
        assert!(!claim.matches_request(&request, now));
        claim.request_id = request.request_id.clone();
        claim.claimed_sha256 = "f".repeat(64);
        assert!(!claim.matches_request(&request, now));
        claim.claimed_sha256.clear();
        assert!(claim.validate().is_err());
    }

    #[test]
    fn installed_hash_case_and_overflowing_request_ttl() {
        let (mut req, target, pool) = selection_fixture();
        req.candidates = vec![descriptor("m", &"a".repeat(64), 2)];
        let select = |installed| {
            select_best_candidate(
                &req,
                &target,
                &pool,
                10 * GIB,
                &installed,
                &TargetModelPolicy::default(),
            )
            .is_some()
        };
        assert!(select(HashSet::new()));
        assert!(!select(HashSet::from(["A".repeat(64)])));
        req.created_at_unix = i64::MAX - 1;
        req.expires_at_unix = i64::MAX;
        assert!(req.validate().is_err());
    }

    #[test]
    fn selection_requires_valid_open_request_and_enabled_target() {
        let (mut req, mut target, pool) = selection_fixture();
        let eligible = |r: &ModelRequest, t: &ComputeTarget, now| {
            select_best_candidate_at(
                r,
                t,
                &pool,
                10 * GIB,
                &HashSet::new(),
                &TargetModelPolicy::default(),
                now,
            )
            .is_some()
        };
        let now = req.created_at_unix;
        assert!(eligible(&req, &target, now));
        assert!(!eligible(&req, &target, now - 1));
        assert!(!eligible(&req, &target, req.expires_at_unix));
        target.enabled = false;
        assert!(!eligible(&req, &target, now));
        target.enabled = true;
        for status in [
            ModelRequestStatus::Cancelled,
            ModelRequestStatus::Fulfilled,
            ModelRequestStatus::Expired,
        ] {
            req.status = status;
            assert!(!eligible(&req, &target, now));
        }
        req.status = ModelRequestStatus::Open;
        req.expires_at_unix += 1;
        assert!(req.validate().is_err());
        assert!(!eligible(&req, &target, now));
        req.expires_at_unix -= 1;
        req.candidates.last_mut().unwrap().sha256.clear();
        assert!(req.validate().is_err());
        assert!(!eligible(&req, &target, now));
    }

    #[test]
    fn select_best_candidate_respects_ranking_fit_quota_installed_and_policy() {
        let (req, target, pool) = selection_fixture();
        assert!(req.validate().is_ok());

        let mut installed = HashSet::new();
        installed.insert(req.candidates[1].sha256.clone());

        let mut policy = TargetModelPolicy::default();
        policy.blocked.push("qwen-10b".to_string());

        let (best, fit) =
            select_best_candidate(&req, &target, &pool, 10 * GIB, &installed, &policy)
                .expect("should select qwen-8b");
        assert_eq!(best.id, "qwen-8b");
        assert_eq!(fit.tier, FitTier::GreatFit);

        // If quota is only 3 GiB, skips 8B (5 GiB) and selects 3B (2 GiB)
        let (smaller, _) =
            select_best_candidate(&req, &target, &pool, 3 * GIB, &installed, &policy)
                .expect("should select qwen-3b");
        assert_eq!(smaller.id, "qwen-3b");
    }

    #[test]
    fn anti_thundering_herd_claim_check() {
        assert!(!is_already_claimed(0, 0, 2));
        assert!(!is_already_claimed(1, 0, 2));
        assert!(is_already_claimed(1, 1, 2));
        assert!(is_already_claimed(2, 0, 2));
        assert!(is_already_claimed(0, 3, 2));
    }

    #[test]
    fn model_request_validation_rejects_out_of_range_values() {
        let mut req = ModelRequest {
            request_id: RequestId::new("mreq-bad"),
            collective_id: CollectiveId([1u8; 32]),
            requester_member_id: MemberId([2u8; 48]),
            candidates: vec![],
            desired_node_count: 1,
            ttl_seconds: DEFAULT_MODEL_REQUEST_TTL_SECS,
            created_at_unix: 100,
            expires_at_unix: 100 + DEFAULT_MODEL_REQUEST_TTL_SECS as i64,
            status: ModelRequestStatus::Open,
            note: None,
        };
        assert!(req.validate().is_err());

        req.candidates.push(descriptor("m", &"a".repeat(64), 2));
        req.desired_node_count = 6;
        assert!(req.validate().is_err());
    }
}
