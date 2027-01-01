use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey,
    endpoint::{Connection, presets},
};
use popcorn_core::*;
use popcorn_net::*;
use popcorn_pqc::*;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

const ID: CollectiveId = CollectiveId([7; 32]);
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
struct Group {
    genesis: CollectiveGenesis,
    roots: [MlDsa65KeyPair; 2],
    roster: Roster,
}
impl Group {
    fn new() -> Self {
        let roots = [
            MlDsa65KeyPair::generate().unwrap(),
            MlDsa65KeyPair::generate().unwrap(),
        ];
        let founders = roots
            .iter()
            .map(|k| {
                (
                    k.public.member_id(&ID),
                    MemberRoot {
                        generation: 1,
                        public_key: k.public.clone(),
                    },
                )
            })
            .collect();
        let mut genesis = CollectiveGenesis::new(GenesisBody {
            collective_id: ID,
            founders,
            admission_policy: AdmissionPolicy::AnyMember,
        });
        for root in &roots {
            genesis.vote(root).unwrap()
        }
        let roster = genesis.initial_roster().unwrap();
        Self {
            genesis,
            roots,
            roster,
        }
    }
    fn lease(&self, expiry: i64) -> RosterLease {
        let mut lease = RosterLease::new(LeaseBody {
            collective_id: ID,
            roster_revision: 0,
            roster_digest: self.roster.digest().unwrap(),
            revocation_set_digest: revocation_set_digest(&[]).unwrap(),
            lease_seq: 1,
            issued_at_unix: now() - 120,
            expires_at_unix: expiry,
        });
        for root in &self.roots {
            lease.vote(root).unwrap()
        }
        lease
    }
    fn node(
        &self,
        endpoint_id: EndpointId,
        index: usize,
        scope: DelegationScope,
    ) -> PeerAuthContext {
        let key = MlDsa65KeyPair::generate().unwrap();
        let node_id = key.public.node_id(&ID);
        let root = &self.roots[index];
        let delegation = NodeDelegation::sign(
            DelegationBody {
                issuer: self.roster.issuer(root.public.member_id(&ID)).unwrap(),
                scope,
                node_ml_dsa_pk: key.public.clone(),
                node_id,
                node_alias: "test".into(),
                lan_endpoint_id: *endpoint_id.as_bytes(),
                wan_endpoint_id: None,
                serial: 1,
                stream_epoch: 1,
                issued_at_unix: now() - 10,
                expires_at_unix: now() + 3600,
                allowed_targets: vec![],
            },
            root,
        )
        .unwrap();
        PeerAuthContext {
            collective_id: ID,
            node_id,
            endpoint_id,
            key,
            delegation,
            roster: self.roster.clone(),
            lease: self.lease(now() + 300),
            revocations: vec![],
            blocked_nodes: Default::default(),
            blocked_members: Default::default(),
            is_own_node_check: true,
        }
    }
}
async fn endpoint() -> Endpoint {
    bind_pqc_endpoint(PqcEndpointConfig {
        secret_key: SecretKey::generate(),
        relay_mode: RelayMode::Disabled,
        enable_mdns_lan: false,
        alpns: vec![POPCORN_PQ_ALPN.to_vec(), POPCORN_BOOTSTRAP_ALPN.to_vec()],
    })
    .await
    .unwrap()
}
fn localhost(ep: &Endpoint) -> EndpointAddr {
    let port = ep
        .bound_sockets()
        .iter()
        .find(|s| s.is_ipv4())
        .unwrap()
        .port();
    EndpointAddr::new(ep.id()).with_ip_addr(([127, 0, 0, 1], port).into())
}
async fn connect(a: &Endpoint, b: &Endpoint, alpn: &[u8]) -> (Connection, Connection) {
    timeout(Duration::from_secs(10), async {
        let (x, y) = tokio::join!(a.connect(localhost(b), alpn), async {
            b.accept().await.unwrap().await
        });
        (x.unwrap(), y.unwrap())
    })
    .await
    .unwrap()
}
async fn sessions(
    a: &Endpoint,
    b: &Endpoint,
    x: &PeerAuthContext,
    y: &PeerAuthContext,
) -> (
    NetResult<AuthenticatedSession>,
    NetResult<AuthenticatedSession>,
) {
    let (c, d) = connect(a, b, POPCORN_PQ_ALPN).await;
    verify_pqc_handshake(&c, POPCORN_PQ_ALPN).unwrap();
    verify_pqc_handshake(&d, POPCORN_PQ_ALPN).unwrap();
    assert!(verify_pqc_handshake(&d, POPCORN_BOOTSTRAP_ALPN).is_err());
    tokio::join!(authenticate_peer(c, x), authenticate_peer(d, y))
}

