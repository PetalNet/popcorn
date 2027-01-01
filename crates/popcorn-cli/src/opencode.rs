use crate::{
    client::{Node, field, segment},
    config,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(clap::Subcommand)]
pub enum OpenCode {
    Export {
        #[arg(long, conflicts_with = "merge_config")]
        out: Option<PathBuf>,
        #[arg(long, value_name = "OPENCODE_JSON")]
        merge_config: Option<PathBuf>,
    },
}

fn token_reference(path: Option<&Path>) -> Result<String> {
    let Some(path) = path else {
        return Ok("{env:POPCORN_LOCAL_TOKEN}".into());
    };
    let path = std::path::absolute(path)?;
    #[cfg(unix)]
    let path = dirs::home_dir()
        .and_then(|home| path.strip_prefix(home).ok())
        .map(|relative| Path::new("~").join(relative))
        .unwrap_or(path);
    Ok(format!("{{file:{}}}", path.display()))
}

fn providers(base: &str, list: &Value, token_path: Option<&Path>) -> Result<Value> {
    let api_key = token_reference(token_path)?;
    let rows = list
        .as_array()
        .or_else(|| list["endpoints"].as_array())
        .or_else(|| list["bindings"].as_array())
        .context("expected endpoint list")?;
    let mut output = json!({});
    let mut entries = vec![];
    let mut counts = std::collections::HashMap::new();
    let mut model_counts = std::collections::HashMap::new();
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
        let alias = field(row, &["node_alias", "node"])?.trim();
        let alias = if alias.strip_prefix("Node-").is_some_and(|suffix| {
            suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
        }) {
            "Local"
        } else {
            alias
        };
        let key = alias.to_ascii_lowercase().replace(
            |c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c),
            "-",
        );
        let max_ctx = binding
            .pointer("/canaries/max_context_tokens")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .unwrap_or(32768);
        let max_out = (max_ctx / 4).clamp(1024, 4096);
        let verified = binding
            .pointer("/canaries/verified_at_unix")
            .and_then(Value::as_i64)
            .is_some_and(|t| t > 0);
        let tools_disabled =
            verified && binding.pointer("/canaries/tools").and_then(Value::as_bool) == Some(false);
        *counts.entry(key.clone()).or_insert(0) += 1;
        *model_counts.entry((alias, model)).or_insert(0) += 1;
        entries.push((key, id, model, alias, max_ctx, max_out, tools_disabled));
    }
    for (key, id, model, alias, max_ctx, max_out, tools_disabled) in entries {
        let mut name = format!("Popcorn · {alias}");
        let key = if counts[&key] > 1 {
            name.push_str(&format!(" · {model}"));
            if model_counts[&(alias, model)] > 1 {
                name.push_str(&format!(" · {id}"));
            }
            format!("popcorn-{key}-{id}")
        } else {
            format!("popcorn-{key}")
        };
        ensure!(output.get(&key).is_none(), "ambiguous provider ID {key}");
        let mut entry = json!({"name":model,"limit":{"context":max_ctx,"output":max_out}});
        if tools_disabled {
            entry["tool_call"] = json!(false);
        }
        output[key] = json!({"name":name,"npm":"@ai-sdk/openai-compatible",
            "options":{"baseURL":format!("{base}/e/{id}/v1"),"apiKey":api_key},
            "models":{(model):entry}});
    }
    Ok(output)
}

pub async fn run(node: &Node, cmd: OpenCode, token_path: Option<&Path>) -> Result<()> {
    let OpenCode::Export { out, merge_config } = cmd;
    let endpoints = node.get("endpoints", &json!({})).await?;
    let providers = providers(&node.base, &endpoints, token_path)?;
    let path = merge_config.as_ref().or(out.as_ref());
    let old = path.map(|p| config::read(p)).transpose()?.flatten();
    let mut doc: Value = if merge_config.is_some() {
        serde_json::from_slice(old.as_deref().unwrap_or(b"{}"))?
    } else {
        json!({})
    };
    merge_providers(&mut doc, &node.base, providers)?;
    let text = serde_json::to_string_pretty(&doc)?;
    if let Some(path) = path {
        config::replace(path, old.as_deref(), text.as_bytes(), false)?
    } else {
        println!("{text}")
    }
    Ok(())
}

fn merge_providers(doc: &mut Value, base: &str, providers: Value) -> Result<()> {
    let registry = doc
        .as_object_mut()
        .context("expected JSON object")?
        .entry("provider")
        .or_insert(json!({}))
        .as_object_mut()
        .context("expected provider object")?;
    let prefix = format!("{base}/e/");
    registry.retain(|_, entry| {
        !entry
            .pointer("/options/baseURL")
            .and_then(Value::as_str)
            .is_some_and(|url| {
                url.starts_with(&prefix) || url.starts_with("http://127.0.0.1:7410/e/")
            })
    });
    for (key, entry) in providers.as_object().unwrap() {
        ensure!(
            !registry.contains_key(key),
            "refusing to replace existing provider {key}"
        );
        registry.insert(key.clone(), entry.clone());
    }
    Ok(())
}

#[test]
fn friendly_names_and_token_reference() {
    let config = providers(
        "http://127.0.0.1:7410",
        &json!([
            {"node":"Node-deadbeef","id":"a","model":"x"},
            {"node":"My Desk","id":"b","model":"x"},
            {"node":"My Desk","id":"c","model":"y"}
        ]),
        Some(Path::new("/tmp/local_token")),
    )
    .unwrap();
    assert_eq!(config["popcorn-local"]["name"], "Popcorn · Local");
    #[cfg(unix)]
    assert_eq!(
        config["popcorn-local"]["options"]["apiKey"],
        "{file:/tmp/local_token}"
    );
    assert_eq!(config["popcorn-my-desk-b"]["name"], "Popcorn · My Desk · x");
    assert_eq!(config["popcorn-my-desk-c"]["name"], "Popcorn · My Desk · y");
    assert_eq!(token_reference(None).unwrap(), "{env:POPCORN_LOCAL_TOKEN}");
}

#[test]
fn merge_preserves_unmanaged_providers_and_rejects_collisions() {
    let base = "http://127.0.0.1:9100";
    let mut doc = json!({"provider":{
        "node-deadbeef":{"options":{"baseURL":"http://127.0.0.1:7410/e/old/v1"}},
        "obsolete":{"options":{"baseURL":"http://127.0.0.1:9100/e/old/v1"}},
        "popcorn-desk":{"options":{"baseURL":"http://127.0.0.1:9100/else"}}
    }});
    merge_providers(&mut doc, base, json!({})).unwrap();
    assert_eq!(doc["provider"].as_object().unwrap().len(), 1);
    assert!(merge_providers(&mut doc, base, json!({"popcorn-desk":{}})).is_err());
}

#[test]
fn same_alias_different_bindings() {
    let config = providers(
        "http://127.0.0.1:7410",
        &json!([{"node":"desk","id":"a","model":"x"},{"node":"desk","id":"b","model":"x"}]),
        None,
    )
    .unwrap();
    for id in ["a", "b"] {
        assert_eq!(
            config[format!("popcorn-desk-{id}")]["name"],
            format!("Popcorn · desk · x · {id}")
        );
        assert_eq!(
            config[format!("popcorn-desk-{id}")]["options"]["baseURL"],
            format!("http://127.0.0.1:7410/e/{id}/v1")
        );
    }
}
