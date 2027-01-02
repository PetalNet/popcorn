use super::*;
use crate::{
    peer::{read, write},
    state::Group,
};
use iroh::{Endpoint, SecretKey, Watcher, endpoint::Connection};
use net::{BootstrapEvidence, BootstrapIssuer, POPCORN_BOOTSTRAP_ALPN, POPCORN_PQ_ALPN};

#[derive(Clone, Serialize, Deserialize)]
pub struct CollectiveSummary {
    pub collective_id: CollectiveId,
    pub name: String,
    pub node_id: NodeId,
    pub member_id: MemberId,
    pub node_alias: String,
    pub endpoint_addr: EndpointAddr,
    pub member_count: usize,
    pub peer_count: usize,
    pub lease_expires_at_unix: i64,
}
#[derive(Serialize, Deserialize)]
pub struct InviteBundle {
    pub qr_bytes_146: Vec<u8>,
    pub qr_base64url: String,
    pub signed_ticket: SignedInviteTicket,
    pub bootstrap_addr: EndpointAddr,
    pub endpoint_addr: EndpointAddr,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Keys {
    node: [u8; 32],
    transport: [u8; 32],
    lan: [u8; 32],
}
impl Keys {
    fn generate() -> Result<Self> {
        Ok(Self {
            node: generate_bootstrap_secret()?,
            transport: generate_bootstrap_secret()?,
            lan: generate_bootstrap_secret()?,
        })
    }
    fn signing(&self) -> MlDsa65KeyPair {
        MlDsa65KeyPair::from_seed(&self.node)
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Membership {
    pub name: String,
    pub genesis: CollectiveGenesis,
    pub transitions: Vec<RosterTransition>,
    pub roster: Roster,
    pub lease: RosterLease,
    pub delegation: NodeDelegation,
    pub revocations: Vec<NodeDelegationRevocation>,
    pub blocked: BTreeSet<NodeId>,
    pub requests: BTreeSet<RequestId>,
    pub intents: BTreeMap<String, i64>,
    #[serde(default)]
    pub known_peers: BTreeMap<NodeId, EndpointAddr>,
    #[serde(default)]
    vote: Option<String>,
    keys: Keys,
}
pub(crate) fn genesis(
    id: CollectiveId,
    root: &MlDsa65KeyPair,
    admission_policy: AdmissionPolicy,
) -> Result<CollectiveGenesis> {
    let mut g = CollectiveGenesis::new(GenesisBody {
        collective_id: id,
        admission_policy,
        founders: BTreeMap::from([(
            root.public.member_id(&id),
            MemberRoot {
                generation: 1,
                public_key: root.public.clone(),
            },
        )]),
    });
    g.vote(root)?;
    g.verify()?;
    Ok(g)
}
pub(crate) fn lease(
    roster: &Roster,
    rev: &[NodeDelegationRevocation],
    seq: u64,
    root: &MlDsa65KeyPair,
) -> Result<RosterLease> {
    let time = now();
    let mut l = RosterLease::new(LeaseBody {
        collective_id: roster.collective_id,
        roster_revision: roster.revision,
        roster_digest: roster.digest()?,
        revocation_set_digest: net::revocation_set_digest(rev)?,
        lease_seq: seq,
        issued_at_unix: time,
        expires_at_unix: time + MAX_ROSTER_LEASE_SECS,
    });
    l.vote(root)?;
    Ok(l)
}
pub(crate) fn delegate(
    r: &Roster,
    root: &MlDsa65KeyPair,
    key: &MlDsa65KeyPair,
    alias: String,
    endpoint: [u8; 32],
    lan: Option<[u8; 32]>,
    targets: Option<Vec<ComputeTargetId>>,
) -> Result<NodeDelegation> {
    let time = now();
    let id = r.collective_id;
    Ok(NodeDelegation::sign(
        DelegationBody {
            issuer: r.issuer(root.public.member_id(&id))?,
            scope: if targets.is_some() {
                DelegationScope::Worker
            } else {
                DelegationScope::BootstrapIssuer
            },
            node_ml_dsa_pk: key.public.clone(),
            node_id: key.public.node_id(&id),
            node_alias: alias,
            lan_endpoint_id: lan.unwrap_or(endpoint),
            wan_endpoint_id: lan.map(|_| endpoint),
            serial: 1,
            stream_epoch: 1,
            issued_at_unix: time,
            expires_at_unix: time + MAX_DELEGATION_SECS,
            allowed_targets: targets.unwrap_or_default(),
        },
        root,
    )?)
}
// Relay mode may be disabled, so wait for direct addresses rather than
// waiting for relay connectivity or inventing a loopback address.
pub(crate) async fn direct_address(endpoint: &Endpoint) -> Result<EndpointAddr> {
    let mut watcher = endpoint.watch_addr();
    timeout(Duration::from_secs(5), async {
        let mut addr = watcher.get();
        while addr.ip_addrs().next().is_none() {
            addr = watcher
                .updated()
                .await
                .map_err(|_| net::NetError::Transport)?;
        }
        Ok(addr)
    })
    .await
    .map_err(|_| net::NetError::Timeout)?
}
impl CollectiveHandle {
    pub fn summary(&self) -> CollectiveSummary {
        let g = self.lock();
        let m = &g.membership;
        CollectiveSummary {
            collective_id: self.id,
            name: m.name.clone(),
            node_id: self.node_id(),
            member_id: self.member_id(),
            node_alias: m.delegation.body.node_alias.clone(),
            endpoint_addr: self.endpoint_addr(),
            member_count: m.roster.members.len(),
            peer_count: g.peers.len(),
            lease_expires_at_unix: m.lease.body.expires_at_unix,
        }
    }
    pub(crate) fn auth(&self, lan: bool) -> net::PeerAuthContext {
        let g = self.lock();
        let m = &g.membership;
        net::PeerAuthContext {
            collective_id: self.id,
            node_id: self.node_id(),
            endpoint_id: if lan {
                self.lan.as_ref().unwrap().addr().id
            } else {
                self.endpoint.id()
            },
            key: m.keys.signing(),
            delegation: m.delegation.clone(),
            roster: m.roster.clone(),
            lease: m.lease.clone(),
            revocations: m.revocations.clone(),
            blocked_nodes: m.blocked.clone(),
            blocked_members: m
                .roster
                .members
                .keys()
                .copied()
                .filter(|id| g.store.is_locally_blocked(*id).unwrap_or(true))
                .collect(),
            is_own_node_check: true,
        }
    }
}
impl PopcornNode {
    pub(crate) async fn bind_peer(&self, seed: [u8; 32], bootstrap: bool) -> Result<Endpoint> {
        let secret_key = SecretKey::from_bytes(&seed);
        let cfg = self.config();
        let alpns = vec![
            if bootstrap {
                POPCORN_BOOTSTRAP_ALPN
            } else {
                POPCORN_PQ_ALPN
            }
            .to_vec(),
        ];
        if !bootstrap && let Some(mut addr) = cfg.p2p_bind_addr {
            // The shared helper only exposes ephemeral sockets. Keep its handshake restrictions on explicit binds.
            use iroh::endpoint::{PortmapperConfig, QuicTransportConfig, presets};
            if !self.groups().is_empty() {
                addr.set_port(0)
            }
            let transport = QuicTransportConfig::builder()
                .max_concurrent_bidi_streams(1u32.into())
                .max_concurrent_uni_streams(0u32.into())
                .datagram_receive_buffer_size(None)
                .build();
            return Endpoint::builder(presets::Minimal)
                .crypto_provider(net::pqc_crypto_provider())
                .secret_key(secret_key)
                .alpns(alpns)
                .transport_config(transport)
                .max_tls_tickets(0)
                .keylog(false)
                .portmapper_config(PortmapperConfig::Disabled)
                .relay_mode(cfg.relay_mode.clone())
                .clear_ip_transports()
                .bind_addr(addr)
                .map_err(|_| Invalid("invalid bind address"))?
                .bind()
                .await
                .map_err(|_| net::NetError::Transport.into());
        }
        Ok(net::bind_pqc_endpoint(net::PqcEndpointConfig {
            secret_key,
            relay_mode: cfg.relay_mode.clone(),
            enable_mdns_lan: cfg.enable_mdns_lan,
            alpns,
        })
        .await?)
    }
    pub async fn create_collective(
        &self,
        name: impl Into<String>,
        policy: AdmissionPolicy,
    ) -> Result<CollectiveSummary> {
        let name = name.into();
        ensure(!name.trim().is_empty())?;
        let id = CollectiveId(generate_bootstrap_secret()?);
        let root = self.0.secret.derive_collective_root(&id, 1);
        let genesis = genesis(id, &root, policy)?;
        self.enroll_founder(name, genesis, false).await
    }
    pub(crate) async fn enroll_founder(
        &self,
        name: String,
        genesis: CollectiveGenesis,
        pinned: bool,
    ) -> Result<CollectiveSummary> {
        let id = genesis.body.collective_id;
        let root = self.0.secret.derive_collective_root(&id, 1);
        let roster = genesis.initial_roster()?;
        ensure(roster.members.contains_key(&root.public.member_id(&id)))?;
        let keys = Keys::generate()?;
        let endpoint = self.bind_peer(keys.transport, false).await?;
        let m = Membership {
            name,
            lease: lease(&roster, &[], 1, &root)?,
            delegation: self.worker_grant(&keys, &roster, &root, self.node_alias())?,
            vote: None,
            keys,
            genesis,
            roster,
            transitions: vec![],
            revocations: vec![],
            blocked: Default::default(),
            requests: Default::default(),
            intents: Default::default(),
            known_peers: Default::default(),
        };
        if pinned {
            let mut store = db::CollectiveStore::open(
                &self.config().data_dir,
                id,
                db::DEFAULT_COLLECTIVE_DB_BUDGET_BYTES,
            )?;
            ensure(store.roster(0)? == m.roster)?;
            store.save_roster_lease(&m.lease, net::revocation_set_digest(&[])?, now())?;
        }
        self.attach(m, endpoint, !pinned).await
    }
    fn worker_grant(
        &self,
        k: &Keys,
        r: &Roster,
        root: &MlDsa65KeyPair,
        alias: String,
    ) -> Result<NodeDelegation> {
        let endpoint = |s| *SecretKey::from_bytes(s).public().as_bytes();
        delegate(
            r,
            root,
            &k.signing(),
            alias,
            endpoint(&k.transport),
            self.config().household_lan.then(|| endpoint(&k.lan)),
            Some(self.targets().into_iter().map(|t| t.id).collect()),
        )
    }
    pub(crate) async fn restore(&self, m: Membership) -> Result<()> {
        let e = self.bind_peer(m.keys.transport, false).await?;
        self.attach(m, e, false).await?;
        Ok(())
    }
    async fn attach(
        &self,
        m: Membership,
        endpoint: Endpoint,
        fresh: bool,
    ) -> Result<CollectiveSummary> {
        let id = m.roster.collective_id;
        let dir = &self.config().data_dir;
        let path = dir.join(format!("{id}.membership"));
        let root = self.0.secret.derive_collective_root(&id, 1);
        let key = m.keys.signing();
        ensure(
            root.public.member_id(&id) == m.delegation.body.issuer.issuer_member_id
                && key.public == m.delegation.body.node_ml_dsa_pk,
        )?;
        let mut store = db::CollectiveStore::open(dir, id, db::DEFAULT_COLLECTIVE_DB_BUDGET_BYTES)?;
        if fresh {
            store.pin_genesis(&m.genesis)?;
            for t in &m.transitions {
                store.append_roster_revision(t)?
            }
            store.save_roster_lease(
                &m.lease,
                net::revocation_set_digest(&m.revocations)?,
                now(),
            )?;
        }
        ensure(store.roster(m.roster.revision)? == m.roster)?;
        store.register_delegation(&m.delegation, &m.roster)?;
        store.set_local_writer(m.delegation.body.node_id, m.delegation.body.stream_epoch);
        let mut m = m;
        let own_node = m.delegation.body.node_id;
        if let Ok(delegations) = store.delegations() {
            for d in delegations {
                if d.body.scope == DelegationScope::Worker && d.body.node_id != own_node {
                    let raw = d.body.wan_endpoint_id.unwrap_or(d.body.lan_endpoint_id);
                    if let Ok(eid) = iroh::EndpointId::from_bytes(&raw) {
                        m.known_peers
                            .entry(d.body.node_id)
                            .or_insert_with(|| EndpointAddr::from(eid));
                    }
                }
            }
        }
        let lan = if self.config().household_lan && m.delegation.body.wan_endpoint_id.is_some() {
            Some(Arc::new(
                net::bind_household_lan_endpoint(SecretKey::from_bytes(&m.keys.lan)).await?,
            ))
        } else {
            None
        };
        let c = Arc::new(CollectiveHandle {
            id,
            endpoint,
            lan,
            key,
            root,
            path,
            state: Mutex::new(Group {
                membership: m,
                store,
                peers: Default::default(),
                confirmations: Default::default(),
                offers: Default::default(),
                last: Default::default(),
                seq: Utc::now().timestamp_micros() as u64,
            }),
        });
        let address_path = c.path.with_extension("endpoint.json");
        let mut watcher = c.endpoint.watch_addr();
        let initial = direct_address(&c.endpoint).await?;
        state::save(&address_path, &initial)?;
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    update = watcher.updated() => {
                        let Ok(addr) = update else { break };
                        if let Err(e) = state::save(&address_path, &addr) {
                            tracing::warn!(error=%e, "could not persist endpoint address");
                        }
                    }
                }
            }
        });
        c.persist(&c.lock())?;
        self.lock().groups.insert(id, c.clone());
        self.bind_installed(&c)?;
        self.fulfill_requests(&c)?;
        self.listen(c.clone());
        Ok(c.summary())
    }
    pub async fn issue_invite_ticket(
        &self,
        id: CollectiveId,
        confirm_on_redeem: bool,
        hint: ContactHint,
    ) -> Result<InviteBundle> {
        let c = self.collective(id)?;
        let endpoint = self.bind_peer(generate_bootstrap_secret()?, true).await?;
        let addr = direct_address(&endpoint).await?;
        let endpoint_addr = c.endpoint_addr();
        let key = MlDsa65KeyPair::generate()?;
        let secret = generate_bootstrap_secret()?;
        let g = c.lock();
        let m = &g.membership;
        m.delegation.verify(&m.roster, now(), &m.revocations)?;
        let delegation = delegate(
            &m.roster,
            &c.root,
            &key,
            m.delegation.body.node_alias.clone(),
            *addr.id.as_bytes(),
            None,
            None,
        )?;
        let mut body = InviteTicket::new(
            delegation.body.issuer.clone(),
            delegation.body.node_id,
            *addr.id.as_bytes(),
            &secret,
            now(),
        )?;
        body.confirm_on_redeem = confirm_on_redeem;
        body.contact_hints
            .push(serde_json::to_string(&(&m.name, &endpoint_addr))?);
        let ticket = SignedInviteTicket::sign(body, &c.root)?;
        let sealed = ticket.sealed_bytes()?;
        let contact_hint = if hint == ContactHint::None {
            contact_hint(&addr)
        } else {
            hint
        };
        let qr = QrCommitment {
            purpose: QrPurpose::InviteTicket,
            genesis_commitment: m.genesis.genesis_commitment_sha256()?,
            bootstrap_endpoint_id: *addr.id.as_bytes(),
            object_commitment: object_commitment(&sealed),
            bootstrap_secret: secret,
            expires_at_unix: ticket.body.expires_at_unix as u64,
            contact_hint,
        };
        let evidence = BootstrapEvidence {
            sealed,
            genesis: m.genesis.clone(),
            transitions: m.transitions.clone(),
            delegation,
            revocations: m.revocations.clone(),
        };
        let issuer = Arc::new(BootstrapIssuer::new(
            &qr,
            evidence,
            key,
            &self.config().data_dir.join("tickets"),
        )?);
        g.store.issue_invite(&ticket, &m.roster, now())?;
        drop(g);
        let signed_ticket = ticket.clone();
        let consumed = Arc::new(tokio::sync::Notify::new());
        let mut stop = self.0.shutdown.subscribe();
        let confirm = self.config().confirm_invite;
        tokio::spawn(async move {
            let attempts = Arc::new(tokio::sync::Semaphore::new(4));
            let deadline = sleep(Duration::from_secs(DEFAULT_INVITE_SECS as u64));
            tokio::pin!(deadline);
            loop {
                let incoming = tokio::select! {
                    _=stop.changed()=>break,
                    _=&mut deadline=>break,
                    _=consumed.notified()=>break,
                    i=endpoint.accept()=>i
                };
                let Some(incoming) = incoming else { break };
                let (issuer, c, ticket) = (issuer.clone(), c.clone(), ticket.clone());
                let Ok(permit) = attempts.clone().try_acquire_owned() else {
                    continue;
                };
                let done = consumed.clone();
                tokio::spawn(Box::pin(async move {
                    let _permit = permit;
                    let Ok(conn) = incoming.await else { return };
                    let joining = if confirm_on_redeem {
                        confirm_bootstrap(conn.clone(), issuer.clone(), c.clone(), confirm, None)
                            .await
                    } else {
                        net::serve_bootstrap_stream(&conn, &issuer, |_| false).await
                    };
                    if let Ok(joining) = joining {
                        let _ =
                            timeout(Duration::from_secs(60), admit(&c, &conn, &ticket, joining))
                                .await;
                    }
                    if matches!(
                        issuer.state(),
                        Ok(net::RedemptionState::Redeemed | net::RedemptionState::Cancelled)
                    ) {
                        done.notify_one();
                    }
                }));
            }
            endpoint.close().await;
        });
        Ok(InviteBundle {
            qr_bytes_146: qr.encode().to_vec(),
            qr_base64url: qr.to_token(),
            signed_ticket,
            bootstrap_addr: addr,
            endpoint_addr,
        })
    }
    pub fn confirm_redemption(
        &self,
        id: CollectiveId,
        fingerprint: &str,
        approve: bool,
    ) -> Result<()> {
        self.collective(id)?
            .lock()
            .confirmations
            .remove(fingerprint)
            .ok_or(Missing)?
            .send(approve)
            .map_err(|_| Missing)
    }
    pub async fn redeem_invite_ticket(
        &self,
        bytes: &[u8],
        peer_addr_override: Option<EndpointAddr>,
        node_alias: impl Into<String>,
    ) -> Result<CollectiveSummary> {
        let alias = node_alias.into();
        ensure(!alias.trim().is_empty())?;
        let qr = QrCommitment::decode(bytes)?;
        ensure(qr.purpose == QrPurpose::InviteTicket)?;
        let mut addr = EndpointAddr::new(
            iroh::EndpointId::from_bytes(&qr.bootstrap_endpoint_id).map_err(|_| PqcError::Qr)?,
        );
        if let ContactHint::IPv4Port(ip, port) = qr.contact_hint {
            addr = addr.with_ip_addr((ip, port).into())
        }
        for group in self.groups() {
            if group
                .lock()
                .membership
                .genesis
                .genesis_commitment_sha256()?
                == qr.genesis_commitment
            {
                return Err(PqcError::Replay.into());
            }
        }
        let keys = Keys::generate()?;
        let endpoint = self.bind_peer(keys.transport, false).await?;
        let conn = timeout(
            Duration::from_secs(15),
            endpoint.connect(peer_addr_override.unwrap_or(addr), POPCORN_BOOTSTRAP_ALPN),
        )
        .await
        .map_err(|_| net::NetError::Timeout)?
        .map_err(|_| net::NetError::Transport)?;
        let joining = keys.signing();
        let evidence = net::redeem_bootstrap_qr(&conn, endpoint.id(), bytes, &joining).await?;
        let ticket: SignedInviteTicket = decode_record(&evidence.sealed)?;
        let (name, peer): (String, EndpointAddr) =
            serde_json::from_str(ticket.body.contact_hints.first().ok_or(Missing)?)?;
        let previous = evidence
            .transitions
            .last()
            .map(|t| t.body.next.clone())
            .unwrap_or(evidence.genesis.initial_roster()?);
        let id = previous.collective_id;
        ensure(self.collective(id).is_err())?;
        let root = self.0.secret.derive_collective_root(&id, 1);
        let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| net::NetError::Transport)?;
        let proof = joining.sign(
            &to_canonical_cbor(&(ticket.body.nonce, &root.public))?,
            JOIN,
        )?;
        write(&mut tx, &(&root.public, proof)).await?;
        let (transition, mut l): (RosterTransition, RosterLease) = read(&mut rx).await?;
        transition.verify(&previous)?;
        let roster = transition.body.next.clone();
        ensure(
            transition.body.admission_nonce == Some(ticket.body.nonce)
                && roster.members == added(&previous, root.public.clone())?.members
                && roster.admission_policy == previous.admission_policy,
        )?;
        ensure(
            l.body.roster_digest == roster.digest()?
                && l.body.collective_id == id
                && l.body.revocation_set_digest
                    == net::revocation_set_digest(&evidence.revocations)?,
        )?;
        l.vote(&root)?;
        l.verify_lease(
            &mut LeaseState {
                roster: &roster,
                revocation_set_digest: net::revocation_set_digest(&evidence.revocations)?,
                highest: None,
            },
            now(),
        )?;
        write(&mut tx, &l).await?;
        ensure(read::<bool>(&mut rx).await?)?;
        let mut transitions = evidence.transitions;
        transitions.push(transition);
        let m = Membership {
            name,
            lease: l,
            delegation: self.worker_grant(&keys, &roster, &root, alias)?,
            vote: None,
            keys,
            genesis: evidence.genesis,
            roster,
            transitions,
            revocations: evidence.revocations,
            blocked: Default::default(),
            requests: Default::default(),
            intents: Default::default(),
            known_peers: Default::default(),
        };
        self.attach(m, endpoint, true).await?;
        self.connect_peer(id, peer).await?;
        Ok(self.collective(id)?.summary())
    }
    pub fn block_peer_locally(&self, id: CollectiveId, node: NodeId) -> Result<()> {
        let c = self.collective(id)?;
        let mut g = c.lock();
        g.membership.blocked.insert(node);
        if let Some(p) = g.peers.remove(&node) {
            p.auth.close()
        }
        g.offers.retain(|(n, _), _| *n != node);
        c.persist(&g)
    }
    pub async fn revoke_node_delegation(
        &self,
        id: CollectiveId,
        node: NodeId,
        serial: u64,
    ) -> Result<()> {
        let c = self.collective(id)?;
        let rev = {
            let g = c.lock();
            if let Some(p) = g.peers.get(&node) {
                ensure(p.auth.is_own_node())?;
            }
            if c.node_id() == node {
                ensure(serial == g.membership.delegation.body.serial)?;
            }
            let r = &g.membership.roster;
            NodeDelegationRevocation::sign(
                RevocationBody {
                    issuer: r.issuer(c.member_id())?,
                    serial,
                    node_id: node,
                    effective_revision: r.revision,
                    accepted_through_seq: None,
                },
                &c.root,
            )?
        };
        c.revoke(rev.clone())?;
        self.broadcast(&c, &peer::Packet::Revoke(Box::new(rev)))
            .await;
        if c.node_id() == node {
            for p in c.peers() {
                p.auth.close()
            }
        } else {
            self.renew_lease(&c).await?;
        }
        Ok(())
    }
}
const JOIN: &[u8] = b"popcorn/node/admit/v1";
fn added(r: &Roster, pk: MlDsa65PublicKey) -> Result<Roster> {
    let mut next = r.clone();
    next.revision += 1;
    ensure(
        next.members
            .insert(
                pk.member_id(&r.collective_id),
                MemberRoot {
                    generation: 1,
                    public_key: pk,
                },
            )
            .is_none(),
    )?;
    Ok(next)
}
async fn admit(
    c: &CollectiveHandle,
    conn: &Connection,
    ticket: &SignedInviteTicket,
    joining: MlDsa65PublicKey,
) -> Result<()> {
    let (mut tx, mut rx) = conn
        .accept_bi()
        .await
        .map_err(|_| net::NetError::Transport)?;
    let (pk, sig): (MlDsa65PublicKey, MlDsa65Signature) = read(&mut rx).await?;
    let nonce = ticket.body.nonce;
    let member = pk.member_id(&c.id);
    joining.verify(&to_canonical_cbor(&(nonce, &pk))?, JOIN, &sig)?;
    let (mut t, mut l) = {
        let mut g = c.lock();
        let prev = &g.membership.roster;
        ticket.verify(prev, now())?;

        let mut t = RosterTransition::new(TransitionBody {
            previous_digest: prev.digest()?,
            previous_revision: prev.revision,
            next: added(prev, pk)?,
            effective_at_unix: now(),
            admission_nonce: Some(nonce),
        });
        t.vote(&c.root)?;

        let l = lease(&t.body.next, &g.membership.revocations, 1, &c.root)?;
        g.store.claim_invite(&nonce, member, now())?;
        c.pin_vote(&mut g, &t)?;
        (t, l)
    };
    let proposal = peer::Packet::AdmissionVote(Box::new((ticket.clone(), t.clone(), l.clone())));
    for peer in c.peers() {
        let voter = peer.auth.peer_member_id;
        if t.signature.contains_key(&voter) {
            continue;
        }
        if let Ok((sig, lease_sig)) = peer
            .call::<(MlDsa65Signature, MlDsa65Signature)>(&proposal)
            .await
        {
            let g = c.lock();
            let Some(root) = g.membership.roster.members.get(&voter) else {
                continue;
            };
            if root
                .public_key
                .verify(
                    &t.body.signing_bytes()?,
                    TransitionBody::CONTEXT.as_bytes(),
                    &sig,
                )
                .is_ok()
                && root
                    .public_key
                    .verify(
                        &l.body.signing_bytes()?,
                        LeaseBody::CONTEXT.as_bytes(),
                        &lease_sig,
                    )
                    .is_ok()
            {
                t.signature.insert(voter, sig);
                l.signature.insert(voter, lease_sig);
            }
        }
    }
    t.verify(&c.lock().membership.roster)?;
    if let AdmissionPolicy::NVouchers(n) = t.body.next.admission_policy {
        ensure(t.signature.len() >= n as usize)?;
    }
    write(&mut tx, &(&t, &l)).await?;
    let signed: RosterLease = read(&mut rx).await?;
    ensure(signed.body == l.body)?;
    c.commit_admission(t.clone(), signed.clone(), Some((nonce, member)))?;
    let commit = peer::Packet::AdmissionCommit(Box::new((t, signed)));
    for peer in c.peers() {
        let _ = peer.call::<bool>(&commit).await;
    }
    write(&mut tx, &true).await?;
    tx.finish().map_err(|_| net::NetError::Transport)?;
    let _ = tx.stopped().await;
    Ok(())
}
impl PopcornNode {
    pub fn block_member(&self, id: CollectiveId, member: MemberId) -> Result<()> {
        let c = self.collective(id)?;
        let mut g = c.lock();
        g.store.set_local_block(member, true)?;
        let ids: Vec<_> = g
            .peers
            .values()
            .filter(|p| p.auth.peer_member_id == member)
            .map(|p| p.auth.peer_node_id)
            .collect();
        for id in ids {
            if let Some(p) = g.peers.remove(&id) {
                p.auth.close()
            }
            g.offers.retain(|(n, _), _| *n != id)
        }
        Ok(())
    }
}

