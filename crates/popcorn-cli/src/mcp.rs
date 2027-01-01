use crate::client::Node;
use anyhow::Result;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn tools() -> Value {
    let id = json!({"type":"string","minLength":1});
    let messages = json!({
        "type":"array", "minItems":1,
        "items":{"type":"object","required":["role"],"properties":{"role":id}}
    });
    json!([
        {
            "name":"popcorn_availability",
            "description":"Inspect current offers and forecasts. Choose a binding explicitly.",
            "inputSchema":{
                "type":"object", "additionalProperties":false,
                "properties":{"collective":id,"model":id,"horizon_s":{"type":"integer","minimum":0}}
            }
        },
        {
            "name":"popcorn_endpoint_info",
            "description":"Read limits, verified capabilities and forecasts for one binding.",
            "inputSchema":{
                "type":"object","additionalProperties":false,
                "properties":{"endpoint_id":id},"required":["endpoint_id"]
            }
        },
        {
            "name":"popcorn_chat",
            "description":"Run one chat on the selected binding. Interrupted output is partial. Never retries.",
            "inputSchema":{
                "type":"object","additionalProperties":false,
                "properties":{
                    "endpoint_id":id,"messages":messages,
                    "max_tokens":{"type":"integer","minimum":1},
                    "tools":{"type":"array","items":{"type":"object"}},
                    "response_format":{"type":"object"}
                },
                "required":["endpoint_id","messages"]
            }
        }
    ])
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn valid(schema: &Value, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    if let Some(required) = schema["required"].as_array()
        && required
            .iter()
            .any(|k| args.get(k.as_str().unwrap()).is_none())
    {
        return false;
    }
    map.iter().all(|(key, v)| {
        let prop = &schema["properties"][key];
        match prop["type"].as_str() {
            Some("string") => v.as_str().is_some_and(|s| !s.is_empty()),
            Some("integer") => v
                .as_u64()
                .is_some_and(|n| n >= prop["minimum"].as_u64().unwrap_or(0)),
            Some("object") => v.is_object(),
            Some("array") => v.as_array().is_some_and(|a| {
                a.len() as u64 >= prop["minItems"].as_u64().unwrap_or(0)
                    && a.iter().all(|item| {
                        item.is_object()
                            && (key != "messages"
                                || item["role"].as_str().is_some_and(|s| !s.is_empty()))
                    })
            }),
            _ => false,
        }
    })
}

async fn dispatch(node: &Result<Node>, req: Value) -> Option<Value> {
    let id = &req["id"];
    let Some(method) = req["method"]
        .as_str()
        .filter(|_| req["jsonrpc"] == "2.0" && (id.is_null() || id.is_string() || id.is_number()))
    else {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    };
    req.get("id")?;
    let params = &req["params"];
    let result = match method {
        "initialize" => {
            let supported = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| supported.contains(v))
                .unwrap_or("2025-11-25");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"popcorn","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            let catalog = tools();
            let Some(tool) = catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == params["name"])
            else {
                return Some(error(id, -32602, "Unknown tool"));
            };
            let mut args = params.get("arguments").cloned().unwrap_or(json!({}));
            if !valid(&tool["inputSchema"], &args) {
                return Some(error(id, -32602, "Invalid tool arguments"));
            }
            let endpoint = args
                .as_object_mut()
                .unwrap()
                .remove("endpoint_id")
                .unwrap_or_default();
            let Ok(node) = node else {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"result":{"isError":true,"content":[{"type":"text","text":"Local Node credentials unavailable"}]}}),
                );
            };
            let call = match tool["name"].as_str() {
                Some("popcorn_availability") => node.get("availability", &args).await,
                Some("popcorn_endpoint_info") => node.endpoint(endpoint.as_str().unwrap()).await,
                Some("popcorn_chat") => {
                    node.chat(endpoint.as_str().unwrap(), args, true, false)
                        .await
                }
                _ => unreachable!(),
            };
            match call {
                Ok(mut value) => {
                    node.redact(&mut value);
                    json!({"structuredContent":value,"content":[{"type":"text","text":value.to_string()}],"isError":false})
                }
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub async fn serve(url: &str, dir: &std::path::Path) -> Result<()> {
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut output = tokio::io::stdout();
    while let Some(line) = input.next_line().await? {
        let node = Node::new(url, dir);
        let mut response = match serde_json::from_str(&line) {
            Ok(req) => match dispatch(&node, req).await {
                Some(v) => v,
                None => continue,
            },
            Err(_) => error(&Value::Null, -32700, "Parse error"),
        };
        if let Ok(node) = node {
            node.redact(&mut response);
        }
        output.write_all(format!("{response}\n").as_bytes()).await?;
        output.flush().await?;
    }
    Ok(())
}