#[tokio::test]
async fn mutual_auth_and_inference() -> NetResult<()> {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let x = g.node(a.id(), 0, DelegationScope::Worker);
    let mut y = g.node(b.id(), 1, DelegationScope::Worker);
    let (client, server) = sessions(&a, &b, &x, &y).await;
    let (client, server) = (client?, server?);
    assert_eq!(client.peer_node_id, y.node_id);
    assert_eq!(
        server.peer_member_id,
        x.delegation.body.issuer.issuer_member_id
    );
    assert!(client.is_expired(x.lease.body.expires_at_unix));
    let mut request = client.open_rpc().await?;
    request
        .send(&InferenceRequest {
            request_id: RequestId::generate(),
            binding_id: BindingId::generate(),
            workload_kind: WorkloadKind::ChatCompletions,
            payload_json_bytes: b"{}".to_vec(),
            stream: true,
        })
        .await?;
    let mut response = server.accept_rpc().await?;
    let input: InferenceRequest = response.receive().await?;
    assert_eq!(input.payload_json_bytes, b"{}");
    response.send(&InferenceFrame::KeepAlive).await?;
    response
        .send(&InferenceFrame::Chunk(vec![0, 255, 12]))
        .await?;
    response
        .send(&InferenceFrame::Completed {
            input_tokens: 3,
            output_tokens: 5,
            compute_seconds: 0.5,
        })
        .await?;
    assert!(matches!(
        request.receive().await?,
        InferenceFrame::KeepAlive
    ));
    assert!(matches!(request.receive().await?,InferenceFrame::Chunk(v) if v==[0,255,12]));
    assert!(matches!(
        request.receive().await?,
        InferenceFrame::Completed {
            output_tokens: 5,
            ..
        }
    ));
    y.blocked_nodes.insert(x.node_id);
    assert!(server.revalidate(&y).is_err());
    Ok(())
}

