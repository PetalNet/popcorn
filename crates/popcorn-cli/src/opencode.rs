use crate::{
    client::{Node, field, segment},
    config,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(clap::Subcommand)]
pub enum OpenCode {
    Export {
        #[arg(long, conflicts_with = "merge_config")]
        out: Option<PathBuf>,
        #[arg(long, value_name = "OPENCODE_JSON")]
        merge_config: Option<PathBuf>,
    },
}

fn providers(base: &str, list: &Value) -> Result<Value> {
    let rows = list
        .as_array()
        .or_else(|| list["endpoints"].as_array())
        .or_else(|| list["bindings"].as_array())
        .context("expected endpoint list")?;
    let mut output = json!({});
    let mut entries = vec![];
    let mut counts = std::collections::HashMap::new();
    for row in rows {
        let binding = row.get("binding").unwrap_or(row);
        if !binding["superseded_at_unix"].is_null()
            || binding["workload_kind"]
                .as_str()
                .is_some_and(|w| w != "chat_completions")
        {
            continue;
        }
        let id = segment(field(row, &["binding_id", "endpoint_id", "id"])?)?;
        let model = field(row, &["model_id", "model"])?;
        let alias = field(row, &["node_alias", "node"])?;
        let key = alias.to_ascii_lowercase().replace(
            |c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c),
            "-",
        );
        let max_ctx = binding
            .pointer("/canaries/max_context_tokens")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .unwrap_or(8192);
        let max_out = (max_ctx / 4).clamp(1024, 4096);
        *counts.entry(key.clone()).or_insert(0) += 1;
        entries.push((key, id, model, alias, max_ctx, max_out));
    }
    for (key, id, model, alias, max_ctx, max_out) in entries {
        let key = if counts[&key] > 1 {
            format!("{key}-{id}")
        } else {
            key
        };
        ensure!(output.get(&key).is_none(), "ambiguous provider ID {key}");
        output[key] = json!({"name":alias,"npm":"@ai-sdk/openai-compatible",
            "options":{"baseURL":format!("{base}/e/{id}/v1"),"apiKey":"{env:POPCORN_LOCAL_TOKEN}"},
            "models":{(model):{"name":model,"limit":{"context":max_ctx,"output":max_out}}}});
    }
    Ok(output)
}

pub async fn run(node: &Node, cmd: OpenCode) -> Result<()> {
    let OpenCode::Export { out, merge_config } = cmd;
    let endpoints = node.get("endpoints", &json!({})).await?;
    let providers = providers(&node.base, &endpoints)?;
    let path = merge_config.as_ref().or(out.as_ref());
    let old = path.map(|p| config::read(p)).transpose()?.flatten();
    let mut doc: Value = if merge_config.is_some() {
        serde_json::from_slice(old.as_deref().unwrap_or(b"{}"))?
    } else {
        json!({})
    };
    let registry = doc
        .as_object_mut()
        .context("expected JSON object")?
        .entry("provider")
        .or_insert(json!({}))
        .as_object_mut()
        .context("expected provider object")?;
    for (key, entry) in providers.as_object().unwrap() {
        if let Some(existing) = registry.get(key) {
            ensure!(
                existing == entry,
                "refusing to replace existing provider {key}"
            );
        }
        registry.insert(key.clone(), entry.clone());
    }
    let text = serde_json::to_string_pretty(&doc)?;
    if let Some(path) = path {
        config::replace(path, old.as_deref(), text.as_bytes(), false)?
    } else {
        println!("{text}")
    }
    Ok(())
}

#[test]
fn same_alias_different_bindings() {
    let config = providers(
        "http://127.0.0.1:7410",
        &json!([{"node":"desk","id":"a","model":"x"},{"node":"desk","id":"b","model":"x"}]),
    )
    .unwrap();
    for id in ["a", "b"] {
        assert_eq!(
            config[format!("desk-{id}")]["options"]["baseURL"],
            format!("http://127.0.0.1:7410/e/{id}/v1")
        );
    }
}
