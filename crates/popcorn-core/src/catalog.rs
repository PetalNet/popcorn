use serde::{Deserialize, Serialize};

use crate::domain::{ComputeTarget, PhysicalMemoryPool, WorkloadKind};
use crate::errors::CoreError;
use crate::ids::ModelRevisionId;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * 1024 * 1024;

/// Default minimum free reserve on unified memory systems (8 GiB, or 25% of total, whichever is larger).
pub const UNIFIED_MIN_RESERVE_BYTES: u64 = 8 * GIB;
/// Default minimum free reserve on discrete GPUs (1 GiB).
pub const DISCRETE_MIN_RESERVE_BYTES: u64 = GIB;

/// Pluggable source from which a `ModelDescriptor` originated.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "source", rename_all = "snake_case")]
pub enum ModelCatalogOrigin {
    BundledStarter,
    HuggingFace,
    CustomUrl(String),
    CollectiveCatalog(String),
    LocalFile,
}

/// Canonical, catalog-agnostic identity of a model revision used for Compute Target fit checks,
/// SHA-256 download verification, Endpoint Bindings, and Phase 2 Model Requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: String,
    pub name: String,
    pub family: String,
    pub quantization: String,
    pub revision: ModelRevisionId,
    pub sha256: String,
    pub size_bytes: u64,
    pub workload_kind: WorkloadKind,
    pub recommended_context: u32,
    pub min_context: u32,
    pub n_layers: u32,
    pub n_kv_heads: u32,
    pub head_dim: u32,
    pub supports_vision: bool,
    pub supports_tools: bool,
    pub tags: Vec<String>,
    pub source_urls: Vec<String>,
    pub catalog_origin: ModelCatalogOrigin,
}

impl ModelDescriptor {
    pub fn validate(&self) -> Result<(), CoreError> {
        let reason = if self.id.trim().is_empty() || self.name.trim().is_empty() {
            "model id and name must be non-empty"
        } else if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            "model sha256 must contain 64 lowercase hexadecimal digits"
        } else if self.size_bytes == 0 {
            "model size_bytes must be positive"
        } else if matches!(
            self.workload_kind,
            WorkloadKind::ChatCompletions | WorkloadKind::Embeddings
        ) && (self.n_layers == 0
            || self.n_kv_heads == 0
            || self.head_dim == 0
            || self.min_context == 0)
        {
            "n_layers, n_kv_heads, head_dim and min_context must be positive"
        } else if self.recommended_context < self.min_context {
            "model recommended_context must be at least min_context"
        } else {
            return Ok(());
        };
        Err(CoreError::InvalidModelDescriptor(reason.into()))
    }
}

/// Computed hardware fit tier for a `(ModelDescriptor, PhysicalMemoryPool, ComputeTarget)` tuple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tier", rename_all = "snake_case")]
pub enum FitTier {
    GreatFit,
    TightFit { max_safe_context: u32 },
    WontFit,
}

/// Detailed memory breakdown produced by `evaluate_fit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FitAssessment {
    pub tier: FitTier,
    pub weights_bytes: u64,
    pub kv_cache_bytes: u64,
    pub scratch_bytes: u64,
    pub reserve_bytes: u64,
    pub required_bytes: u64,
    pub available_bytes: u64,
    pub explanation: String,
}

/// Compute FP16 KV-cache bytes per token across `slots` concurrent sequences:
/// `slots * n_layers * 2 (K+V) * n_kv_heads * head_dim * 2 (FP16 bytes)`.
pub fn kv_bytes_per_token(descriptor: &ModelDescriptor, slots: u32) -> u128 {
    let eff_slots = slots.max(1) as u128;
    eff_slots
        .saturating_mul(descriptor.n_layers as u128)
        .saturating_mul(2)
        .saturating_mul(descriptor.n_kv_heads as u128)
        .saturating_mul(descriptor.head_dim as u128)
        .saturating_mul(2)
}