impl CollectiveHandle {
    // A persisted vote prevents concurrent redemptions from creating competing revisions.
    fn pin_vote(&self, g: &mut Group, t: &RosterTransition) -> Result<()> {
        let digest = sha384_hex(&t.body.signing_bytes()?);
        ensure(g.membership.vote.as_ref().is_none_or(|v| v == &digest))?;
        g.membership.vote = Some(digest);
        self.persist(g)
    }
    pub(crate) fn vote_admission(
        &self,
        issuer: MemberId,
        ticket: &SignedInviteTicket,
        mut transition: RosterTransition,
        mut endorsement: RosterLease,
        confirm: Option<fn(&MlDsa65PublicKey) -> bool>,
    ) -> Result<(MlDsa65Signature, MlDsa65Signature)> {
        let mut g = self.lock();
        let m = &g.membership;
        let r = &m.roster;
        ticket.verify(r, now())?;
        ensure(ticket.body.issuer.issuer_member_id == issuer)?;
        let signer = &r.members[&issuer].public_key;
        signer.verify(
            &transition.body.signing_bytes()?,
            TransitionBody::CONTEXT.as_bytes(),
            transition.signature.get(&issuer).ok_or(Missing)?,
        )?;
        signer.verify(
            &endorsement.body.signing_bytes()?,
            LeaseBody::CONTEXT.as_bytes(),
            endorsement.signature.get(&issuer).ok_or(Missing)?,
        )?;
        let t = &transition.body;
        let key = &t
            .next
            .members
            .iter()
            .find(|(id, _)| !r.members.contains_key(id))
            .ok_or(Missing)?
            .1
            .public_key;
        ensure(
            t.next == added(r, key.clone())?
                && t.previous_digest == r.digest()?
                && t.previous_revision == r.revision
                && t.admission_nonce == Some(ticket.body.nonce)
                && t.effective_at_unix.abs_diff(now()) <= 60,
        )?;
        let l = &endorsement.body;
        ensure(
            l.collective_id == self.id
                && l.roster_digest == t.next.digest()?
                && l.roster_revision == t.next.revision
                && l.revocation_set_digest == net::revocation_set_digest(&m.revocations)?
                && l.lease_seq == 1
                && l.issued_at_unix.abs_diff(now()) <= 60
                && l.expires_at_unix.checked_sub(l.issued_at_unix) == Some(MAX_ROSTER_LEASE_SECS),
        )?;
        if !matches!(
            r.admission_policy,
            AdmissionPolicy::AnyMember | AdmissionPolicy::NVouchers(1)
        ) {
            ensure(confirm.is_some_and(|f| f(key)))?;
        }
        self.pin_vote(&mut g, &transition)?;
        transition.vote(&self.root)?;
        endorsement.vote(&self.root)?;
        Ok((
            transition
                .signature
                .remove(&self.member_id())
                .ok_or(Missing)?,
            endorsement
                .signature
                .remove(&self.member_id())
                .ok_or(Missing)?,
        ))
    }
    pub(crate) fn commit_admission(
        &self,
        t: RosterTransition,
        l: RosterLease,
        invite: Option<([u8; 32], MemberId)>,
    ) -> Result<()> {
        let mut g = self.lock();
        let prev = &g.membership.roster;
        t.verify(prev)?;
        let new = &t
            .body
            .next
            .members
            .iter()
            .find(|(id, _)| !prev.members.contains_key(id))
            .ok_or(Missing)?
            .1
            .public_key;
        ensure(
            t.body.next == added(prev, new.clone())?
                && t.body.admission_nonce.is_some()
                && t.body.effective_at_unix <= now(),
        )?;
        if let AdmissionPolicy::NVouchers(n) = prev.admission_policy {
            ensure(t.signature.len() >= n as usize)?
        }
        let digest = net::revocation_set_digest(&g.membership.revocations)?;
        l.verify_lease(
            &mut LeaseState {
                roster: &t.body.next,
                revocation_set_digest: digest,
                highest: Some(g.membership.lease.body.clone()),
            },
            now(),
        )?;
        self.seal(&mut g)?;
        if let Some((nonce, member)) = invite {
            g.store.redeem_invite(
                &nonce,
                member,
                now(),
                &format!("{} invited {}", self.member_id(), member),
            )?;
        }
        g.store.append_roster_revision(&t)?;
        g.store.save_roster_lease(&l, digest, now())?;
        g.membership.roster = t.body.next.clone();
        g.membership.transitions.push(t);
        g.membership.lease = l;
        g.membership.vote = None;
        self.persist(&g)
    }
}

