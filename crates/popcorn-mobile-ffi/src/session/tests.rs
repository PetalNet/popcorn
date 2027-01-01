use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use iroh::{EndpointAddr, SecretKey};
use net::{
    BootstrapEvidence, BootstrapIssuer, POPCORN_BOOTSTRAP_ALPN, POPCORN_PQ_ALPN, PqcEndpointConfig,
};
use popcorn_core::CollectiveId;

fn command(action: Action) -> Command {
    Command {
        action,
        value: match action {
            Action::UpdateQuietHours => "22:00 – 06:00",
            _ => "request-1",
        }
        .into(),
        collective: CollectiveId([1; 32]).to_string(),
        sha256: "ac".repeat(32),
        count: 1,
        override_claim: false,
        biometric_proof_token: vec![],
    }
}

#[test]
fn qr_classification_is_exact() -> Result<()> {
    for (purpose, expected) in [
        (QrPurpose::InviteTicket, QrClassification::InviteTicket),
        (QrPurpose::WorkerPairing, QrClassification::WorkerPairing),
        (
            QrPurpose::MobileAdminRemote,
            QrClassification::MobileAdminRemote,
        ),
    ] {
        let q = QrCommitment {
            purpose,
            genesis_commitment: [1; 32],
            bootstrap_endpoint_id: [2; 32],
            object_commitment: [3; 32],
            bootstrap_secret: [255; 32],
            expires_at_unix: 1,
            contact_hint: ContactHint::None,
        };
        for input in [
            q.to_token(),
            STANDARD.encode(q.encode()),
            q.encode().map(char::from).iter().collect(),
        ] {
            assert_eq!(decode_and_classify_qr(input)?, expected);
        }
        let mut bytes = q.encode();
        bytes[3] = 0x40;
        assert!(decode_and_classify_qr(STANDARD.encode(bytes)).is_err());
    }
    assert!(decode_and_classify_qr("A".repeat(146)).is_err());
    Ok(())
}

#[tokio::test]
async fn offline_stop_always_rejected() {
    let error = execute_remote_command("node".into(), command(Action::StopNow), false, 0)
        .await
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "cannot queue Stop Now for offline Node");
}

#[test]
fn aggregate_lru_and_replacement() -> Result<()> {
    let mut cache = MobileThinCache::default();
    cache.put("a".into(), vec![0; 8])?;
    cache.put("b".into(), vec![0; 8])?;
    cache.get("a").unwrap();
    cache.put("c".into(), vec![0; BUDGET - 8])?;
    assert!(cache.get("b").is_none());
    assert_eq!(cache.used, 16777216);
    assert!(cache.put("c".into(), vec![0; BUDGET + 1]).is_err());
    assert_eq!(cache.used, BUDGET);
    cache.put("c".into(), vec![0; 2])?;
    assert_eq!(cache.used, 10);
    Ok(())
}

#[test]
fn webhook_and_schedule_validation() {
    for url in [
        "http://example.com",
        "https://",
        "https://u:p@example.com",
        "https://a/#fragment",
        "https:///bad",
        "https://a:99999",
    ] {
        assert!(validate_webhook(url).is_err(), "{url}");
    }
    assert!(validate_webhook("https://ntfy.example.org/topic").is_ok());
    let mut cmd = command(Action::UpdateQuietHours);
    cmd.value = "23:60 – 12:00".into();
    assert!(remote(&cmd).is_err());
    assert!(matches!(
        remote(&command(Action::Pause2h)),
        Ok(Remote::PauseFor { seconds: 7200 })
    ));
}

#[test]
fn pairing_commands_persistence_and_governance() -> Result<()> {
    // ML-DSA records and both sides of the protocol are live in this future.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(scenario())
        })?
        .join()
        .unwrap()
}

