use crate::state::Model;
use popcorn_core::{ModelCatalogOrigin, ModelDescriptor, TargetModelPolicy};
use serde_json::Value;

/// Preserve all workload, tag and Collective restrictions when editing one model.
pub fn edit(mut p: TargetModelPolicy, id: String, choice: &str) -> TargetModelPolicy {
    let allowed_before = p.allowed.contains(&id);
    p.blocked.retain(|m| m != &id);
    p.pinned_installed.retain(|m| m != &id);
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
pub fn model(m: &Value, policies: &Value, targets: &[(String, String)]) -> Model {
    let id = m["id"].as_str().unwrap_or_default();
    let catalog = match serde_json::from_value::<ModelCatalogOrigin>(m["catalog_origin"].clone()) {
        Ok(ModelCatalogOrigin::BundledStarter) => "Starter",
        Ok(ModelCatalogOrigin::HuggingFace) => "Hugging Face",
        Ok(_) => "Custom",
        Err(_) => m["catalog"].as_str().unwrap_or("Starter"),
    };
    let per_target = targets
        .iter()
        .map(|(target, _)| {
            let p = &policies[target];
            let has = |k: &str| {
                p[k].as_array()
                    .is_some_and(|xs| xs.iter().any(|x| x == id || x == &m["sha256"]))
            };
            let policy = if has("blocked") {
                "Blocked"
            } else if has("pinned_installed") {
                "Pinned"
            } else if has("allowed") || p["allowed"].as_array().is_some_and(Vec::is_empty) {
                "Allowed"
            } else {
                ""
            };
            let fit = match m["assessments"][target]["tier"]["tier"].as_str() {
                Some("great_fit") => "Great Fit",
                Some("tight_fit") => "Tight Fit",
                Some("wont_fit") => "Won't Fit",
                _ => m["fit"].as_str().unwrap_or(""),
            };
            (target.clone(), (fit.into(), policy.into()))
        })
        .collect();
    Model {
        descriptor: serde_json::from_value(m.clone()).ok(),
        id: id.into(),
        name: m["name"].as_str().unwrap_or(id).into(),
        catalog: catalog.into(),
        per_target,
        fit: m["fit"].as_str().unwrap_or_default().into(),
        policy: String::new(),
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
