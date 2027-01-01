use crate::state::Model;
use popcorn_core::{ModelCatalogOrigin, ModelDescriptor, TargetModelPolicy};
use serde_json::Value;

/// Preserve all workload, tag and Collective restrictions when editing one model.
pub fn edit(
    mut p: TargetModelPolicy,
    id: String,
    hash: Option<&str>,
    choice: &str,
) -> TargetModelPolicy {
    let matches = |m: &String| m == &id || Some(m.as_str()) == hash;
    let allowed_before = p.allowed.iter().any(matches);
    p.blocked.retain(|m| !matches(m));
    p.pinned_installed.retain(|m| !matches(m));
    match choice {
        "Blocked" => p.blocked.push(id),
        "Pinned" => {
            if !p.allowed.is_empty() && !allowed_before {
                p.allowed.push(id.clone())
            }
            p.pinned_installed.push(id);
        }
        _ => {
            if !allowed_before && !p.allowed.is_empty() {
                p.allowed.push(id)
            }
        }
    }
    p
}
// Local manifests and request candidates may lack a node assessment. Estimate
// single-slot fit from the target capacity using the same reserves as the node.
fn capacity_fit(m: &ModelDescriptor, gpu: &crate::state::GpuTarget) -> Option<&'static str> {
    use popcorn_core::{
        ComputeBackend, ComputeTarget, ComputeTargetId, FitTier, MemoryPoolId, PhysicalMemoryPool,
        SharingProfile,
    };
    if gpu.vram_gb <= 0. || m.validate().is_err() {
        return None;
    }
    let backend: ComputeBackend =
        serde_json::from_value(Value::String(gpu.backend.to_ascii_lowercase())).ok()?;
    let total = (gpu.vram_gb * 1073741824.) as u64;
    let pool = PhysicalMemoryPool {
        pool_id: MemoryPoolId::new(&gpu.id),
        total_bytes: total,
        available_bytes: total,
        is_unified: backend == ComputeBackend::Metal,
        recommended_max_working_set_bytes: None,
    };
    let target = ComputeTarget {
        id: ComputeTargetId::new(&gpu.id),
        label: gpu.label.clone(),
        backend,
        memory_pool_id: pool.pool_id.clone(),
        vram_bytes: total,
        sharing_profile: SharingProfile::Auto,
        enabled: true,
        reserve_bytes: (gpu.reserve_gb * 1073741824.) as u64,
    };
    Some(
        match popcorn_core::evaluate_fit(m, &pool, &target, 1).tier {
            FitTier::GreatFit => "Great Fit",
            FitTier::TightFit { .. } => "Tight Fit",
            FitTier::WontFit => "Won't Fit",
        },
    )
}
fn extract_repo(m: &Value, id: &str) -> String {
    let mut parts = id.split('/');
    if let (Some(owner), Some(repo), Some(_)) = (parts.next(), parts.next(), parts.next())
        && !owner.is_empty()
        && !repo.is_empty()
    {
        return format!("{owner}/{repo}");
    }
    if let Some(url) = m["source_urls"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        && let Some(rest) = url.strip_prefix("https://huggingface.co/")
    {
        let mut segs = rest.split('/');
        if let (Some(owner), Some(repo)) = (segs.next(), segs.next())
            && !owner.is_empty()
            && !repo.is_empty()
        {
            return format!("{owner}/{repo}");
        }
    }
    String::new()
}

fn trust_label(m: &Value, repo: &str) -> String {
    let tags = m["tags"].as_array();
    if tags.is_some_and(|t| t.iter().any(|v| v == "hf-official")) {
        return "Official".into();
    }
    if tags.is_some_and(|t| t.iter().any(|v| v == "hf-trusted")) {
        return "Trusted".into();
    }
    let owner = repo.split('/').next().unwrap_or_default();
    if [
        "qwen",
        "meta-llama",
        "google",
        "mistralai",
        "deepseek-ai",
        "microsoft",
        "allenai",
        "ibm-granite",
        "zai-org",
        "moonshotai",
        "openai",
        "nvidia",
        "cohereforai",
        "huggingfacetb",
        "liquidai",
        "nomic-ai",
        "baai",
        "jinaai",
        "black-forest-labs",
        "stabilityai",
        "stable-diffusion-v1-5",
        "ggerganov",
        "ggml-org",
    ]
    .iter()
    .any(|o| owner.eq_ignore_ascii_case(o))
    {
        return "Official".into();
    }
    if [
        "bartowski",
        "unsloth",
        "lmstudio-community",
        "mradermacher",
        "thebloke",
        "maziyarpanahi",
    ]
    .iter()
    .any(|o| owner.eq_ignore_ascii_case(o))
    {
        return "Trusted".into();
    }
    String::new()
}

pub fn model(m: &Value, policies: &Value, targets: &[crate::state::GpuTarget]) -> Model {
    let id = m["id"].as_str().unwrap_or_default();
    let repo = extract_repo(m, id);
    let trust = trust_label(m, &repo);
    let catalog = match serde_json::from_value::<ModelCatalogOrigin>(m["catalog_origin"].clone()) {
        Ok(ModelCatalogOrigin::BundledStarter) => "Starter",
        Ok(ModelCatalogOrigin::HuggingFace) => "Hugging Face",
        Ok(_) => "Custom",
        Err(_) => m["catalog"].as_str().unwrap_or("Starter"),
    };
    let descriptor = serde_json::from_value(m.clone()).ok();
    let per_target = targets
        .iter()
        .map(|gpu| {
            let target = &gpu.id;
            let p = &policies[target];
            let has = |k: &str| {
                p[k].as_array()
                    .is_some_and(|xs| xs.iter().any(|x| x == id || x == &m["sha256"]))
            };
            let policy = if has("blocked") {
                "Blocked"
            } else if has("pinned_installed") {
                "Pinned"
            } else if !has("allowed")
                && p["allowed"].as_array().is_some_and(|list| !list.is_empty())
            {
                "Blocked"
            } else {
                "Allowed"
            };
            let tier = &m["assessments"][target]["tier"];
            let fit = match tier["tier"].as_str().or_else(|| tier.as_str()) {
                Some("great_fit") => "Great Fit",
                Some("tight_fit") => "Tight Fit",
                Some("wont_fit") => "Won't Fit",
                _ if gpu.vram_gb > 0.
                    && m["size_bytes"].as_u64().unwrap_or_default() as f32
                        > (gpu.vram_gb - gpu.reserve_gb) * 1073741824. =>
                {
                    "Won't Fit"
                }
                _ => m["fit"]
                    .as_str()
                    .or_else(|| descriptor.as_ref().and_then(|m| capacity_fit(m, gpu)))
                    .unwrap_or(""),
            };
            (target.clone(), (fit.into(), policy.into()))
        })
        .collect();
    Model {
        sha256: m["sha256"].as_str().unwrap_or_default().into(),
        descriptor,
        id: id.into(),
        name: m["name"].as_str().unwrap_or(id).into(),
        catalog: catalog.into(),
        repo,
        trust,
        per_target,
        fit: m["fit"].as_str().unwrap_or_default().into(),
        size_gb: m["size_bytes"].as_u64().unwrap_or_default() as f32 / 1e9,
        quantization: m["quantization"]
            .as_str()
            .unwrap_or("Unknown precision")
            .into(),
        context_length: m["recommended_context"].as_u64().unwrap_or_default() as u32,
        workload: match m["workload_kind"].as_str() {
            Some("embeddings") => "Embeddings",
            Some("image_generation") => "Images",
            Some("audio_transcription") => "Transcription",
            _ => "Chat",
        }
        .into(),
        installed: false,
    }
}

pub fn descriptors(models: &Value) -> Vec<ModelDescriptor> {
    let mut entries: Vec<_> = models["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| serde_json::from_value(m.clone()).ok())
        .collect();
    if entries.is_empty() {
        entries = popcorn_runtime::ModelCatalogManager::bundled();
    }
    entries
}

#[test]
fn changing_a_model_policy_preserves_other_restrictions() {
    let policy = TargetModelPolicy {
        blocked: vec!["old-hash".into(), "other".into()],
        blocked_tags: vec!["restricted".into()],
        allowed: vec!["first".into()],
        ..Default::default()
    };
    let policy = edit(policy, "example".into(), Some("old-hash"), "Pinned");
    assert_eq!(policy.blocked, ["other"]);
    assert_eq!(policy.pinned_installed, ["example"]);
    assert_eq!(policy.allowed, ["first", "example"]);
    let policy = edit(policy, "example".into(), None, "Allowed");
    assert!(policy.pinned_installed.is_empty());
    assert_eq!(policy.blocked_tags, ["restricted"]);
}