async fn scenario() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mobile = MobileSessionManager::open(
        "StrongBox/popcorn-v1".into(),
        dir.path().into(),
        vec![8; 32],
    )
    .await?;
    let server = net::bind_pqc_endpoint(PqcEndpointConfig {
        secret_key: SecretKey::generate(),
        relay_mode: iroh::RelayMode::Disabled,
        enable_mdns_lan: false,
        alpns: vec![POPCORN_BOOTSTRAP_ALPN.to_vec(), POPCORN_PQ_ALPN.to_vec()],
    })
    .await?;
    let port = server
        .bound_sockets()
        .iter()
        .find(|s| s.is_ipv4())
        .unwrap()
        .port();
    let addr = EndpointAddr::new(server.id()).with_ip_addr(([127, 0, 0, 1], port).into());
    let id = CollectiveId([1; 32]);
    let recovery = RecoverySecret::generate()?;
    let root = recovery.derive_collective_root(&id, 1);
    let other = MlDsa65KeyPair::generate()?;
    let mut genesis = CollectiveGenesis::new(GenesisBody {
        collective_id: id,
        admission_policy: AdmissionPolicy::AnyMember,
        founders: [&root, &other]
            .into_iter()
            .map(|k| {
                (
                    k.public.member_id(&id),
                    MemberRoot {
                        generation: 1,
                        public_key: k.public.clone(),
                    },
                )
            })
            .collect(),
    });
    genesis.vote(&root)?;
    genesis.vote(&other)?;
    let roster = genesis.initial_roster()?;
    let issuer = roster.issuer(root.public.member_id(&id))?;
    let time = now();
    let delegate = |key: &MlDsa65PublicKey, scope, endpoint: iroh::EndpointId| {
        NodeDelegation::sign(
            DelegationBody {
                issuer: issuer.clone(),
                scope,
                node_ml_dsa_pk: key.clone(),
                node_id: key.node_id(&id),
                node_alias: "test".into(),
                lan_endpoint_id: *endpoint.as_bytes(),
                wan_endpoint_id: None,
                serial: 9,
                stream_epoch: 1,
                issued_at_unix: time,
                expires_at_unix: time + MAX_DELEGATION_SECS,
                allowed_targets: vec![],
            },
            &root,
        )
    };
    let bootstrap = MlDsa65KeyPair::generate()?;
    let worker = MlDsa65KeyPair::generate()?;
    let worker_delegation = delegate(&worker.public, DelegationScope::Worker, server.id())?;
    let target = worker_delegation.body.node_id;
    let mut lease = RosterLease::new(LeaseBody {
        collective_id: id,
        roster_revision: 0,
        roster_digest: roster.digest()?,
        revocation_set_digest: net::revocation_set_digest(&[])?,
        lease_seq: 1,
        issued_at_unix: time,
        expires_at_unix: time + 3600,
    });
    lease.vote(&root)?;
    lease.vote(&other)?;
    let secret = generate_bootstrap_secret()?;
    let sealed = SignedPairingOffer::sign(
        PairingOffer {
            issuer: issuer.clone(),
            admin_device_id: bootstrap.public.node_id(&id),
            bootstrap_endpoint_id: *server.id().as_bytes(),
            nonce: generate_bootstrap_secret()?,
            bootstrap_secret_commitment: bootstrap_secret_commitment(&secret),
            scope: DelegationScope::AdminRemote,
            issued_at_unix: time,
            expires_at_unix: time + 120,
        },
        &root,
    )?
    .sealed_bytes()?;
    let qr = QrCommitment {
        purpose: QrPurpose::MobileAdminRemote,
        genesis_commitment: genesis.genesis_commitment_sha256()?,
        bootstrap_endpoint_id: *server.id().as_bytes(),
        object_commitment: object_commitment(&sealed),
        bootstrap_secret: secret,
        expires_at_unix: (time + 120) as u64,
        contact_hint: ContactHint::IPv4Port([127, 0, 0, 1], port),
    };
    let authority = BootstrapIssuer::new(
        &qr,
        BootstrapEvidence {
            sealed,
            genesis: genesis.clone(),
            transitions: vec![],
            delegation: delegate(
                &bootstrap.public,
                DelegationScope::BootstrapIssuer,
                server.id(),
            )?,
            revocations: vec![],
        },
        bootstrap,
        dir.path(),
    )?;
    let phone = mobile.endpoint.id();
    let (paired, issued) = tokio::join!(mobile.pair(qr, "StrongBox/popcorn-v1", ""), async {
        let conn = server.accept().await.unwrap().await?;
        let pk = net::serve_bootstrap_stream(&conn, &authority, |_| true).await?;
        let grant = Grant {
            admin: delegate(&pk, DelegationScope::AdminRemote, phone)?,
            lease: lease.clone(),
            home: vec![(worker_delegation.clone(), addr)],
            read_only_peers: vec![],
        };
        let (mut tx, _) = conn.open_bi().await?;
        tx.write_all(&to_canonical_cbor(&grant)?).await?;
        tx.finish()?;
        Ok::<_, anyhow::Error>(conn)
    });
    let _conn = issued?;
    paired?;
    let ctx = PeerAuthContext {
        collective_id: id,
        node_id: target,
        endpoint_id: server.id(),
        key: worker,
        delegation: worker_delegation,
        roster: roster.clone(),
        lease,
        revocations: vec![],
        blocked_nodes: Default::default(),
        blocked_members: Default::default(),
        is_own_node_check: true,
    };
    let node = target.to_string();
    let (sent, received) = tokio::join!(
        mobile.execute(&node, command(Action::Pause2h), true, now()),
        async {
            let conn = server.accept().await.unwrap().await?;
            let _auth = net::authenticate_peer(conn.clone(), &ctx).await?;
            let (mut tx, mut rx) = conn.accept_bi().await?;
            let raw = rx.read_to_end(4096).await?;
            assert!(matches!(
                decode_record::<std::collections::BTreeMap<String, Remote>>(&raw[4..])?
                    .remove("Admin")
                    .unwrap(),
                Remote::PauseFor { seconds: 7200 }
            ));
            let response = to_canonical_cbor(&r#"{"ok":true}"#)?;
            tx.write_all(&(response.len() as u32).to_be_bytes()).await?;
            tx.write_all(&response).await?;
            tx.finish()?;
            Ok::<_, anyhow::Error>(conn)
        }
    );
    let _conn = received?;
    assert!(!sent?.pending);
    for action in [Action::StopNow, Action::Pause2h, Action::Resume] {
        assert!(
            mobile
                .execute(&node, command(action), false, time)
                .await
                .is_err()
        );
    }
    for action in [Action::UpdateQuietHours, Action::AcceptModelRequest] {
        assert!(
            mobile
                .execute(&node, command(action), false, time)
                .await?
                .pending
        );
    }
    let (persisted, sig): (State, MlDsa65Signature) = decode_record(&fs::read(&mobile.path)?)?;
    mobile
        .key()
        .public
        .verify(&to_canonical_cbor(&persisted)?, STORAGE_DOMAIN, &sig)?;
    assert_eq!(persisted.pending.len(), 2);
    for p in &persisted.pending {
        assert!(p.live(time + 899));
        assert!(!p.live(time + 900));
        assert_eq!(
            p.intent
                .verify(&ctx, &persisted.grant.admin, time + 899)?
                .ttl,
            900
        );
        assert!(
            p.intent
                .verify(&ctx, &persisted.grant.admin, time + 900)
                .is_err()
        );
    }
    let phrase = recovery.to_mnemonic();
    assert!(mobile.promote(&[], &phrase).is_err());
    assert!(mobile.promote(&[7; 32], "invalid").is_err());
    assert!(
        mobile
            .promote(&[7; 32], &RecoverySecret::generate()?.to_mnemonic())
            .is_err()
    );
    assert!(persisted.authorize(&[7; 32]).is_err());
    mobile.promote(&[7; 32], &phrase)?;
    let state = mobile.state.as_ref().unwrap();
    assert!(state.authorize(&[]).is_err());
    assert!(state.authorize(&[6; 32]).is_err());
    for action in [
        Action::VoteRosterRemoval,
        Action::IssueInviteTicket,
        Action::RevokeNodeDelegation,
    ] {
        let mut cmd = command(action);
        cmd.biometric_proof_token = vec![7; 32];
        cmd.value = other.public.member_id(&id).to_string();
        let (bytes, ticket) = state.sign_admin(&cmd, now())?;
        match action {
            Action::IssueInviteTicket => {
                ticket
                    .unwrap()
                    .verify_object(&genesis, &roster, &bytes, now())?
            }
            Action::RevokeNodeDelegation => {
                decode_record::<NodeDelegationRevocation>(&bytes)?.verify(&roster)?
            }
            _ => {
                let mut vote = decode_record::<RosterTransition>(&bytes)?;
                vote.vote(&other)?;
                vote.verify(&roster)?;
            }
        }
    }
    Ok(())
}
