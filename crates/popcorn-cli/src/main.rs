mod client;
mod config;
mod init;
mod manifest;
mod mcp;
mod opencode;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use client::{Node, segment};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Read},
    path::PathBuf,
};

#[derive(Parser)]
#[command(
    version,
    about = "Manage a Popcorn Node and call explicit endpoint bindings"
)]
struct Cli {
    #[arg(long, global = true, env = "POPCORN_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true, default_value = "http://127.0.0.1:7410")]
    node_url: String,
    /// Emit compact machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Create a Member or enroll with a private QR
    Init(init::Init),
    Hardware,
    Status,
    Usage,
    Availability {
        #[arg(long)]
        horizon_s: Option<u64>,
        #[arg(long)]
        collective: Option<String>,
        #[arg(long)]
        model: Option<String>,
    },
    Endpoint {
        #[arg(long)]
        id: Option<String>,
    },
    Chat {
        #[arg(long)]
        endpoint: String,
        #[arg(long, conflicts_with = "stdin")]
        prompt: Option<String>,
        #[arg(long)]
        stdin: bool,
        #[arg(long)]
        stream: bool,
        #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
        max_tokens: Option<u32>,
    },
    Bind {
        #[arg(long)]
        port: u16,
        binding_id: String,
    },
    #[command(subcommand)]
    Opencode(opencode::OpenCode),
    /// Serve three MCP tools over JSON-RPC stdio
    Mcp,
    #[command(subcommand)]
    Collective(Collective),
    #[command(subcommand)]
    Control(Control),
    #[command(subcommand)]
    Model(Model),
    #[command(subcommand)]
    Request(Request),
    #[command(subcommand)]
    Manifest(manifest::Manifest),
}
#[derive(Subcommand)]
enum Collective {
    Create {
        #[arg(long)]
        name: String,
    },
    List,
    Invite {
        id: String,
    },
    /// Read a binary or base64url Invite Ticket from stdin or a file
    Join {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Connect {
        id: String,
        #[arg(long)]
        peer: String,
    },
    Block {
        id: String,
        #[arg(long)]
        member_id: String,
    },
}
#[derive(Subcommand)]
enum Control {
    StopNow,
    Pause {
        #[arg(long)]
        seconds: u64,
    },
    Resume,
    QuietHours {
        #[arg(long)]
        schedule: String,
    },
    Quota {
        #[arg(long)]
        gb: u64,
    },
    Profile {
        #[arg(long)]
        target_id: String,
        #[arg(long)]
        profile: String,
    },
    Policy {
        #[arg(long)]
        target_id: String,
        #[arg(long)]
        policy: String,
    },
}
#[derive(Subcommand)]
enum Model {
    Catalog,
    Search {
        query: String,
    },
    Install {
        model_id: String,
        #[arg(long)]
        target_id: Option<String>,
    },
    ImportLocal {
        path: PathBuf,
        #[arg(long)]
        target_id: Option<String>,
    },
}
#[derive(Subcommand)]
enum Request {
    Create {
        #[arg(long)]
        collective: String,
        /// JSON file containing ranked Model Descriptors
        #[arg(long)]
        candidates: PathBuf,
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=5))]
        desired_node_count: u8,
    },
    List,
    Accept {
        id: String,
        /// Select one candidate by pinned SHA-256. Omit to use the Node's best fit.
        #[arg(long)]
        sha256: Option<String>,
    },
}

