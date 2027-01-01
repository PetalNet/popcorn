use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::WorkloadKind;
use crate::errors::PopcornErrorCode;
use crate::ids::CollectiveId;

/// Hard per-request resource ceilings enforced before execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceCaps {
    pub max_tokens: Option<u32>,
    pub max_diffusion_steps: Option<u32>,
    pub max_image_width: Option<u32>,
    pub max_image_height: Option<u32>,
    pub max_audio_seconds: Option<u32>,
}

/// Optional per-Collective policy restrictions layered on top of a Compute Target's base policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectivePolicyOverride {
    /// If `Some`, only models whose `id` or `sha256` appears here are permitted for this Collective.
    pub allowed_models: Option<Vec<String>>,
    pub blocked_models: Vec<String>,
    pub blocked_workloads: Vec<WorkloadKind>,
    pub blocked_tags: Vec<String>,
    pub resource_caps: Option<ResourceCaps>,
}

/// Per-Compute-Target model, workload, tag, and resource cap policy (Phase 1–3 seam).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetModelPolicy {
    pub pinned_installed: Vec<String>,
    pub allowed: Vec<String>,
    pub blocked: Vec<String>,
    pub blocked_workloads: Vec<WorkloadKind>,
    pub blocked_tags: Vec<String>,
    pub collective_overrides: BTreeMap<CollectiveId, CollectivePolicyOverride>,
    pub resource_caps: ResourceCaps,
    /// Phase 3 optional local zero-log classifier hook. Always `false` in Phase 1.
    /// Whenever `true`, `AvailabilityOffers` MUST advertise `policy_filtered: true`.
    pub policy_classifier_enabled: bool,
}

/// Request attributes evaluated by `TargetModelPolicy::evaluate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRequestContext {
    pub collective_id: CollectiveId,
    pub model_id: String,
    pub model_sha256: String,
    pub workload_kind: WorkloadKind,
    pub tags: Vec<String>,
    pub requested_tokens: Option<u32>,
    pub requested_diffusion_steps: Option<u32>,
    pub requested_image_width: Option<u32>,
    pub requested_image_height: Option<u32>,
    pub requested_audio_seconds: Option<u32>,
}

/// Typed policy denial returned when a request violates target or Collective rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDenial {
    pub code: PopcornErrorCode,
    pub reason: String,
}

impl PolicyDenial {
    fn rejected(reason: impl Into<String>) -> Self {
        Self {
            code: PopcornErrorCode::PolicyRejected,
            reason: reason.into(),
        }
    }
}

fn matches_model(list: &[String], model_id: &str, model_sha256: &str) -> bool {
    list.iter().any(|entry| {
        entry == model_id || (!model_sha256.is_empty() && entry.eq_ignore_ascii_case(model_sha256))
    })
}