/// Evaluate whether `descriptor` fits cleanly on `target` backed by `pool` without silent CPU spill
/// or context truncation.
///
/// Reserve policy:
/// - Unified memory: at least `max(25% of pool.total_bytes, 8 GiB, target.reserve_bytes)` kept free,
///   and working set capped below `pool.recommended_max_working_set_bytes` when present.
/// - Discrete GPU: at least `max(1 GiB, target.reserve_bytes)` kept free.
pub fn evaluate_fit(
    descriptor: &ModelDescriptor,
    pool: &PhysicalMemoryPool,
    target: &ComputeTarget,
    slots: u32,
) -> FitAssessment {
    let weights_bytes = descriptor.size_bytes;
    let reject = |explanation| FitAssessment {
        tier: FitTier::WontFit,
        weights_bytes,
        kv_cache_bytes: 0,
        scratch_bytes: 0,
        reserve_bytes: 0,
        required_bytes: 0,
        available_bytes: 0,
        explanation,
    };
    if let Err(error) = descriptor.validate() {
        return reject(error.to_string());
    }
    if target.memory_pool_id != pool.pool_id {
        return reject(format!(
            "memory pool mismatch: target requires {:?}, supplied {:?}",
            target.memory_pool_id, pool.pool_id
        ));
    }
    let scratch_bytes = (weights_bytes / 20).clamp(256 * MIB, 2 * GIB);

    let default_reserve = if pool.is_unified {
        pool.total_bytes.div_ceil(4).max(UNIFIED_MIN_RESERVE_BYTES)
    } else {
        DISCRETE_MIN_RESERVE_BYTES
    };
    let reserve_bytes = target.reserve_bytes.max(default_reserve);

    let raw_pool_available = if pool.is_unified {
        pool.available_bytes.min(pool.total_bytes)
    } else {
        pool.available_bytes
            .min(pool.total_bytes)
            .min(target.vram_bytes)
    };

    let mut max_working_set_budget = raw_pool_available.saturating_sub(reserve_bytes);
    if pool.is_unified
        && let Some(rec_max) = pool.recommended_max_working_set_bytes
    {
        max_working_set_budget = max_working_set_budget.min(rec_max.saturating_sub(1));
    }

    let kv_per_tok = kv_bytes_per_token(descriptor, slots);
    let recommended_kv_u128 = kv_per_tok.saturating_mul(descriptor.recommended_context as u128);
    let kv_cache_bytes = u64::try_from(recommended_kv_u128).unwrap_or(u64::MAX);

    let recommended_working_set = weights_bytes
        .saturating_add(kv_cache_bytes)
        .saturating_add(scratch_bytes);
    let required_bytes = recommended_working_set.saturating_add(reserve_bytes);
    let available_bytes = max_working_set_budget.saturating_add(reserve_bytes);

    if recommended_working_set <= max_working_set_budget {
        return FitAssessment {
            tier: FitTier::GreatFit,
            weights_bytes,
            kv_cache_bytes,
            scratch_bytes,
            reserve_bytes,
            required_bytes,
            available_bytes,
            explanation: format!(
                "Fits at full recommended context ({} tokens) with {:.2} GiB headroom",
                descriptor.recommended_context,
                (max_working_set_budget - recommended_working_set) as f64 / (GIB as f64)
            ),
        };
    }

    // Check if reducing context (still >= min_context) makes it a TightFit for KV-bearing models.
    let base_working_set = weights_bytes.saturating_add(scratch_bytes);
    if kv_per_tok > 0 && base_working_set < max_working_set_budget {
        let remaining_for_kv = (max_working_set_budget - base_working_set) as u128;
        let max_safe_ctx_u128 =
            (remaining_for_kv / kv_per_tok).min(descriptor.recommended_context as u128);
        let max_safe_context = u32::try_from(max_safe_ctx_u128).unwrap_or(u32::MAX);

        if max_safe_context >= descriptor.min_context && max_safe_context > 0 {
            return FitAssessment {
                tier: FitTier::TightFit { max_safe_context },
                weights_bytes,
                kv_cache_bytes,
                scratch_bytes,
                reserve_bytes,
                required_bytes,
                available_bytes,
                explanation: format!(
                    "Fits only with reduced context up to {max_safe_context} tokens (recommended: {})",
                    descriptor.recommended_context
                ),
            };
        }
    }

    FitAssessment {
        tier: FitTier::WontFit,
        weights_bytes,
        kv_cache_bytes,
        scratch_bytes,
        reserve_bytes,
        required_bytes,
        available_bytes,
        explanation: format!(
            "Requires {:.2} GiB working set (weights + KV + scratch) exceeding {:.2} GiB safe budget",
            recommended_working_set as f64 / (GIB as f64),
            max_working_set_budget as f64 / (GIB as f64)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ComputeBackend, MemoryPoolId, SharingProfile};
    use crate::ids::ComputeTargetId;

    fn m4_24gb_pool_and_target() -> (PhysicalMemoryPool, ComputeTarget) {
        let pool = PhysicalMemoryPool {
            pool_id: MemoryPoolId::new("apple-unified-0"),
            total_bytes: 24 * GIB,
            available_bytes: 24 * GIB,
            is_unified: true,
            recommended_max_working_set_bytes: Some(18 * GIB),
        };
        let target = ComputeTarget {
            id: ComputeTargetId::new("metal-0"),
            label: "Apple M4 GPU".to_string(),
            backend: ComputeBackend::Metal,
            memory_pool_id: MemoryPoolId::new("apple-unified-0"),
            vram_bytes: 24 * GIB,
            sharing_profile: SharingProfile::Auto,
            enabled: true,
            reserve_bytes: 0,
        };
        (pool, target)
    }

    fn rtx_4090_24gb_pool_and_target() -> (PhysicalMemoryPool, ComputeTarget) {
        let pool = PhysicalMemoryPool {
            pool_id: MemoryPoolId::new("cuda-vram-0"),
            total_bytes: 24 * GIB,
            available_bytes: 24 * GIB,
            is_unified: false,
            recommended_max_working_set_bytes: None,
        };
        let target = ComputeTarget {
            id: ComputeTargetId::new("cuda-0"),
            label: "NVIDIA RTX 4090".to_string(),
            backend: ComputeBackend::Cuda,
            memory_pool_id: MemoryPoolId::new("cuda-vram-0"),
            vram_bytes: 24 * GIB,
            sharing_profile: SharingProfile::Auto,
            enabled: true,
            reserve_bytes: 0,
        };
        (pool, target)
    }

    fn make_llm(
        id: &str,
        size_gib: u64,
        recommended_context: u32,
        min_context: u32,
        n_layers: u32,
        n_kv_heads: u32,
        head_dim: u32,
    ) -> ModelDescriptor {
        ModelDescriptor {
            id: id.to_string(),
            name: id.to_string(),
            family: "test".to_string(),
            quantization: "Q4_K_M".to_string(),
            revision: ModelRevisionId::new("rev-1"),
            sha256: "a".repeat(64),
            size_bytes: size_gib * GIB,
            workload_kind: WorkloadKind::ChatCompletions,
            recommended_context,
            min_context,
            n_layers,
            n_kv_heads,
            head_dim,
            supports_vision: false,
            supports_tools: true,
            tags: vec!["coding".to_string()],
            source_urls: vec!["https://example.invalid/model.gguf".to_string()],
            catalog_origin: ModelCatalogOrigin::BundledStarter,
        }
    }

    #[test]
    fn invalid_descriptors_cannot_fit() {
        let (pool, target) = m4_24gb_pool_and_target();
        let m = make_llm("m", 1, 4096, 2048, 1, 1, 1);
        assert!(m.validate().is_ok());
        for workload_kind in [WorkloadKind::ChatCompletions, WorkloadKind::Embeddings] {
            let model = ModelDescriptor {
                workload_kind,
                ..m.clone()
            };
            for invalid in [
                ModelDescriptor {
                    n_layers: 0,
                    ..model.clone()
                },
                ModelDescriptor {
                    n_kv_heads: 0,
                    ..model.clone()
                },
                ModelDescriptor {
                    head_dim: 0,
                    ..model.clone()
                },
                ModelDescriptor {
                    min_context: 0,
                    ..model
                },
            ] {
                assert!(matches!(
                    invalid.validate(),
                    Err(CoreError::InvalidModelDescriptor(_))
                ));
                assert_eq!(
                    evaluate_fit(&invalid, &pool, &target, 1).tier,
                    FitTier::WontFit
                );
            }
        }
        for invalid in [
            ModelDescriptor {
                sha256: "A".repeat(64),
                ..m.clone()
            },
            ModelDescriptor {
                id: String::new(),
                ..m.clone()
            },
            ModelDescriptor {
                name: " ".into(),
                ..m.clone()
            },
            ModelDescriptor {
                sha256: "a".repeat(63),
                ..m.clone()
            },
            ModelDescriptor {
                sha256: "g".repeat(64),
                ..m.clone()
            },
            ModelDescriptor {
                size_bytes: 0,
                ..m.clone()
            },
            ModelDescriptor {
                recommended_context: 2047,
                ..m
            },
        ] {
            assert!(invalid.validate().is_err());
            assert_eq!(
                evaluate_fit(&invalid, &pool, &target, 1).tier,
                FitTier::WontFit
            );
        }
    }

    #[test]
    fn fit_checks_pool_identity_rounded_reserve_and_exclusive_limit() {
        let (mut pool, target) = m4_24gb_pool_and_target();
        pool.total_bytes = 36 * GIB + 1;
        let model = make_llm("m", 1, 2048, 2048, 1, 1, 1);
        let fit = evaluate_fit(&model, &pool, &target, 1);
        assert_eq!(fit.reserve_bytes, 9 * GIB + 1);
        let working_set = fit.required_bytes - fit.reserve_bytes;
        pool.recommended_max_working_set_bytes = Some(working_set);
        assert_eq!(
            evaluate_fit(&model, &pool, &target, 1).tier,
            FitTier::WontFit
        );
        pool.recommended_max_working_set_bytes = Some(working_set + 1);
        assert_eq!(
            evaluate_fit(&model, &pool, &target, 1).tier,
            FitTier::GreatFit
        );
        pool.pool_id = MemoryPoolId::new("other");
        let mismatch = evaluate_fit(&model, &pool, &target, 1);
        assert_eq!(mismatch.tier, FitTier::WontFit);
        assert!(mismatch.explanation.contains("memory pool mismatch"));
    }

    #[test]
    fn apple_m4_24gb_unified_memory_fit_tiers() {
        let (pool, target) = m4_24gb_pool_and_target();

        // 8B model (5 GiB) with 16k ctx -> GreatFit (budget is 24 - 8 = 16 GiB)
        let small = make_llm("llama-8b", 5, 16_384, 4_096, 32, 8, 128);
        let fit_small = evaluate_fit(&small, &pool, &target, 1);
        assert_eq!(fit_small.reserve_bytes, 8 * GIB);
        assert_eq!(fit_small.tier, FitTier::GreatFit);

        // 14B model (10 GiB) with 65536 ctx -> KV is 40*2*8*128*2 = 163840 B/tok -> 10 GiB KV -> TightFit!
        let medium = make_llm("qwen-14b", 10, 65_536, 8_192, 40, 8, 128);
        let fit_medium = evaluate_fit(&medium, &pool, &target, 1);
        match fit_medium.tier {
            FitTier::TightFit { max_safe_context } => {
                assert!(max_safe_context >= 8_192);
                assert!(max_safe_context < 65_536);
            }
            other => panic!("expected TightFit on M4 24 GiB, got {other:?}"),
        }

        // 32B model (19 GiB) -> exceeds 16 GiB working-set budget -> WontFit
        let large = make_llm("qwen-32b", 19, 32_768, 4_096, 64, 8, 128);
        let fit_large = evaluate_fit(&large, &pool, &target, 1);
        assert_eq!(fit_large.tier, FitTier::WontFit);
    }

    #[test]
    fn rtx_4090_24gb_discrete_gpu_fit_tiers() {
        let (pool, target) = rtx_4090_24gb_pool_and_target();

        // 32B Q4 (19 GiB) with 8k ctx -> 19 + 0.95 scratch + 2 GiB KV = 21.95 GiB <= 23 GiB -> GreatFit
        let coder_32b = make_llm("qwen-32b-8k", 19, 8_192, 4_096, 64, 8, 128);
        let fit_great = evaluate_fit(&coder_32b, &pool, &target, 1);
        assert_eq!(fit_great.reserve_bytes, GIB);
        assert_eq!(fit_great.tier, FitTier::GreatFit);

        // Same 32B Q4 with 32k ctx -> KV is 8 GiB -> total 27.95 GiB > 23 GiB -> TightFit
        let coder_32b_long = make_llm("qwen-32b-32k", 19, 32_768, 4_096, 64, 8, 128);
        let fit_tight = evaluate_fit(&coder_32b_long, &pool, &target, 1);
        match fit_tight.tier {
            FitTier::TightFit { max_safe_context } => {
                assert!(max_safe_context >= 4_096);
                assert!(max_safe_context < 32_768);
            }
            other => panic!("expected TightFit on RTX 4090, got {other:?}"),
        }

        // 70B Q4 (40 GiB) -> WontFit
        let huge = make_llm("llama-70b", 40, 8_192, 4_096, 80, 8, 128);
        let fit_wont = evaluate_fit(&huge, &pool, &target, 1);
        assert_eq!(fit_wont.tier, FitTier::WontFit);
    }

    #[test]
    fn recommended_max_working_set_caps_unified_memory() {
        let (mut pool, target) = m4_24gb_pool_and_target();
        pool.recommended_max_working_set_bytes = Some(12 * GIB);

        // 13 GiB model would fit in 24 - 8 = 16 GiB, but exceeds 12 GiB recommended_max_working_set_bytes
        let model = make_llm("model-13g", 13, 4_096, 2_048, 32, 8, 128);
        let fit = evaluate_fit(&model, &pool, &target, 1);
        assert_eq!(fit.tier, FitTier::WontFit);
    }
}
