use crate::{client::Node, config};
use anyhow::{Context, Result, ensure};
use popcorn_core::{
    CollectiveId, FitTier, MemberProfile, QuietHoursSchedule, SharingProfile, evaluate_fit,
};
use popcorn_pqc::{
    AdmissionPolicy, CollectiveGenesis, EncryptedKeyfile, GenesisBody, MemberRoot, QrCommitment,
    QrPurpose, RecoveryManifest, RecoverySecret, SignedMemberProfile, generate_bootstrap_secret,
};
use popcorn_runtime::{HardwareProfiler, ModelCatalogManager};
use popcorn_store::{CollectiveStore, DEFAULT_COLLECTIVE_DB_BUDGET_BYTES, NodeState};
use serde_json::json;
use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(clap::Args)]
pub struct Init {
    #[arg(long)]
    non_interactive: bool,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    node_alias: Option<String>,
    #[arg(long,value_parser=["auto","dedicated","manual"])]
    sharing_profile: Option<String>,
    /// JSON QuietHoursSchedule, e.g. '{"windows":[]}'
    #[arg(long)]
    quiet_hours: Option<String>,
    #[arg(long)]
    quota_gb: Option<u64>,
    #[arg(long,conflicts_with_all=["join_qr_stdin","join_file","pair_qr_stdin","pair_file"])]
    collective_name: Option<String>,
    #[arg(long, group = "qr")]
    join_qr_stdin: bool,
    #[arg(long, group = "qr")]
    join_file: Option<PathBuf>,
    #[arg(long, group = "qr")]
    pair_qr_stdin: bool,
    #[arg(long, group = "qr")]
    pair_file: Option<PathBuf>,
    #[arg(long)]
    link_harnesses: bool,
}

pub fn ask(label: &str, default: &str) -> Result<String> {
    eprint!("{label} [{default}] ");
    io::stderr().flush()?;
    let mut s = String::new();
    ensure!(io::stdin().read_line(&mut s)? > 0, "input closed");
    Ok(if s.trim().is_empty() {
        default.into()
    } else {
        s.trim().into()
    })
}

pub fn qr(file: Option<PathBuf>, purpose: QrPurpose) -> Result<String> {
    let mut bytes = Zeroizing::new(Vec::new());
    if let Some(path) = file {
        fs::File::open(path)?.take(257).read_to_end(&mut bytes)?;
    } else if io::stdin().is_terminal() {
        *bytes = rpassword::prompt_password("Paste QR token: ")?.into_bytes();
    } else {
        io::stdin().take(257).read_to_end(&mut bytes)?;
    }
    let qr = if bytes.len() == popcorn_pqc::QR_LEN {
        QrCommitment::decode(&bytes)?
    } else {
        QrCommitment::from_token(std::str::from_utf8(&bytes)?.trim())?
    };
    ensure!(qr.purpose == purpose, "incorrect QR purpose");
    ensure!(
        qr.expires_at_unix > chrono::Utc::now().timestamp() as u64,
        "expired QR"
    );
    Ok(qr.to_token())
}

fn create_identity(dir: &Path, name: &str, collective: Option<&str>) -> Result<CollectiveId> {
    let path = dir.join("identity.enc");
    ensure!(!path.try_exists()?, "identity already exists");
    let secret = RecoverySecret::generate()?;
    let id = CollectiveId(generate_bootstrap_secret()?);
    let root = secret.derive_collective_root(&id, 1);
    let member_id = root.public.member_id(&id);
    let mut genesis = CollectiveGenesis::new(GenesisBody {
        collective_id: id,
        admission_policy: AdmissionPolicy::AnyMember,
        founders: [(
            member_id,
            MemberRoot {
                generation: 1,
                public_key: root.public.clone(),
            },
        )]
        .into(),
    });
    genesis.vote(&root)?;
    genesis.verify()?;
    let manifest = RecoveryManifest {
        collective_id: id,
        generation: 1,
        pinned_genesis_digest: genesis.genesis_digest_sha384()?,
    };
    let password = Zeroizing::new(match std::env::var("POPCORN_KEYFILE_PASSWORD") {
        Ok(p) => p,
        Err(_) => {
            let key = hex::encode(generate_bootstrap_secret()?);
            config::save_new(&dir.join("keystore.key"), key.as_bytes())?;
            key
        }
    });
    let file = EncryptedKeyfile::seal(&secret, &[manifest], password.as_bytes())?;
    config::save_new(&path, &serde_json::to_vec(&file)?)?;
    eprintln!("Save these 24 recovery words privately. They will only be displayed once.");
    println!("{}", secret.to_mnemonic().as_str());
    io::stdout().flush()?;
    if collective.is_some() {
        let store = CollectiveStore::open(dir, id, DEFAULT_COLLECTIVE_DB_BUDGET_BYTES)?;
        let roster = store.pin_genesis(&genesis)?;
        let profile = MemberProfile {
            collective_id: id,
            member_id,
            display_name: name.into(),
            avatar_hash: None,
            node_labels: Default::default(),
            household_tag: None,
            external_links: vec![],
            revision: 1,
            updated_at_unix: chrono::Utc::now().timestamp(),
        };
        store.save_member_profile(&SignedMemberProfile::sign(profile, &root)?, &roster)?;
        config::save_new(&dir.join("genesis.json"), &serde_json::to_vec(&genesis)?)?;
    }
    Ok(id)
}