fn check_caps(caps: &ResourceCaps, ctx: &PolicyRequestContext) -> Result<(), PolicyDenial> {
    // Enforce every supplied value, but require only fields used by this workload.
    let limits = [
        (
            WorkloadKind::ChatCompletions,
            "tokens",
            caps.max_tokens,
            ctx.requested_tokens,
        ),
        (
            WorkloadKind::ImageGeneration,
            "diffusion_steps",
            caps.max_diffusion_steps,
            ctx.requested_diffusion_steps,
        ),
        (
            WorkloadKind::ImageGeneration,
            "image_width",
            caps.max_image_width,
            ctx.requested_image_width,
        ),
        (
            WorkloadKind::ImageGeneration,
            "image_height",
            caps.max_image_height,
            ctx.requested_image_height,
        ),
        (
            WorkloadKind::AudioTranscription,
            "audio_seconds",
            caps.max_audio_seconds,
            ctx.requested_audio_seconds,
        ),
    ];
    for (kind, field, limit, requested) in limits {
        let Some(max) = limit else { continue };
        match requested {
            None if kind == ctx.workload_kind => {
                return Err(PolicyDenial::rejected(format!(
                    "requested_{field} required by max_{field} ({max})"
                )));
            }
            Some(req) if req > max => {
                return Err(PolicyDenial::rejected(format!(
                    "requested_{field} ({req}) exceeds max_{field} ({max})"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

impl TargetModelPolicy {
    /// Value to advertise in an availability offer's `policy_filtered` field.
    pub fn is_policy_filtered(&self) -> bool {
        self.policy_classifier_enabled
    }

    /// Quick check for whether a model/workload/tag combination is blocked for an optional Collective
    /// (used by Phase 2 Model Request candidate filtering).
    pub fn is_model_blocked(
        &self,
        collective_id: Option<&CollectiveId>,
        model_id: &str,
        model_sha256: &str,
        workload_kind: WorkloadKind,
        tags: &[String],
    ) -> bool {
        if matches_model(&self.blocked, model_id, model_sha256)
            || self.blocked_workloads.contains(&workload_kind)
            || tags.iter().any(|t| self.blocked_tags.contains(t))
        {
            return true;
        }
        if !self.allowed.is_empty()
            && !matches_model(&self.allowed, model_id, model_sha256)
            && !matches_model(&self.pinned_installed, model_id, model_sha256)
        {
            return true;
        }
        if let Some(cid) = collective_id
            && let Some(ov) = self.collective_overrides.get(cid)
        {
            if matches_model(&ov.blocked_models, model_id, model_sha256)
                || ov.blocked_workloads.contains(&workload_kind)
                || tags.iter().any(|t| ov.blocked_tags.contains(t))
            {
                return true;
            }
            if let Some(ref allowed) = ov.allowed_models
                && !matches_model(allowed, model_id, model_sha256)
            {
                return true;
            }
        }
        false
    }

    /// Evaluate a full inference request against target-level and Collective-level policies and caps.
    pub fn evaluate(&self, ctx: &PolicyRequestContext) -> Result<(), PolicyDenial> {
        if matches_model(&self.blocked, &ctx.model_id, &ctx.model_sha256) {
            return Err(PolicyDenial::rejected(format!(
                "model '{}' is blocked on this Compute Target",
                ctx.model_id
            )));
        }
        if self.blocked_workloads.contains(&ctx.workload_kind) {
            return Err(PolicyDenial::rejected(format!(
                "workload '{:?}' is blocked on this Compute Target",
                ctx.workload_kind
            )));
        }
        if let Some(tag) = ctx.tags.iter().find(|t| self.blocked_tags.contains(t)) {
            return Err(PolicyDenial::rejected(format!(
                "model tag '{tag}' is blocked on this Compute Target"
            )));
        }
        if !self.allowed.is_empty()
            && !matches_model(&self.allowed, &ctx.model_id, &ctx.model_sha256)
            && !matches_model(&self.pinned_installed, &ctx.model_id, &ctx.model_sha256)
        {
            return Err(PolicyDenial::rejected(format!(
                "model '{}' is not in this Compute Target's allowlist",
                ctx.model_id
            )));
        }

        if let Some(ov) = self.collective_overrides.get(&ctx.collective_id) {
            if matches_model(&ov.blocked_models, &ctx.model_id, &ctx.model_sha256) {
                return Err(PolicyDenial::rejected(format!(
                    "model '{}' is blocked for this Collective",
                    ctx.model_id
                )));
            }
            if ov.blocked_workloads.contains(&ctx.workload_kind) {
                return Err(PolicyDenial::rejected(format!(
                    "workload '{:?}' is blocked for this Collective",
                    ctx.workload_kind
                )));
            }
            if let Some(tag) = ctx.tags.iter().find(|t| ov.blocked_tags.contains(t)) {
                return Err(PolicyDenial::rejected(format!(
                    "model tag '{tag}' is blocked for this Collective"
                )));
            }
            if let Some(ref allowed) = ov.allowed_models
                && !matches_model(allowed, &ctx.model_id, &ctx.model_sha256)
            {
                return Err(PolicyDenial::rejected(format!(
                    "model '{}' is not allowed for this Collective",
                    ctx.model_id
                )));
            }
            if let Some(ref caps) = ov.resource_caps {
                check_caps(caps, ctx)?;
            }
        }

        check_caps(&self.resource_caps, ctx)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_ctx(cid: CollectiveId, model: &str) -> PolicyRequestContext {
        PolicyRequestContext {
            collective_id: cid,
            model_id: model.to_string(),
            model_sha256: "deadbeef".to_string(),
            workload_kind: WorkloadKind::ChatCompletions,
            tags: vec!["coding".to_string()],
            requested_tokens: Some(1024),
            requested_diffusion_steps: None,
            requested_image_width: None,
            requested_image_height: None,
            requested_audio_seconds: None,
        }
    }

    #[test]
    fn sha_blocklist_ignores_ascii_case() {
        let mut ctx = base_ctx(CollectiveId([1; 32]), "model");
        ctx.model_sha256 = "Ab".repeat(32);
        let mut policy = TargetModelPolicy::default();
        policy.blocked.push(ctx.model_sha256.to_ascii_lowercase());
        assert!(policy.evaluate(&ctx).is_err());
        assert!(policy.is_model_blocked(
            None,
            "model",
            &ctx.model_sha256,
            WorkloadKind::ChatCompletions,
            &[]
        ));
    }

    #[test]
    fn offer_filter_flag_tracks_classifier() {
        let mut policy = TargetModelPolicy::default();
        assert!(!policy.is_policy_filtered());
        policy.policy_classifier_enabled = true;
        assert!(policy.is_policy_filtered());
    }

    #[test]
    fn configured_caps_require_each_applicable_field_at_both_levels() {
        let cid = CollectiveId([1; 32]);
        let caps = ResourceCaps {
            max_tokens: Some(1024),
            max_diffusion_steps: Some(30),
            max_image_width: Some(512),
            max_image_height: Some(512),
            max_audio_seconds: Some(60),
        };
        let mut collective = TargetModelPolicy::default();
        collective
            .collective_overrides
            .entry(cid)
            .or_default()
            .resource_caps = Some(caps.clone());
        for policy in [
            collective,
            TargetModelPolicy {
                resource_caps: caps,
                ..Default::default()
            },
        ] {
            let mut ctx = base_ctx(cid, "m");
            assert!(policy.evaluate(&ctx).is_ok());
            ctx.requested_tokens = None;
            assert!(policy.evaluate(&ctx).is_err());
            ctx.workload_kind = WorkloadKind::Embeddings;
            assert!(policy.evaluate(&ctx).is_ok());
            ctx.requested_tokens = Some(1025);
            assert!(policy.evaluate(&ctx).is_err());
            ctx.requested_tokens = None;
            ctx.workload_kind = WorkloadKind::AudioTranscription;
            assert!(policy.evaluate(&ctx).is_err());
            ctx.requested_audio_seconds = Some(60);
            assert!(policy.evaluate(&ctx).is_ok());
            ctx.workload_kind = WorkloadKind::ImageGeneration;
            ctx.requested_image_width = Some(512);
            ctx.requested_image_height = Some(512);
            assert!(policy.evaluate(&ctx).is_err());
            ctx.requested_diffusion_steps = Some(30);
            assert!(policy.evaluate(&ctx).is_ok());
            for missing in [
                PolicyRequestContext {
                    requested_image_width: None,
                    ..ctx.clone()
                },
                PolicyRequestContext {
                    requested_image_height: None,
                    ..ctx
                },
            ] {
                assert!(policy.evaluate(&missing).is_err());
            }
        }
    }

    #[test]
    fn policy_enforces_allow_block_collective_overrides_and_caps() {
        let family = CollectiveId([1u8; 32]);
        let friends = CollectiveId([2u8; 32]);

        let mut overrides = BTreeMap::new();
        overrides.insert(
            friends,
            CollectivePolicyOverride {
                allowed_models: None,
                blocked_models: vec!["qwen-32b".to_string()],
                blocked_workloads: vec![WorkloadKind::ImageGeneration],
                blocked_tags: vec!["uncensored".to_string()],
                resource_caps: Some(ResourceCaps {
                    max_tokens: Some(512),
                    ..Default::default()
                }),
            },
        );

        let policy = TargetModelPolicy {
            pinned_installed: vec!["qwen-32b".to_string()],
            allowed: vec!["llama-8b".to_string()],
            blocked: vec!["evil-model".to_string()],
            blocked_workloads: vec![],
            blocked_tags: vec!["nsfw".to_string()],
            collective_overrides: overrides,
            resource_caps: ResourceCaps {
                max_tokens: Some(4096),
                max_diffusion_steps: Some(30),
                max_image_width: Some(1024),
                max_image_height: Some(1024),
                max_audio_seconds: Some(300),
            },
            policy_classifier_enabled: false,
        };

        // Family can run pinned qwen-32b within 4096 tokens
        assert!(policy.evaluate(&base_ctx(family, "qwen-32b")).is_ok());

        // Friends cannot run qwen-32b (collective block)
        let err = policy.evaluate(&base_ctx(friends, "qwen-32b")).unwrap_err();
        assert_eq!(err.code, PopcornErrorCode::PolicyRejected);

        // Friends cannot exceed 512 tokens on llama-8b (collective resource cap)
        let err = policy.evaluate(&base_ctx(friends, "llama-8b")).unwrap_err();
        assert_eq!(err.code, PopcornErrorCode::PolicyRejected);

        // Friends CAN run llama-8b within 512 tokens
        let mut ok_friends = base_ctx(friends, "llama-8b");
        ok_friends.requested_tokens = Some(256);
        assert!(policy.evaluate(&ok_friends).is_ok());

        // Unlisted model rejected by allowlist
        assert!(policy.evaluate(&base_ctx(family, "other-model")).is_err());

        // Blocked tag rejected
        let mut bad_tag = base_ctx(family, "llama-8b");
        bad_tag.tags.push("nsfw".to_string());
        assert!(policy.evaluate(&bad_tag).is_err());

        // Target-level image cap rejected
        let mut big_img = base_ctx(family, "llama-8b");
        big_img.workload_kind = WorkloadKind::ImageGeneration;
        big_img.requested_diffusion_steps = Some(10);
        big_img.requested_image_height = Some(512);
        big_img.requested_image_width = Some(2048);
        assert!(policy.evaluate(&big_img).is_err());
    }
}