#[tokio::test]
async fn classical_only_rejected() {
    let b = endpoint().await;
    let a = Endpoint::builder(presets::Minimal)
        .crypto_provider(Arc::new(CryptoProvider {
            kx_groups: vec![aws_lc_rs::kx_group::X25519],
            ..aws_lc_rs::default_provider()
        }))
        .relay_mode(RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    let (outgoing, incoming) = timeout(Duration::from_secs(10), async {
        tokio::join!(a.connect(localhost(&b), POPCORN_PQ_ALPN), async {
            b.accept().await.unwrap().await
        })
    })
    .await
    .unwrap();
    let err = incoming.unwrap_err();
    assert!(outgoing.is_err());
    assert!(format!("{err:?}").contains("NoKxGroupsInCommon"), "{err:?}");
}

#[tokio::test]
async fn stream_zero_rejects_blocks_expired_leases_and_revocation() {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let mut x = g.node(a.id(), 0, DelegationScope::Worker);
    let mut y = g.node(b.id(), 1, DelegationScope::Worker);
    y.blocked_nodes.insert(x.node_id);
    let (s, t) = sessions(&a, &b, &x, &y).await;
    assert!(s.is_err() && matches!(t, Err(NetError::Unauthorized)));
    y.blocked_nodes.clear();
    y.lease = g.lease(now() - 1);
    let (s, t) = sessions(&a, &b, &x, &y).await;
    assert!(s.is_err() && matches!(t, Err(NetError::Pqc(PqcError::Time))));
    let mut own = g.node(b.id(), 0, DelegationScope::Worker);
    own.lease = y.lease.clone();
    x.lease = y.lease;
    let (s, t) = sessions(&a, &b, &x, &own).await;
    assert!(s.unwrap().is_own_node() && t.unwrap().is_own_node());
    own.revocations.push(
        NodeDelegationRevocation::sign(
            RevocationBody {
                issuer: x.delegation.body.issuer.clone(),
                serial: 1,
                node_id: x.node_id,
                effective_revision: 0,
                accepted_through_seq: None,
            },
            &g.roots[0],
        )
        .unwrap(),
    );
    let (s, t) = sessions(&a, &b, &x, &own).await;
    assert!(s.is_err() && matches!(t, Err(NetError::Pqc(PqcError::Revoked))));
}

async fn redeem(
    a: &Endpoint,
    b: &Endpoint,
    issuer: &BootstrapIssuer,
    qr: &[u8],
    joining: &MlDsa65KeyPair,
    approve: bool,
) -> (NetResult<BootstrapEvidence>, NetResult<MlDsa65PublicKey>) {
    let (c, d) = connect(a, b, POPCORN_BOOTSTRAP_ALPN).await;
    tokio::join!(
        redeem_bootstrap_qr(&c, a.id(), qr, joining),
        serve_bootstrap_stream(&d, issuer, |pk| {
            assert_eq!(issuer.state().unwrap(), RedemptionState::Pending);
            approve && pk == &joining.public
        })
    )
}
#[tokio::test]
async fn bootstrap_invite_and_pairing() -> NetResult<()> {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let joining = MlDsa65KeyPair::generate()?;
    let dir = tempfile::tempdir()?;
    for (purpose, approve) in [
        (QrPurpose::InviteTicket, true),
        (QrPurpose::WorkerPairing, true),
        (QrPurpose::MobileAdminRemote, true),
        (QrPurpose::InviteTicket, false),
    ] {
        let node = g.node(b.id(), 0, DelegationScope::BootstrapIssuer);
        let bootstrap_endpoint_id = *b.id().as_bytes();
        let secret = generate_bootstrap_secret()?;
        let issuer = node.delegation.body.issuer.clone();
        let (sealed, expires) = if purpose == QrPurpose::InviteTicket {
            let mut body =
                InviteTicket::new(issuer, node.node_id, bootstrap_endpoint_id, &secret, now())?;
            body.intended_member_pk_hash = Some(sha256_bytes(&joining.public.0));
            let ticket = SignedInviteTicket::sign(body, &g.roots[0])?;
            (ticket.sealed_bytes()?, ticket.body.expires_at_unix)
        } else {
            let offer = SignedPairingOffer::sign(
                PairingOffer {
                    issuer,
                    admin_device_id: node.node_id,
                    bootstrap_endpoint_id,
                    nonce: generate_bootstrap_secret()?,
                    bootstrap_secret_commitment: bootstrap_secret_commitment(&secret),
                    scope: if purpose == QrPurpose::WorkerPairing {
                        DelegationScope::Worker
                    } else {
                        DelegationScope::AdminRemote
                    },
                    issued_at_unix: now(),
                    expires_at_unix: now() + 120,
                },
                &g.roots[0],
            )?;
            (offer.sealed_bytes()?, offer.body.expires_at_unix)
        };
        let qr = QrCommitment {
            purpose,
            genesis_commitment: g.genesis.genesis_commitment_sha256()?,
            bootstrap_endpoint_id,
            object_commitment: object_commitment(&sealed),
            bootstrap_secret: secret,
            expires_at_unix: expires as u64,
            contact_hint: ContactHint::None,
        };
        let bytes = qr.encode();
        assert_eq!(bytes.len(), 146);
        let issuer = BootstrapIssuer::new(
            &qr,
            BootstrapEvidence {
                sealed: sealed.clone(),
                genesis: g.genesis.clone(),
                transitions: vec![],
                delegation: node.delegation,
                revocations: vec![],
            },
            node.key,
            dir.path(),
        )?;
        let mut bad = bytes;
        bad[100] ^= 1;
        let (client, server) = redeem(&a, &b, &issuer, &bad, &joining, true).await;
        assert!(client.is_err() && matches!(server, Err(NetError::Unauthorized)));
        assert_eq!(issuer.state()?, RedemptionState::Issued);
        let (client, server) = redeem(&a, &b, &issuer, &bytes, &joining, approve).await;
        if approve {
            assert_eq!(server?, joining.public);
            assert_eq!(client?.sealed, sealed);
            assert_eq!(issuer.state()?, RedemptionState::Redeemed);
        } else {
            assert!(client.is_err() && matches!(server, Err(NetError::Unauthorized)));
            assert_eq!(issuer.state()?, RedemptionState::Cancelled);
        }
        let (client, server) = redeem(&a, &b, &issuer, &bytes, &joining, true).await;
        assert!(client.is_err() && matches!(server, Err(NetError::Consumed)));
    }
    Ok(())
}

#[tokio::test]
async fn household_weight_file() -> NetResult<()> {
    let a = bind_household_lan_endpoint(SecretKey::generate()).await?;
    let b = bind_household_lan_endpoint(SecretKey::generate()).await?;
    assert!(a.addr().relay_urls().next().is_none() && b.addr().relay_urls().next().is_none());
    let port = b
        .bound_sockets()
        .iter()
        .find(|s| s.is_ipv4())
        .unwrap()
        .port();
    let addr = EndpointAddr::new(b.addr().id).with_ip_addr(([127, 0, 0, 1], port).into());
    let g = Group::new();
    let x = g.node(a.addr().id, 0, DelegationScope::Worker);
    let y = g.node(b.addr().id, 0, DelegationScope::Worker);
    let (client, server) = tokio::join!(a.connect(addr, &x), b.accept(&y));
    let (client, server) = (client?, server?);
    let mut data = vec![0x56; 2 * WEIGHT_CHUNK + 17];
    let model = ModelDescriptor {
        id: "test".into(),
        name: "test".into(),
        family: "test".into(),
        quantization: "q4".into(),
        revision: ModelRevisionId::new("1"),
        sha256: sha256_hex(&data),
        size_bytes: data.len() as u64,
        workload_kind: WorkloadKind::ChatCompletions,
        recommended_context: 512,
        min_context: 256,
        n_layers: 1,
        n_kv_heads: 1,
        head_dim: 32,
        supports_vision: false,
        supports_tools: false,
        tags: vec![],
        source_urls: vec![],
        catalog_origin: ModelCatalogOrigin::LocalFile,
    };
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("model");
    let dest = dir.path().join("staging");
    for tamper in [false, true] {
        if tamper {
            data[WEIGHT_CHUNK] ^= 1
        }
        tokio::fs::write(&src, &data).await?;
        let input = tokio::fs::File::open(&src).await?;
        let output = tokio::fs::File::create(&dest).await?;
        let (sent, received) = tokio::join!(
            serve_lan_weight_transfer(&server, &model, input),
            fetch_lan_weight_transfer(&client, &model, output)
        );
        if tamper {
            assert!(
                matches!(sent, Err(NetError::Integrity))
                    && matches!(received, Err(NetError::Integrity))
            )
        } else {
            sent?;
            received?;
            assert_eq!(tokio::fs::read(&dest).await?, data);
        }
    }
    Ok(())
}

#[test]
fn mailbox_rejects_stop_and_overlong_ttl() -> NetResult<()> {
    let g = Group::new();
    let admin = g.node(
        SecretKey::generate().public(),
        0,
        DelegationScope::AdminRemote,
    );
    let worker = g.node(SecretKey::generate().public(), 0, DelegationScope::Worker);
    let time = now();
    let mut body = OfflineIntent {
        collective_id: ID,
        sender: admin.node_id,
        target: worker.node_id,
        nonce: [9; 32],
        issued_at_unix: time,
        ttl: 900,
        command: RemoteAdminCommand::Resume,
    };
    let signed = SignedOfflineIntent::sign(body.clone(), &admin.key)?;
    let decoded: SignedOfflineIntent = decode_record(&to_canonical_cbor(&signed)?)?;
    decoded.verify(&worker, &admin.delegation, time)?;
    assert!(
        decoded
            .verify(&worker, &admin.delegation, time + 900)
            .is_err()
    );
    for (ttl, command) in [
        (901, RemoteAdminCommand::Resume),
        (900, RemoteAdminCommand::StopNow),
    ] {
        body.ttl = ttl;
        body.command = command;
        assert!(matches!(
            SignedOfflineIntent::sign(body.clone(), &admin.key),
            Err(NetError::Intent)
        ));
        let forged = Signed {
            body: body.clone(),
            signature: admin
                .key
                .sign(&body.signing_bytes()?, OfflineIntent::CONTEXT.as_bytes())?,
        };
        assert!(decode_record::<SignedOfflineIntent>(&forged.sealed_bytes()?).is_err());
    }
    Ok(())
}

#[tokio::test]
async fn oversized_auth_frame_is_rejected_before_body() {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let listener = g.node(b.id(), 0, DelegationScope::Worker);
    let (c, d) = connect(&a, &b, POPCORN_PQ_ALPN).await;
    let (mut tx, _rx) = c.open_bi().await.unwrap();
    tx.write_all(&16385u32.to_be_bytes()).await.unwrap();
    assert!(matches!(
        authenticate_peer(d, &listener).await,
        Err(NetError::Frame)
    ));
}

#[tokio::test]
async fn tampered_delegation_fails_before_rpc() {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let mut x = g.node(a.id(), 0, DelegationScope::Worker);
    let y = g.node(b.id(), 1, DelegationScope::Worker);
    x.delegation.body.serial += 1;
    let (s, t) = sessions(&a, &b, &x, &y).await;
    assert!(s.is_err() && t.is_err());
}

#[tokio::test]
async fn live_admin_is_restricted_to_own_worker() -> NetResult<()> {
    let (a, b) = tokio::join!(endpoint(), endpoint());
    let g = Group::new();
    let admin = g.node(a.id(), 0, DelegationScope::AdminRemote);
    let worker = g.node(b.id(), 0, DelegationScope::Worker);
    let (c, d) = sessions(&a, &b, &admin, &worker).await;
    let (c, d) = (c?, d?);
    let mut stream = c.open_rpc().await?;
    stream.send(&RemoteAdminCommand::StopNow).await?;
    let mut rx = d.accept_rpc().await?;
    assert!(matches!(rx.receive().await?, RemoteAdminCommand::StopNow));
    assert!(matches!(
        rx.send(&RemoteAdminCommand::Resume).await,
        Err(NetError::Unauthorized)
    ));
    let other = g.node(b.id(), 1, DelegationScope::Worker);
    let (s, t) = sessions(&a, &b, &admin, &other).await;
    assert!(s.is_err() && t.is_err());
    Ok(())
}
