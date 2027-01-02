//! A phone gets a scoped delegation for this member, never a new roster seat.
use super::*;
use iroh::{Endpoint, endpoint::Connection};
use net::BootstrapIssuer;

impl PopcornNode {
    pub async fn pair_phone(&self, id: CollectiveId) -> Result<String> {
        let c = self.collective(id)?;
        let endpoint = self.bind_peer(generate_bootstrap_secret()?, true).await?;
        let addr = membership::direct_address(&endpoint).await?;
        let key = MlDsa65KeyPair::generate()?;
        let secret = generate_bootstrap_secret()?;
        let time = now();
        let g = c.lock();
        let m = &g.membership;
        m.delegation.verify(&m.roster, time, &m.revocations)?;
        ensure(m.lease.body.expires_at_unix > time)?;
        let delegation = membership::delegate(
            &m.roster,
            &c.root,
            &key,
            m.delegation.body.node_alias.clone(),
            *addr.id.as_bytes(),
            None,
            None,
        )?;
        let offer = SignedPairingOffer::sign(
            PairingOffer {
                issuer: delegation.body.issuer.clone(),
                admin_device_id: delegation.body.node_id,
                bootstrap_endpoint_id: *addr.id.as_bytes(),
                nonce: generate_bootstrap_secret()?,
                bootstrap_secret_commitment: bootstrap_secret_commitment(&secret),
                scope: DelegationScope::AdminRemote,
                issued_at_unix: time,
                expires_at_unix: time + 120,
            },
            &c.root,
        )?;
        let sealed = offer.sealed_bytes()?;
        let qr = QrCommitment {
            purpose: QrPurpose::MobileAdminRemote,
            genesis_commitment: m.genesis.genesis_commitment_sha256()?,
            bootstrap_endpoint_id: *addr.id.as_bytes(),
            object_commitment: object_commitment(&sealed),
            bootstrap_secret: secret,
            expires_at_unix: offer.body.expires_at_unix as u64,
            contact_hint: membership::contact_hint(&addr),
        };
        let issuer = BootstrapIssuer::new(
            &qr,
            net::BootstrapEvidence {
                sealed,
                genesis: m.genesis.clone(),
                transitions: m.transitions.clone(),
                delegation,
                revocations: m.revocations.clone(),
            },
            key,
            &self.config().data_dir.join("tickets"),
        )?;
        drop(g);
        let request = format!("phone-{}", sha256_hex(&qr.object_commitment));
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            tokio::select! {
                _ = stop.changed() => (),
                _ = sleep(Duration::from_secs(120)) => (),
                _ = serve(&endpoint, &c, Arc::new(issuer), &request) => (),
            }
            c.lock().confirmations.remove(&request);
            endpoint.close().await;
        });
        Ok(qr.to_token())
    }
}

async fn serve(
    endpoint: &Endpoint,
    c: &Arc<CollectiveHandle>,
    issuer: Arc<BootstrapIssuer>,
    request: &str,
) {
    while let Some(incoming) = endpoint.accept().await {
        let Ok(Ok(conn)) = timeout(Duration::from_secs(8), incoming).await else {
            continue;
        };
        let result = membership::confirm_bootstrap(
            conn.clone(),
            issuer.clone(),
            c.clone(),
            None,
            Some(request.to_owned()),
        )
        .await;
        if let Ok(pk) = result {
            if let Err(error) = send_grant(c, &conn, pk).await {
                tracing::warn!(%error, "phone pairing failed");
            }
            break;
        }
        if !matches!(issuer.state(), Ok(net::RedemptionState::Issued)) {
            break;
        }
    }
}

async fn send_grant(c: &CollectiveHandle, conn: &Connection, pk: MlDsa65PublicKey) -> Result<()> {
    let bytes = {
        let g = c.lock();
        let m = &g.membership;
        let time = now();
        let node_id = pk.node_id(&c.id);
        ensure(!m.blocked.contains(&node_id) && m.lease.body.expires_at_unix > time)?;
        // The phone retains its device key across pairings. Reserve a fresh
        // serial before sending so reconnects never collide with a prior grant.
        let serial = g
            .store
            .delegations()?
            .into_iter()
            .filter(|grant| grant.body.node_id == node_id)
            .map(|grant| grant.body.serial)
            .max()
            .unwrap_or_default()
            .checked_add(1)
            .ok_or(Invalid("phone delegation serial exhausted"))?;
        let admin = NodeDelegation::sign(
            DelegationBody {
                issuer: m.roster.issuer(c.member_id())?,
                scope: DelegationScope::AdminRemote,
                node_ml_dsa_pk: pk,
                node_id,
                node_alias: "Phone".into(),
                lan_endpoint_id: *conn.remote_id().as_bytes(),
                wan_endpoint_id: None,
                serial,
                stream_epoch: 1,
                issued_at_unix: time,
                expires_at_unix: time + MAX_DELEGATION_SECS,
                allowed_targets: vec![],
            },
            &c.root,
        )?;
        admin.verify(&m.roster, time, &m.revocations)?;
        g.store.register_delegation(&admin, &m.roster)?;
        to_canonical_cbor(&net::PhoneGrant {
            admin,
            lease: m.lease.clone(),
            home: vec![(m.delegation.clone(), c.endpoint_addr())],
            read_only_peers: vec![],
        })?
    };
    timeout(Duration::from_secs(15), async {
        let (mut tx, _) = conn.open_bi().await.map_err(|_| net::NetError::Transport)?;
        tx.write_all(&bytes)
            .await
            .map_err(|_| net::NetError::Transport)?;
        tx.finish().map_err(|_| net::NetError::Transport)?;
        ensure(
            tx.stopped()
                .await
                .map_err(|_| net::NetError::Transport)?
                .is_none(),
        )
    })
    .await
    .map_err(|_| net::NetError::Timeout)?
}