pub async fn run(args: Init, dir: &Path, url: &str) -> Result<()> {
    let url = crate::client::origin(url)?;
    let interactive = !args.non_interactive;
    ensure!(
        !interactive || io::stdin().is_terminal() || !(args.join_qr_stdin || args.pair_qr_stdin),
        "use --non-interactive when piping a QR token"
    );
    let prompt = |value: Option<String>, label: &str, default: &str| -> Result<String> {
        let answer = match value {
            Some(v) => v,
            None if interactive => ask(label, default)?,
            None => default.into(),
        };
        ensure!(!answer.trim().is_empty(), "{label} must be nonempty");
        Ok(answer)
    };
    let mut pair = args.pair_qr_stdin || args.pair_file.is_some();
    let mut join = args.join_qr_stdin || args.join_file.is_some();
    if interactive && !pair && !join && args.collective_name.is_none() {
        match ask("Create Member or pair Worker? (create/pair)", "create")?.as_str() {
            "pair" => pair = true,
            "create" => {}
            _ => anyhow::bail!("expected create or pair"),
        }
    }
    let name = if pair {
        None
    } else {
        Some(prompt(args.name, "Member display name", "Member")?)
    };
    let alias = prompt(args.node_alias, "Node alias", "my-node")?;
    let mut hardware = HardwareProfiler::profile();
    let profile: SharingProfile = serde_json::from_value(json!(prompt(
        args.sharing_profile,
        "Sharing Profile (auto/dedicated/manual)",
        "auto"
    )?))?;
    let schedule: QuietHoursSchedule = serde_json::from_str(&prompt(
        args.quiet_hours,
        "Quiet Hours JSON",
        r#"{"windows":[]}"#,
    )?)?;
    schedule.validate()?;
    for target in &mut hardware.targets {
        target.sharing_profile = profile
    }
    let selected = hardware
        .targets
        .iter()
        .find(|t| t.enabled)
        .or_else(|| hardware.targets.first())
        .context("no Compute Target")?;
    eprintln!(
        "{} • {} • {:?}",
        hardware.cpu_name, selected.label, selected.backend
    );
    if interactive && !pair && !join && args.collective_name.is_none() {
        match ask("Collective (create/join)", "create")?.as_str() {
            "join" => join = true,
            "create" => {}
            _ => anyhow::bail!("expected create or join"),
        }
    }
    let collective = if pair || join {
        None
    } else {
        Some(prompt(
            args.collective_name,
            "Collective name",
            "My Collective",
        )?)
    };
    let quota: u64 = prompt(
        args.quota_gb.map(|x| x.to_string()),
        "Storage quota in GB",
        "20",
    )?
    .parse()?;
    let bytes = quota
        .checked_mul(1_000_000_000)
        .context("quota too large")?;
    ensure!(i64::try_from(bytes).is_ok(), "quota too large");
    let path = dir.join("onboarding.json");
    ensure!(!path.try_exists()?, "already initialized");
    let has_identity = dir.join("identity.enc").try_exists()?;
    let online = pair || join || has_identity;
    let id = if online {
        let node = Node::new(&url, dir)?;
        let reply = if pair || join {
            let token = if pair {
                qr(args.pair_file, QrPurpose::WorkerPairing)?
            } else {
                qr(args.join_file, QrPurpose::InviteTicket)?
            };
            if join && !has_identity {
                create_identity(dir, name.as_deref().context("missing Member name")?, None)?;
            }
            let response = node
                .post("collectives/join", json!({"qr":token,"node_alias":alias}))
                .await;
            if pair {
                response.context("Worker pairing requires a Node that accepts Worker Pairing QR codes on /collectives/join")?
            } else {
                response?
            }
        } else {
            node.post("collectives", json!({"name":collective})).await?
        };
        reply
            .get("collective_id")
            .or_else(|| reply.get("id"))
            .context("missing Collective ID in enrollment response")?
            .clone()
    } else {
        let id = create_identity(
            dir,
            name.as_deref().context("missing Member name")?,
            collective.as_deref(),
        )?;
        let mut state = NodeState::open(dir)?;
        state.set_quiet_hours(&schedule)?;
        state.set_storage_quota(bytes)?;
        json!(id)
    };
    let mut recommendations = vec![];
    for model in ModelCatalogManager::bundled() {
        for target in &hardware.targets {
            let pool = hardware
                .pools
                .iter()
                .find(|p| p.pool_id == target.memory_pool_id)
                .context("missing memory pool")?;
            let fit = match evaluate_fit(&model, pool, target, 1).tier {
                _ if model.size_bytes > bytes => "Won't Fit",
                FitTier::GreatFit => "Great Fit",
                FitTier::TightFit { .. } => "Tight Fit",
                FitTier::WontFit => "Won't Fit",
            };
            eprintln!("{} • {} • {fit}", target.label, model.name);
            recommendations.push(json!({"target":target.id,"model":model.id,"fit":fit}));
        }
    }
    let summary = json!({
        "display_name":name, "node_alias":alias, "sharing_profile":profile,
        "quiet_hours":schedule, "hardware":hardware, "backend":selected.backend,
        "collective_name":collective, "collective_id":id, "quota_bytes":bytes,
        "recommendations":recommendations
    });
    config::save_new(&path, &serde_json::to_vec_pretty(&summary)?)?;
    // Save enrollment first. A settings failure must never cause a QR to be redeemed twice.
    if online {
        let node = Node::new(&url, dir)?;
        node.post("control/quiet-hours", json!(schedule))
            .await
            .context("enrolled, failed to apply Quiet Hours")?;
        node.post("control/quota", json!({"bytes":bytes}))
            .await
            .context("enrolled, failed to set quota")?;
        for target in &hardware.targets {
            node.post(
                "control/profile",
                json!({"target_id":target.id,"profile":profile}),
            )
            .await
            .context("enrolled, failed to set profile")?;
        }
    }
    if args.link_harnesses
        || interactive && ask("Link detected Harnesses? (yes/no)", "no")? == "yes"
    {
        config::link(&dir.canonicalize()?, &url, interactive)?;
    }
    Ok(())
}