async fn collective(node: &Node, cmd: Collective) -> Result<Value> {
    match cmd {
        Collective::Create { name } => node.post("collectives", json!({"name":name})).await,
        Collective::List => node.get("collectives", &json!({})).await,
        Collective::Invite { id } => {
            node.post(&format!("collectives/{}/invite", segment(&id)?), json!({}))
                .await
        }
        Collective::Join { file } => {
            let token = init::qr(file, popcorn_pqc::QrPurpose::InviteTicket)?;
            node.post("collectives/join", json!({"qr":token})).await
        }
        Collective::Connect { id, peer } => {
            node.post(
                &format!("collectives/{}/peers", segment(&id)?),
                json!({"peer":peer}),
            )
            .await
        }
        Collective::Block { id, member_id } => {
            node.post(
                &format!("collectives/{}/block", segment(&id)?),
                json!({"member_id":member_id}),
            )
            .await
        }
    }
}
async fn control(node: &Node, cmd: Control) -> Result<Value> {
    let (action, body) = match cmd {
        Control::StopNow => ("stop-now", json!({})),
        Control::Resume => ("resume", json!({})),
        Control::Pause { seconds } => ("pause", json!({ "seconds":seconds })),
        Control::Quota { gb } => (
            "quota",
            json!({"bytes":gb.checked_mul(1_000_000_000).context("quota too large")?}),
        ),
        Control::QuietHours { schedule } => {
            let hours: popcorn_core::QuietHoursSchedule = serde_json::from_str(&schedule)?;
            hours.validate()?;
            ("quiet-hours", json!(hours))
        }
        Control::Profile { target_id, profile } => {
            ("profile", json!({"target_id":target_id,"profile":profile}))
        }
        Control::Policy { target_id, policy } => (
            "policy",
            json!({"target_id":target_id,"policy":serde_json::from_str::<Value>(&policy)?}),
        ),
    };
    node.post(&format!("control/{action}"), body).await
}
async fn online(node: Node, cmd: Command, machine: bool) -> Result<Option<Value>> {
    let value = match cmd {
        Command::Status => node.get("status", &json!({})).await?,
        Command::Usage => node.get("usage", &json!({})).await?,
        Command::Availability {
            horizon_s,
            collective,
            model,
        } => {
            let mut query = json!({"horizon_s":horizon_s,"collective":collective,"model":model});
            query.as_object_mut().unwrap().retain(|_, v| !v.is_null());
            node.get("availability", &query).await?
        }
        Command::Endpoint { id: Some(id) } => node.endpoint(&id).await?,
        Command::Endpoint { id: None } => node.get("endpoints", &json!({})).await?,
        Command::Chat {
            endpoint,
            prompt,
            stream,
            max_tokens,
            ..
        } => {
            let prompt = match prompt {
                Some(text) => text,
                None => {
                    let mut s = String::new();
                    io::stdin().read_to_string(&mut s)?;
                    s
                }
            };
            ensure!(!prompt.is_empty(), "empty prompt");
            let mut body = json!({"messages":[{"role":"user","content":prompt}]});
            if let Some(n) = max_tokens {
                body["max_tokens"] = json!(n)
            }
            let live = stream && !machine && io::stdout().is_terminal();
            let result = node.chat(&endpoint, body, stream, live).await?;
            if live {
                eprintln!();
                if result["status"] == "completed" {
                    return Ok(None);
                }
            }
            if !machine && result["status"] == "completed" {
                println!("{}", result["text"].as_str().unwrap_or_default());
                return Ok(None);
            }
            result
        }
        Command::Bind { port, binding_id } => {
            node.post(
                "bind",
                json!({"binding_id":segment(&binding_id)?,"port":port}),
            )
            .await?
        }
        Command::Collective(cmd) => collective(&node, cmd).await?,
        Command::Control(cmd) => control(&node, cmd).await?,
        Command::Model(cmd) => match cmd {
            Model::Catalog => node.get("models", &json!({})).await?,
            Model::Search { query } => node.get("models", &json!({"query":query})).await?,
            Model::Install {
                model_id,
                target_id,
            } => {
                node.post(
                    "models/install",
                    json!({"model_id":model_id,"target_id":target_id}),
                )
                .await?
            }
            Model::ImportLocal { path, target_id } => {
                node.post(
                    "models/import-local",
                    json!({"path":path.canonicalize()?,"target_id":target_id}),
                )
                .await?
            }
        },
        Command::Request(cmd) => match cmd {
            Request::List => {
                let mut result = node.get("requests", &json!({})).await?;
                if result.get("requests").is_some() {
                    result["requests"].take()
                } else {
                    result
                }
            }
            Request::Create {
                collective,
                candidates,
                desired_node_count,
            } => {
                let ranked: Vec<popcorn_core::ModelDescriptor> =
                    serde_json::from_slice(&std::fs::read(candidates)?)?;
                ensure!((1..=10).contains(&ranked.len()), "expected 1–10 candidates");
                node.post(
                    "requests",
                    json!({
                        "collective_id":collective,"candidates":ranked,
                        "desired_node_count":desired_node_count
                    }),
                )
                .await?
            }
            Request::Accept { id, sha256 } => {
                node.post(
                    &format!("requests/{}/accept", segment(&id)?),
                    json!({"sha256":sha256}),
                )
                .await?
            }
        },
        _ => unreachable!("offline command"),
    };
    Ok(Some(value))
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = cli
        .data_dir
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("popcorn")));
    let dir = data_dir
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new("./popcorn"));
    let value = match cli.command {
        Command::Opencode(cmd) => {
            let token_path = data_dir.as_ref().map(|dir| dir.join("local_token"));
            return opencode::run(&Node::new(&cli.node_url, dir)?, cmd, token_path.as_deref())
                .await;
        }
        Command::Mcp => return mcp::serve(&cli.node_url, dir).await,
        Command::Manifest(cmd) => return manifest::run(cmd),
        Command::Hardware => Some(json!(popcorn_runtime::HardwareProfiler::profile())),
        Command::Init(args) => return init::run(args, dir, &cli.node_url).await,
        cmd => online(Node::new(&cli.node_url, dir)?, cmd, cli.json).await?,
    };
    if let Some(v) = value {
        if cli.json {
            println!("{v}")
        } else {
            println!("{}", serde_json::to_string_pretty(&v)?)
        }
    }
    Ok(())
}

#[test]
fn clap_contract() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
    assert!(Cli::try_parse_from(["popcorn", "collective", "join", "secret"]).is_err());
}