// The network library asks for a synchronous decision after verifying possession.
// Keep the wait off the async executor so the loopback UI can answer on any runtime.
pub(crate) async fn confirm_bootstrap(
    conn: Connection,
    issuer: Arc<BootstrapIssuer>,
    c: Arc<CollectiveHandle>,
    callback: Option<fn(&MlDsa65PublicKey) -> bool>,
    request: Option<String>,
) -> net::NetResult<MlDsa65PublicKey> {
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        handle.block_on(net::serve_bootstrap_stream(&conn, &issuer, |pk| {
            if let Some(f) = callback {
                return f(pk);
            }
            let fingerprint = request.unwrap_or_else(|| sha256_hex(&pk.0));
            let (tx, rx) = std::sync::mpsc::channel();
            {
                let mut g = c.lock();
                if g.confirmations.contains_key(&fingerprint) {
                    return false;
                }
                g.confirmations.insert(fingerprint.clone(), tx);
            }
            let approval = rx.recv_timeout(Duration::from_secs(45)).unwrap_or(false);
            c.lock().confirmations.remove(&fingerprint);
            approval
        }))
    })
    .await
    .map_err(|_| net::NetError::Transport)?
}

pub(crate) fn contact_hint(addr: &EndpointAddr) -> ContactHint {
    addr.ip_addrs()
        .filter_map(|a| match a {
            SocketAddr::V4(v) => Some(v),
            _ => None,
        })
        .min_by_key(|v| (v.ip().is_loopback(), !v.ip().is_private()))
        .map(|v| ContactHint::IPv4Port(v.ip().octets(), v.port()))
        .unwrap_or(ContactHint::None)
}
