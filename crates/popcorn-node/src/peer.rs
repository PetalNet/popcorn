//! One bounded, typed request per bidirectional stream, after stream-zero authentication.
//! The envelope carries the RPC kind and batch leaves alongside the signed seals.
use super::*;
use crate::{inference::Event, state::Group};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use net::{InferenceFrame, InferenceRequest, NetError, RemoteAdminCommand as Admin};

pub(crate) async fn write<T: Serialize>(tx: &mut SendStream, v: &T) -> Result<()> {
    let b = to_canonical_cbor(v)?;
    ensure(b.len() <= net::MAX_FRAME)?;
    tx.write_all(&(b.len() as u32).to_be_bytes())
        .await
        .map_err(|_| NetError::Transport)?;
    tx.write_all(&b).await.map_err(|_| NetError::Transport)?;
    Ok(())
}
pub(crate) async fn read<T: serde::de::DeserializeOwned + Serialize>(
    rx: &mut RecvStream,
) -> Result<T> {
    let mut prefix = [0; 4];
    rx.read_exact(&mut prefix)
        .await
        .map_err(|_| NetError::Transport)?;
    let n = u32::from_be_bytes(prefix) as usize;
    ensure(n > 0 && n <= net::MAX_FRAME)?;
    let mut b = vec![0; n];
    rx.read_exact(&mut b)
        .await
        .map_err(|_| NetError::Transport)?;
    Ok(decode_record(&b)?)
}
#[derive(Serialize, Deserialize)]
pub(crate) enum Packet {
    Exchange(
        Vec<SignedAvailabilityOffer>,
        Vec<net::WriterHead>,
        Option<String>,
    ),
    Offer(Vec<SignedAvailabilityOffer>),
    BroadcastModelRequest(Box<SignedModelRequest>),
    BroadcastFulfillmentClaim(Box<SignedFulfillmentClaim>),
    Revoke(Box<NodeDelegationRevocation>),
    Lease(Box<RosterLease>),
    VoteLease(Box<RosterLease>),
    Infer(InferenceRequest, bool),
    Admin(Admin),
    Intent(Box<net::SignedOfflineIntent>),
    Seed(String),
    AdmissionVote(Box<(SignedInviteTicket, RosterTransition, RosterLease)>),
    AdmissionCommit(Box<(RosterTransition, RosterLease)>),
}
pub(crate) struct Peer {
    pub auth: net::AuthenticatedSession,
    conn: Connection,
    pub lan: Mutex<Option<EndpointAddr>>,
}
impl Peer {
    pub(crate) async fn open(&self, packet: &Packet) -> Result<(SendStream, RecvStream)> {
        if self.auth.is_expired(now()) {
            return Err(NodeError::Code(Code::PeerDisconnected));
        }
        let (mut tx, rx) = self.conn.open_bi().await.map_err(|_| NetError::Transport)?;
        write(&mut tx, packet).await?;
        Ok((tx, rx))
    }
    pub(crate) async fn call<T: serde::de::DeserializeOwned + Serialize>(
        &self,
        packet: &Packet,
    ) -> Result<T> {
        timeout(Duration::from_secs(12), async {
            let (_tx, mut rx) = self.open(packet).await?;
            read(&mut rx).await
        })
        .await
        .map_err(|_| NetError::Timeout)?
    }
}
impl CollectiveHandle {
    pub(crate) fn peers(&self) -> Vec<Arc<Peer>> {
        self.lock()
            .peers
            .values()
            .filter(|p| p.auth.delegation.body.scope == DelegationScope::Worker)
            .cloned()
            .collect()
    }
    pub(crate) fn revoke(&self, r: NodeDelegationRevocation) -> Result<()> {
        let mut g = self.lock();
        let Group {
            store,
            membership: m,
            ..
        } = &mut *g;
        r.verify(&m.roster)?;
        if m.revocations.iter().any(|v| v.body == r.body) {
            return Ok(());
        }
        store.record_revocation(&r, &m.roster)?;
        m.revocations.push(r);
        let auth = &g.membership.revocations;
        for p in g.peers.values() {
            if p.auth
                .delegation
                .verify(&g.membership.roster, now(), auth)
                .is_err()
            {
                p.auth.close()
            }
        }
        self.persist(&g)
    }
    fn save_lease(&self, l: RosterLease) -> Result<()> {
        let mut g = self.lock();
        let digest = net::revocation_set_digest(&g.membership.revocations)?;
        ensure(l.body.roster_revision == g.membership.roster.revision)?;
        g.store.save_roster_lease(&l, digest, now())?;
        g.membership.lease = l;
        self.persist(&g)
    }
    fn heads(&self) -> Result<Vec<net::WriterHead>> {
        Ok(self
            .lock()
            .store
            .writer_head_vectors()?
            .into_iter()
            .map(|h| net::WriterHead {
                writer: h.writer_node_id,
                epoch: h.epoch,
                last_seq: h.last_seq,
                seal_digest: h.seal_digest,
            })
            .collect())
    }
    fn ingest(
        &self,
        writer: NodeId,
        batch: SignedHistoryBatch,
        leaves: Vec<Vec<u8>>,
    ) -> Result<()> {
        ensure(batch.body.writer_node_id == writer && batch.body.coverage_end_unix <= now() + 30)?;
        let mut g = self.lock();
        let Group {
            store, membership, ..
        } = &mut *g;
        let r = store.roster(batch.body.roster_revision)?;
        store.ingest_signed_batch(&batch, &leaves, &r, &membership.revocations)?;
        Ok(())
    }
    // Both ends send their heads first. Only send batches written by this authenticated Node.
    async fn reconcile(
        &self,
        p: &Peer,
        heads: Vec<net::WriterHead>,
        tx: &mut SendStream,
        rx: &mut RecvStream,
    ) -> Result<()> {
        let id = self.node_id();
        let batches = {
            let g = self.lock();
            let epoch = g.membership.delegation.body.stream_epoch;
            let after = heads
                .iter()
                .find(|h| h.writer == id && h.epoch == epoch)
                .map_or(0, |h| h.last_seq);
            g.store.export_batches_after(id, epoch, after)?
        };
        let send = async {
            for b in batches {
                write(tx, &Some((b.batch, b.leaves))).await?
            }
            write(tx, &Option::<(SignedHistoryBatch, Vec<Vec<u8>>)>::None).await
        };
        let receive = async {
            while let Some((b, l)) = read::<Option<(SignedHistoryBatch, Vec<Vec<u8>>)>>(rx).await? {
                self.ingest(p.auth.peer_node_id, b, l)?
            }
            Ok::<_, NodeError>(())
        };
        tokio::try_join!(send, receive)?;
        Ok(())
    }
    fn lan_hint(&self) -> Result<Option<String>> {
        Ok(self
            .lan
            .as_ref()
            .map(|l| serde_json::to_string(&l.addr()))
            .transpose()?)
    }
}
impl PopcornNode {
    pub(crate) fn listen(&self, c: Arc<CollectiveHandle>) {
        let weak = Arc::downgrade(&self.0);
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            loop {
                let incoming = tokio::select! {_=stop.changed()=>break,i=c.endpoint.accept()=>i};
                let Some(incoming) = incoming else { break };
                let Some(n) = weak.upgrade() else { break };
                let c = c.clone();
                tokio::spawn(Box::pin(async move {
                    if let Ok(conn) = incoming.await {
                        let _ = Self(n).session(c, conn, false, None).await;
                    }
                }));
            }
        });
    }
    pub async fn connect_peer(&self, id: CollectiveId, addr: EndpointAddr) -> Result<()> {
        let c = self.collective(id)?;
        let conn = c
            .endpoint
            .connect(addr.clone(), net::POPCORN_PQ_ALPN)
            .await
            .map_err(|_| NetError::Transport)?;
        self.session(c, conn, true, Some(addr)).await
    }
    async fn session(
        &self,
        c: Arc<CollectiveHandle>,
        conn: Connection,
        dial: bool,
        known_addr: Option<EndpointAddr>,
    ) -> Result<()> {
        let ctx = c.auth(false);
        // Keep FIPS-204's signing scratch space off the nested HTTP / enrollment stack.
        let connection = conn.clone();
        let auth = tokio::spawn(Box::pin(async move {
            net::authenticate_peer(connection, &ctx).await
        }))
        .await
        .map_err(|_| NetError::Transport)??;
        auth.revalidate(&c.auth(false))?;
        let id = auth.peer_node_id;
        let worker = auth.delegation.body.scope == DelegationScope::Worker;
        let p = Arc::new(Peer {
            auth,
            conn,
            lan: Mutex::new(None),
        });
        {
            let mut g = c.lock();
            ensure(!g.membership.blocked.contains(&id))?;
            g.store
                .register_delegation(&p.auth.delegation, &g.membership.roster)?;
            if worker {
                let remote_addr = EndpointAddr::from(p.conn.remote_id());
                let next_addr = match (known_addr, g.membership.known_peers.get(&id)) {
                    (Some(addr), _) => Some(addr),
                    (None, None) => Some(remote_addr),
                    (None, Some(old)) if old.id != remote_addr.id => Some(remote_addr),
                    (None, Some(_)) => None,
                };
                if let Some(addr) = next_addr
                    && g.membership.known_peers.get(&id) != Some(&addr)
                {
                    g.membership.known_peers.insert(id, addr);
                    let _ = c.persist(&g);
                }
            }
            if let Some(old) = g.peers.insert(id, p.clone()) {
                old.auth.close()
            }
        }
        let (peer, group, weak) = (p.clone(), c.clone(), Arc::downgrade(&self.0));
        tokio::spawn(async move {
            let cutoff = sleep(Duration::from_secs(
                (peer.auth.expires_at_unix - now()).max(0) as u64,
            ));
            tokio::pin!(cutoff);
            loop {
                let stream = tokio::select! {_=&mut cutoff=>break,s=peer.conn.accept_bi()=>s};
                let Ok((tx, rx)) = stream else { break };
                if rx.is_0rtt() {
                    break;
                }
                let Some(inner) = weak.upgrade() else { break };
                let (p, c) = (peer.clone(), group.clone());
                tokio::spawn(Box::pin(async move {
                    let n = Self(inner);
                    let _ = n.handle_rpc(c, p, tx, rx).await;
                }));
            }
            peer.auth.close();
            let mut g = group.lock();
            if g.peers.get(&id).is_some_and(|v| Arc::ptr_eq(v, &peer)) {
                g.peers.remove(&id);
                g.offers.retain(|(n, _), _| *n != id);
            }
        });
        if dial && worker {
            timeout(Duration::from_secs(30), self.exchange(&c, &p))
                .await
                .map_err(|_| NetError::Timeout)??;
        }
        Ok(())
    }
    pub(crate) async fn exchange(&self, c: &CollectiveHandle, p: &Peer) -> Result<()> {
        let packet = Packet::Exchange(self.offers(c)?, c.heads()?, c.lan_hint()?);
        let (mut tx, mut rx) = p.open(&packet).await?;
        let Packet::Exchange(offers, heads, lan) = read(&mut rx).await? else {
            return Err(Invalid("expected offers"));
        };
        self.receive_offers(c, p, offers, lan)?;
        c.reconcile(p, heads, &mut tx, &mut rx).await?;
        ensure(read::<bool>(&mut rx).await?)
    }
    async fn handle_rpc(
        &self,
        c: Arc<CollectiveHandle>,
        p: Arc<Peer>,
        mut tx: SendStream,
        mut rx: RecvStream,
    ) -> Result<()> {
        let packet = timeout(Duration::from_secs(15), read::<Packet>(&mut rx))
            .await
            .map_err(|_| NetError::Timeout)??;
        let context = c.auth(false);
        if matches!(packet, Packet::VoteLease(_) | Packet::Lease(_)) {
            // A newly received revocation invalidates the existing lease digest.
            // Permit only the renewal exchange while both grants are still valid.
            ensure(
                !p.auth.is_expired(now())
                    && !context.blocked_nodes.contains(&p.auth.peer_node_id)
                    && !context.blocked_members.contains(&p.auth.peer_member_id),
            )?;
            for grant in [&context.delegation, &p.auth.delegation] {
                grant.verify(&context.roster, now(), &context.revocations)?;
            }
        } else {
            p.auth.revalidate(&context)?;
        }
        if p.auth.delegation.body.scope == DelegationScope::AdminRemote {
            ensure(p.auth.is_own_node())?;
            let cmd = match packet {
                Packet::Admin(a) => a,
                Packet::Intent(i) => {
                    let ctx = c.auth(false);
                    let b = i.verify(&ctx, &p.auth.delegation, now())?;
                    ensure(matches!(
                        b.command,
                        Admin::UpdateQuietHours(_) | Admin::AcceptModelRequest { .. }
                    ))?;
                    let mut g = c.lock();
                    g.membership.intents.retain(|_, t| *t > now());
                    ensure(
                        g.membership
                            .intents
                            .insert(hex::encode(b.nonce), b.issued_at_unix + b.ttl as i64)
                            .is_none(),
                    )?;
                    c.persist(&g)?;
                    b.command.clone()
                }
                _ => return Err(Missing),
            };
            let result = match cmd {
                Admin::QueryStatus => self.status()?,
                Admin::QueryUsageRollup => self.usage()?,
                other => {
                    match other {
                        Admin::StopNow => self.stop_now()?,
                        Admin::PauseFor { seconds } => self.pause_for(seconds)?,
                        Admin::Resume => self.resume_auto()?,
                        Admin::UpdateQuietHours(q) => self.update_quiet_hours(q)?,
                        Admin::AcceptModelRequest { request_id, sha256 } => {
                            ensure(c.lock().membership.requests.contains(&request_id))?;
                            self.accept_model_request(request_id, Some(sha256)).await?;
                        }
                        _ => unreachable!(),
                    }
                    json!({"ok":true})
                }
            };
            return write(&mut tx, &serde_json::to_string(&result)?).await;
        }
        match packet {
            Packet::Exchange(offers, heads, lan) => {
                self.receive_offers(&c, &p, offers, lan)?;
                write(
                    &mut tx,
                    &Packet::Exchange(self.offers(&c)?, c.heads()?, c.lan_hint()?),
                )
                .await?;
                c.reconcile(&p, heads, &mut tx, &mut rx).await?;
            }
            Packet::Offer(v) => self.receive_offers(&c, &p, v, None)?,
            Packet::Revoke(r) => {
                ensure(r.body.issuer.issuer_member_id == p.auth.peer_member_id)?;
                c.revoke(*r)?;
            }
            Packet::Lease(l) => c.save_lease(*l)?,
            Packet::VoteLease(mut l) => {
                {
                    let g = c.lock();
                    let m = &g.membership;
                    ensure(
                        l.body.collective_id == c.id
                            && l.body.roster_digest == m.roster.digest()?
                            && l.body.roster_revision == m.roster.revision
                            && l.body.revocation_set_digest
                                == net::revocation_set_digest(&m.revocations)?
                            && l.body.lease_seq > m.lease.body.lease_seq
                            && l.body.issued_at_unix.abs_diff(now()) < 60
                            && l.body.expires_at_unix.checked_sub(l.body.issued_at_unix)
                                == Some(MAX_ROSTER_LEASE_SECS),
                    )?;
                    l.vote(&c.root)?;
                }
                return write(&mut tx, &l).await;
            }
            Packet::BroadcastModelRequest(r) => {
                ensure(r.body.requester_member_id == p.auth.peer_member_id)?;
                self.record_request(&c, &r, true)?;
            }
            Packet::BroadcastFulfillmentClaim(claim) => {
                let mut g = c.lock();
                let Group {
                    store,
                    membership: m,
                    ..
                } = &mut *g;
                store.save_claim(&claim, &p.auth.delegation, &m.roster, &m.revocations, now())?;
            }
            Packet::Infer(req, bypass) => {
                let mut stream = self.dispatch(req, Some(p.clone()), bypass);
                loop {
                    let frame = tokio::select! {_=tx.stopped()=>break,f=stream.recv()=>f};
                    let Some(frame) = frame else { break };
                    let end = !matches!(
                        frame,
                        Event::Started
                            | Event::Frame(InferenceFrame::Chunk(_) | InferenceFrame::KeepAlive)
                    );
                    write(&mut tx, &frame).await?;
                    if end {
                        break;
                    }
                }
                tx.finish().map_err(|_| NetError::Transport)?;
                return Ok(());
            }
            Packet::AdmissionVote(proposal) => {
                let (ticket, t, l) = *proposal;
                let votes = c.vote_admission(
                    p.auth.peer_member_id,
                    &ticket,
                    t,
                    l,
                    self.config().confirm_invite,
                )?;
                return write(&mut tx, &votes).await;
            }
            Packet::AdmissionCommit(change) => {
                let (t, l) = *change;
                c.commit_admission(t, l, None)?;
            }
            Packet::Seed(hash) => return self.seed(&c, &p, hash, &mut tx, &mut rx).await,
            _ => return Err(Missing),
        }
        write(&mut tx, &true).await?;
        tx.finish().map_err(|_| NetError::Transport)?;
        Ok(())
    }
    pub(crate) async fn broadcast(&self, c: &CollectiveHandle, packet: &Packet) {
        futures::future::join_all(c.peers().into_iter().map(|p| async move {
            let _ = p.call::<bool>(packet).await;
        }))
        .await;
    }
    pub(crate) async fn publish(&self, c: &CollectiveHandle) -> Result<()> {
        let current_targets: Vec<_> = self.targets().into_iter().map(|t| t.id).collect();
        {
            let mut g = c.lock();
            let m = &g.membership;
            let d = &m.delegation.body;
            if m.revocations.iter().any(|v| {
                v.body.node_id == d.node_id
                    && v.body.serial == d.serial
                    && v.body.issuer.issuer_member_id == c.member_id()
            }) {
                return Err(PqcError::Revoked.into());
            }
            if d.expires_at_unix <= now() + 86400
                || current_targets
                    .iter()
                    .any(|id| !d.allowed_targets.contains(id))
            {
                let mut body = d.clone();
                body.allowed_targets = current_targets;
                body.serial = body.serial.checked_add(1).ok_or(PqcError::Time)?;
                body.issuer = m.roster.issuer(c.member_id())?;
                body.issued_at_unix = now();
                body.expires_at_unix = body.issued_at_unix + MAX_DELEGATION_SECS;
                let grant = NodeDelegation::sign(body, &c.root)?;
                c.seal(&mut g)?;
                g.store.register_delegation(&grant, &g.membership.roster)?;
                g.membership.delegation = grant;
                c.persist(&g)?;
            }
        }
        let offers = self.offers(c)?;
        self.renew_lease(c).await?;
        self.broadcast(c, &Packet::Offer(offers)).await;
        Ok(())
    }
    pub(crate) async fn renew_lease(&self, c: &CollectiveHandle) -> Result<()> {
        let mut l = {
            let mut g = c.lock();
            if g.store.batch_due(now())? {
                c.seal(&mut g)?;
                g.store.run_compaction(now())?;
            }
            let m = &g.membership;
            if m.lease.body.expires_at_unix > now() + 86400
                && m.lease.body.revocation_set_digest == net::revocation_set_digest(&m.revocations)?
            {
                return Ok(());
            }
            membership::lease(
                &m.roster,
                &m.revocations,
                m.lease.body.lease_seq + 1,
                &c.root,
            )?
        };
        for p in c.peers() {
            if let Ok(v) = p
                .call::<RosterLease>(&Packet::VoteLease(Box::new(l.clone())))
                .await
                && v.body == l.body
                && let Some(sig) = v.signature.get(&p.auth.peer_member_id)
            {
                l.signature.insert(p.auth.peer_member_id, sig.clone());
            }
        }
        c.save_lease(l.clone())?;
        self.broadcast(c, &Packet::Lease(Box::new(l))).await;
        Ok(())
    }
}
