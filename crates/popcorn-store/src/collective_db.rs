use crate::{Result, StoreError, connect};
use popcorn_core::*;
use popcorn_pqc::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub struct CollectiveStore {
    pub(crate) db: Connection,
    pub(crate) id: CollectiveId,
    pub(crate) path: PathBuf,
    pub(crate) budget: u64,
    local: Option<(NodeId, u64)>,
}

impl CollectiveStore {
    pub fn open(
        data_dir: impl AsRef<Path>,
        collective_id: CollectiveId,
        budget_bytes: u64,
    ) -> Result<Self> {
        let dir = data_dir.as_ref().join("collectives");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.sqlite", collective_id.to_hex()));
        let db = connect(&path)?;
        db.execute_batch(include_str!("schema.sql"))?;
        // Leave space for WAL growth between checkpoints. Existing oversized
        // databases can still be opened for compaction.
        let page_size: u64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        let reserve = crate::WAL_COMPACTION_RESERVE_BYTES.min(budget_bytes / 4);
        let pages = (budget_bytes - reserve) / page_size;
        db.pragma_update(None, "max_page_count", pages.max(1))?;
        db.pragma_update(None, "wal_autocheckpoint", (reserve / page_size / 4).max(1))?;
        db.pragma_update(None, "journal_size_limit", reserve / 2)?;
        db.execute(
            "INSERT OR IGNORE INTO metadata(id,collective) VALUES(1,?)",
            [collective_id.as_ref()],
        )?;
        let store = Self {
            db,
            id: collective_id,
            path,
            budget: budget_bytes,
            local: None,
        };
        if !store.db.query_row(
            "SELECT collective=? FROM metadata",
            [collective_id.as_ref()],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(StoreError::Invalid("database identity"));
        }
        Ok(store)
    }
    pub fn collective_id(&self) -> CollectiveId {
        self.id
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn scope(&self, id: CollectiveId) -> Result<()> {
        if id != self.id {
            return Err(StoreError::Invalid("wrong Collective"));
        }
        Ok(())
    }
    /// Select the authorized local stream before staging, including after restart.
    pub fn set_local_writer(&mut self, writer: NodeId, epoch: u64) {
        self.local = Some((writer, epoch))
    }
    /// Before genesis is pinned, the caller supplies a trusted roster.
    pub(crate) fn check_roster(&self, roster: &Roster) -> Result<()> {
        self.scope(roster.collective_id)?;
        if self
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM genesis)", [], |r| {
                r.get::<_, bool>(0)
            })?
            && self.roster(roster.revision)? != *roster
        {
            return Err(PqcError::Rollback.into());
        }
        Ok(())
    }
    pub fn register_delegation(&self, d: &NodeDelegation, roster: &Roster) -> Result<()> {
        self.check_roster(roster)?;
        d.verify(roster, d.body.issued_at_unix, &[])?;
        let n = self.db.execute(
            "INSERT INTO delegations VALUES(?,?,?)
                ON CONFLICT DO UPDATE SET body=excluded.body
                WHERE body=excluded.body",
            params![d.body.node_id.as_ref(), d.body.serial, d.sealed_bytes()?],
        )?;
        if n == 0 {
            return Err(StoreError::Invalid("delegation conflict"));
        }
        Ok(())
    }
    pub fn delegations(&self) -> Result<Vec<NodeDelegation>> {
        let mut stmt = self
            .db
            .prepare("SELECT body FROM delegations ORDER BY serial DESC")?;
        let rows = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for row in rows {
            if let Ok(d) = decode_record::<NodeDelegation>(&row?) {
                out.push(d);
            }
        }
        Ok(out)
    }
    pub fn record_revocation(&self, r: &NodeDelegationRevocation, roster: &Roster) -> Result<()> {
        self.check_roster(roster)?;
        r.verify(roster)?;
        self.db.execute(
            "INSERT INTO revocations VALUES(?,?,?)",
            params![r.body.node_id.as_ref(), r.body.serial, r.sealed_bytes()?],
        )?;
        Ok(())
    }
    pub fn issue_invite(&self, t: &SignedInviteTicket, roster: &Roster, now: i64) -> Result<()> {
        self.check_roster(roster)?;
        t.verify(roster, now)?;
        self.db.execute(
            "INSERT INTO invite_tickets VALUES(?,?,?,NULL,'issued')",
            params![&t.body.nonce[..], t.sealed_bytes()?, t.body.expires_at_unix],
        )?;
        Ok(())
    }
    /// The bootstrap protocol checks capability and Member proof before this call.
    pub fn claim_invite(&mut self, nonce: &[u8; 32], member: MemberId, now: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        if tx.execute(
            "UPDATE invite_tickets SET status=CASE WHEN status='issued' THEN 'pending' ELSE status
                END, claimant=?1
                WHERE nonce=?2 AND expires>?3 AND (status='issued' OR (status IN
                ('pending','redeemed') AND claimant=?1))",
            params![member.as_ref(), nonce.as_slice(), now],
        )? == 0
        {
            return Err(PqcError::Replay.into());
        }
        tx.commit()?;
        Ok(())
    }
    pub fn redeem_invite(
        &mut self,
        nonce: &[u8; 32],
        member: MemberId,
        now: i64,
        audit: &str,
    ) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        if tx.execute(
            "UPDATE invite_tickets SET status='redeemed'
                WHERE nonce=? AND claimant=? AND status='pending' AND expires>?",
            params![nonce.as_slice(), member.as_ref(), now],
        )? == 1
        {
            tx.execute("INSERT INTO audit_log VALUES(?,?)", params![now, audit])?;
        } else if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM invite_tickets
                WHERE nonce=? AND claimant=? AND status='redeemed')",
            params![nonce.as_slice(), member.as_ref()],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(PqcError::Replay.into());
        }
        tx.commit()?;
        Ok(())
    }
    pub fn cancel_invite(&self, nonce: &[u8; 32]) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE invite_tickets SET status='cancelled'
                WHERE nonce=? AND status IN ('issued','pending')",
            [nonce.as_slice()],
        )? == 1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriterHead {
    pub writer_node_id: NodeId,
    pub epoch: u64,
    pub last_seq: u64,
    pub seal_digest: [u8; 48],
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBatchRange {
    pub writer_node_id: NodeId,
    pub epoch: u64,
    pub after_seq: u64,
    pub through_seq: u64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryBatch {
    pub batch: SignedHistoryBatch,
    pub leaves: Vec<Vec<u8>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestOutcome {
    Applied,
    Duplicate,
    Quarantined,
}

// Writer, epoch and Collective are inherited from the signed envelope.
#[derive(Serialize, Deserialize, Debug)]
struct Leaf(u64, i64, Event);
#[derive(Serialize, Deserialize, Debug)]
enum Event {
    Sample(ComputeTargetId, AvailabilityState),
    Transition(ComputeTargetId, AvailabilityState),
    Receipt(Box<UsageReceipt>),
}

pub fn record_local_target_state_across_collectives(
    stores: &mut [CollectiveStore],
    active_collective: Option<CollectiveId>,
    target_id: &ComputeTargetId,
    state: AvailabilityState,
    now_unix: i64,
) -> Result<()> {
    for store in stores {
        let projected = if Some(store.id) == active_collective {
            state
        } else {
            state.mask_for_other_collective()
        };
        store.record_availability(target_id, projected, now_unix)?;
    }
    Ok(())
}

fn head(db: &Connection, w: NodeId, e: u64) -> Result<Option<WriterHead>> {
    Ok(db
        .query_row(
            "SELECT last_seq,digest FROM writer_heads WHERE writer=? AND epoch=?",
            params![w.as_ref(), e],
            |r| {
                Ok(WriterHead {
                    writer_node_id: w,
                    epoch: e,
                    last_seq: r.get(0)?,
                    seal_digest: r.get(1)?,
                })
            },
        )
        .optional()?)
}

impl CollectiveStore {
    /// Record one periodic five-minute observation. Use record_transition
    /// between ticks so bursts of changes do not bias coverage estimates.
    pub fn record_availability(
        &mut self,
        target: &ComputeTargetId,
        state: AvailabilityState,
        now: i64,
    ) -> Result<u64> {
        self.stage(Event::Sample(target.clone(), state), now)
    }
    pub fn record_transition(
        &mut self,
        target: &ComputeTargetId,
        state: AvailabilityState,
        now: i64,
    ) -> Result<u64> {
        self.stage(Event::Transition(target.clone(), state), now)
    }
    pub fn record_usage_receipt_leaf(
        &mut self,
        r: &UsageReceipt,
        is_own_to_own: bool,
    ) -> Result<Option<u64>> {
        self.scope(r.collective_id)?;
        if is_own_to_own || r.provider_alias == r.consumer_alias {
            return Ok(None);
        }
        validate_receipt(r, self.id, r.ended_at_unix)?;
        Ok(Some(self.stage(
            Event::Receipt(Box::new(r.clone())),
            r.ended_at_unix,
        )?))
    }
    fn stage(&mut self, event: Event, at: i64) -> Result<u64> {
        if at < 0 {
            return Err(StoreError::Invalid("negative time"));
        }
        let (w, e) = self.local.ok_or(StoreError::Invalid("select writer"))?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let (last,n,size,earliest,latest):(Option<u64>,usize,usize,i64,i64)=tx.query_row(
            "SELECT max(seq),count(*),coalesce(sum(length(leaf)),0),
             coalesce(min(at),?3),coalesce(max(at),?3) FROM staged_leaves WHERE writer=?1 AND epoch=?2",
            params![w.as_ref(),e,at],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        if latest.max(at) - earliest.min(at) >= 3600 {
            return Err(StoreError::SealRequired);
        }
        let (request, role) = match &event {
            Event::Receipt(r) => {
                let role = r.role == ReceiptRole::Consumer;
                if tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM verified_leaves WHERE request=? AND role=?)",
                    params![r.request_id.as_str(), role],
                    |row| row.get::<_, bool>(0),
                )? {
                    return Err(StoreError::Invalid("duplicate receipt role"));
                }
                (Some(r.request_id.clone()), Some(role))
            }
            _ => (None, None),
        };
        let seq = last.or(head(&tx, w, e)?.map(|h| h.last_seq)).unwrap_or(0) + 1;
        let bytes = to_canonical_cbor(&Leaf(seq, at, event))?;
        if bytes.len() > 65536 {
            return Err(StoreError::Invalid("oversize leaf"));
        }
        if size + bytes.len() > 65536 || n >= 256 {
            return Err(StoreError::SealRequired);
        }
        tx.execute(
            "INSERT INTO staged_leaves VALUES(?,?,?,?,?,?,?)",
            params![
                w.as_ref(),
                e,
                seq,
                at,
                bytes,
                request.as_ref().map(RequestId::as_str),
                role
            ],
        )?;
        tx.commit()?;
        Ok(seq)
    }
    pub fn batch_due(&self, now: i64) -> Result<bool> {
        let (w, e) = self.local.ok_or(StoreError::Invalid("select writer"))?;
        Ok(self.db.query_row(
            "SELECT coalesce(min(at)<=? OR count(*)>=256 OR sum(length(leaf))>=65536,0)
                FROM staged_leaves
                WHERE writer=? AND epoch=?",
            params![now.saturating_sub(3600), w.as_ref(), e],
            |r| r.get(0),
        )?)
    }
    /// Flush even a partial hour on shutdown or a delegation boundary.
    pub fn seal_pending_batch(
        &mut self,
        writer_key: &MlDsa65KeyPair,
        delegation_serial: u64,
        roster_revision: u64,
        now_unix: i64,
    ) -> Result<Option<HistoryBatch>> {
        let (w, e) = self.local.ok_or(StoreError::Invalid("select writer"))?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let rows = tx
            .prepare(
                "SELECT seq,at,leaf FROM staged_leaves WHERE writer=? AND epoch=? ORDER BY seq",
            )?
            .query_map(params![w.as_ref(), e], |r| {
                Ok((
                    r.get::<_, u64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let Some(&(first_seq, _, _)) = rows.first() else {
            return Ok(None);
        };
        let start = rows.iter().map(|r| r.1).min().unwrap();
        let end = rows.iter().map(|r| r.1).max().unwrap();
        if end > now_unix {
            return Err(StoreError::Invalid("future sample"));
        }
        let leaves: Vec<_> = rows.into_iter().map(|r| r.2).collect();
        let prev = head(&tx, w, e)?;
        let header = HistoryBatchHeader {
            collective_id: self.id,
            writer_node_id: w,
            epoch: e,
            first_seq,
            last_seq: first_seq + leaves.len() as u64 - 1,
            leaf_count: leaves.len() as u32,
            coverage_start_unix: start,
            coverage_end_unix: end,
            merkle_root: merkle_root_sha384(&leaves),
            prev_seal_digest: prev.map(|h| h.seal_digest),
            delegation_serial,
            roster_revision,
        };
        let batch = SignedHistoryBatch::sign(header, writer_key)?;
        batch.verify_leaves(&writer_key.public, &leaves)?;
        tx.execute(
            "DELETE FROM staged_leaves WHERE writer=? AND epoch=?",
            params![w.as_ref(), e],
        )?;
        if apply(&tx, &batch, &leaves, None)? != IngestOutcome::Applied {
            return Err(StoreError::Gap);
        }
        tx.commit()?;
        Ok(Some(HistoryBatch { batch, leaves }))
    }
    /// Register the writer delegation first. The caller supplies the trusted
    /// roster at the signed revision and any additional verified revocations.
    pub fn ingest_signed_batch(
        &mut self,
        batch: &SignedHistoryBatch,
        leaves: &[Vec<u8>],
        roster: &Roster,
        revocations: &[NodeDelegationRevocation],
    ) -> Result<IngestOutcome> {
        let h = &batch.body;
        self.scope(h.collective_id)?;
        self.check_roster(roster)?;
        if roster.revision != h.roster_revision
            || h.first_seq == 0
            || h.coverage_end_unix.abs_diff(h.coverage_start_unix) >= 3600
            || leaves.len() > 256
            || leaves.iter().any(|l| l.len() > 65536)
        {
            return Err(StoreError::Invalid("batch bounds or revision"));
        }
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let key = params![h.writer_node_id.as_ref(), h.delegation_serial];
        let d: NodeDelegation = decode_record(&tx.query_row(
            "SELECT body FROM delegations WHERE writer=? AND serial=?",
            key,
            |r| r.get::<_, Vec<u8>>(0),
        )?)?;
        let b = &d.body;
        if b.stream_epoch != h.epoch || b.scope != DelegationScope::Worker {
            return Err(StoreError::Invalid("writer scope"));
        }
        d.verify(roster, h.coverage_start_unix, &[])?;
        d.verify(roster, h.coverage_end_unix, &[])?;
        let saved = tx
            .query_row(
                "SELECT body FROM revocations WHERE writer=? AND serial=?",
                key,
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|v| decode_record::<NodeDelegationRevocation>(&v))
            .transpose()?;
        for rev in revocations.iter().chain(saved.iter()) {
            let r = &rev.body;
            if r.node_id == b.node_id
                && r.serial == b.serial
                && r.issuer.issuer_member_id == b.issuer.issuer_member_id
            {
                rev.verify(roster)?;
                if r.accepted_through_seq.is_none_or(|s| h.last_seq > s) {
                    return Err(PqcError::Revoked.into());
                }
            }
        }
        batch.verify_leaves(&b.node_ml_dsa_pk, leaves)?;
        let outcome = apply(&tx, batch, leaves, Some(b))?;
        tx.commit()?;
        Ok(outcome)
    }
    pub fn writer_head_vectors(&self) -> Result<Vec<WriterHead>> {
        Ok(self
            .db
            .prepare("SELECT writer,epoch,last_seq,digest FROM writer_heads ORDER BY writer,epoch")?
            .query_map([], |r| {
                Ok(WriterHead {
                    writer_node_id: NodeId(r.get(0)?),
                    epoch: r.get(1)?,
                    last_seq: r.get(2)?,
                    seal_digest: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn missing_ranges_against(
        &self,
        remote_heads: &[WriterHead],
    ) -> Result<Vec<MissingBatchRange>> {
        let mut ranges = vec![];
        for r in remote_heads {
            let local = head(&self.db, r.writer_node_id, r.epoch)?;
            let mut after = local.as_ref().map_or(0, |h| h.last_seq);
            // Request the competing seal even if the sequence numbers agree.
            if after == r.last_seq && local.is_some_and(|h| h.seal_digest != r.seal_digest) {
                after = after.saturating_sub(1)
            }
            if after < r.last_seq {
                ranges.push(MissingBatchRange {
                    writer_node_id: r.writer_node_id,
                    epoch: r.epoch,
                    after_seq: after,
                    through_seq: r.last_seq,
                })
            }
        }
        Ok(ranges)
    }
    pub fn export_batches_after(
        &self,
        writer: NodeId,
        epoch: u64,
        after_seq: u64,
    ) -> Result<Vec<HistoryBatch>> {
        let tx = self.db.unchecked_transaction()?;
        let mut result = vec![];
        let mut batches = tx.prepare(
            "SELECT id,seal FROM batches
                WHERE writer=? AND epoch=? AND last_seq>? ORDER BY first_seq",
        )?;
        let mut q = tx.prepare("SELECT leaf FROM verified_leaves WHERE batch=? ORDER BY seq")?;
        let mut rows = batches.query(params![writer.as_ref(), epoch, after_seq])?;
        while let Some(row) = rows.next()? {
            let batch = decode_record(&row.get::<_, Vec<u8>>(1)?)?;
            let leaves = q
                .query_map([row.get::<_, i64>(0)?], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            result.push(HistoryBatch { batch, leaves });
        }
        Ok(result)
    }
    pub fn reciprocity_summary(
        &self,
        member_alias: &str,
        since_unix: i64,
    ) -> Result<ReciprocitySummary> {
        let mut out = ReciprocitySummary::default();
        let mut q = self.db.prepare(
            "SELECT p.leaf,c.leaf FROM verified_leaves p LEFT
                JOIN verified_leaves c ON c.request=p.request AND c.role=1
                WHERE p.role=0 AND max(p.at,coalesce(c.at,p.at))>=?1
                UNION ALL SELECT NULL,c.leaf FROM verified_leaves c
                WHERE c.role=1 AND c.at>=?1 AND NOT EXISTS(SELECT 1
                FROM verified_leaves p
                WHERE p.request=c.request AND p.role=0)",
        )?;
        let mut rows = q.query([since_unix])?;
        while let Some(row) = rows.next()? {
            let read = |i: usize| -> Result<Option<UsageReceipt>> {
                row.get::<_, Option<Vec<u8>>>(i)?
                    .map(|bytes| match decode_record::<Leaf>(&bytes)?.2 {
                        Event::Receipt(r) => Ok(*r),
                        _ => Err(StoreError::Invalid("receipt index")),
                    })
                    .transpose()
            };
            let (p, c) = (read(0)?, read(1)?);
            let totals = match reconcile_receipt_pair(p.as_ref(), c.as_ref()) {
                ReceiptPairStatus::Confirmed => &mut out.confirmed,
                ReceiptPairStatus::Pending => &mut out.pending,
                ReceiptPairStatus::Disputed { .. } => &mut out.disputed,
            };
            if let Some(r) = p.as_ref().or(c.as_ref())
                && r.provider_alias == member_alias
            {
                totals.contributed.add(r)
            }
            if let Some(r) = c.as_ref().or(p.as_ref())
                && r.consumer_alias == member_alias
            {
                totals.consumed.add(r)
            }
        }
        Ok(out)
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct ReciprocitySummary {
    pub confirmed: Balance,
    pub pending: Balance,
    pub disputed: Balance,
}
#[derive(Default, Debug, PartialEq)]
pub struct Balance {
    pub contributed: UsageTotals,
    pub consumed: UsageTotals,
}
#[derive(Default, Debug, PartialEq)]
pub struct UsageTotals {
    pub gpu_seconds: f64,
    pub tokens: u64,
    pub requests: u64,
}
impl UsageTotals {
    fn add(&mut self, r: &UsageReceipt) {
        self.gpu_seconds += r.compute_seconds;
        self.tokens = self
            .tokens
            .saturating_add(r.input_tokens.unwrap_or_default())
            .saturating_add(r.output_tokens.unwrap_or_default());
        self.requests = self.requests.saturating_add(r.request_count.into());
    }
}
fn validate_receipt(r: &UsageReceipt, id: CollectiveId, at: i64) -> Result<()> {
    if r.collective_id != id
        || r.provider_alias == r.consumer_alias
        || r.compute_seconds < 0.
        || !r.compute_seconds.is_finite()
        || r.started_at_unix < 0
        || r.started_at_unix > at
        || r.ended_at_unix != at
    {
        return Err(StoreError::Invalid("receipt"));
    }
    Ok(())
}
pub(crate) const STATES: [AvailabilityState; 5] = [
    AvailabilityState::Offered,
    AvailabilityState::Busy,
    AvailabilityState::Quiet,
    AvailabilityState::Paused,
    AvailabilityState::Unknown,
];

fn apply(
    db: &Connection,
    batch: &SignedHistoryBatch,
    leaves: &[Vec<u8>],
    authority: Option<&DelegationBody>,
) -> Result<IngestOutcome> {
    let h = &batch.body;
    let (w, e) = (h.writer_node_id, h.epoch);
    let mut decoded = Vec::with_capacity(leaves.len());
    for (i, bytes) in leaves.iter().enumerate() {
        let leaf: Leaf = decode_record(bytes)?;
        if leaf.0 != h.first_seq + i as u64
            || !(h.coverage_start_unix..=h.coverage_end_unix).contains(&leaf.1)
        {
            return Err(StoreError::Invalid("leaf sequence or coverage"));
        }
        let target = match &leaf.2 {
            Event::Sample(t, _) | Event::Transition(t, _) => Some(t),
            Event::Receipt(r) => {
                validate_receipt(r, h.collective_id, leaf.1)?;
                let provider = r.role == ReceiptRole::Provider;
                let alias = if provider {
                    &r.provider_alias
                } else {
                    &r.consumer_alias
                };
                if authority.is_some_and(|a| a.node_alias != *alias) {
                    return Err(StoreError::Invalid("receipt writer"));
                }
                provider.then_some(&r.target_id)
            }
        };
        if let (Some(t), Some(a)) = (target, authority)
            && !a.allowed_targets.contains(t)
        {
            return Err(StoreError::Invalid("target outside delegation"));
        }
        decoded.push(leaf);
    }
    if decoded.iter().map(|l| l.1).min() != Some(h.coverage_start_unix)
        || decoded.iter().map(|l| l.1).max() != Some(h.coverage_end_unix)
    {
        return Err(StoreError::Invalid("inexact batch coverage"));
    }
    let prev = head(db, w, e)?;
    let last = prev.as_ref().map_or(0, |p| p.last_seq);
    if h.first_seq > last + 1 {
        return Err(StoreError::Gap);
    }
    let digest = batch.seal_digest()?;
    let seal = batch.sealed_bytes()?;
    if h.first_seq != last + 1 || h.prev_seal_digest != prev.as_ref().map(|p| p.seal_digest) {
        if prev.is_some_and(|p| p.seal_digest == digest)
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM batches
                WHERE writer=? AND epoch=? AND first_seq=? AND seal=?)",
                params![w.as_ref(), e, h.first_seq, seal],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(IngestOutcome::Duplicate);
        }
        let mut packed = vec![];
        for l in leaves {
            packed.extend_from_slice(&(l.len() as u32).to_be_bytes());
            packed.extend(l)
        }
        db.execute(
            "INSERT OR IGNORE INTO quarantined_forks VALUES(?,?,?)",
            params![digest.as_slice(), seal, packed],
        )?;
        return Ok(IngestOutcome::Quarantined);
    }
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM staged_leaves WHERE writer=? AND epoch=?)",
        params![w.as_ref(), e],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(StoreError::SealRequired);
    }
    db.execute(
        "INSERT INTO batches(writer,epoch,first_seq,last_seq,ends,seal) VALUES(?,?,?,?,?,?)",
        params![
            w.as_ref(),
            e,
            h.first_seq,
            h.last_seq,
            h.coverage_end_unix,
            seal
        ],
    )?;
    let id = db.last_insert_rowid();
    let mut insert = db.prepare("INSERT INTO verified_leaves VALUES(?,?,?,?,?,?,?,?,?)")?;
    for (Leaf(seq, at, event), bytes) in decoded.iter().zip(leaves) {
        let (target, state, request, role) = match event {
            Event::Sample(t, s) | Event::Transition(t, s) => (
                Some(t.as_str()),
                STATES.iter().position(|x| x == s),
                None,
                None,
            ),
            Event::Receipt(r) => (
                None,
                None,
                Some(r.request_id.as_str()),
                Some(r.role == ReceiptRole::Consumer),
            ),
        };
        insert.execute(params![
            id,
            seq,
            at,
            bytes,
            target,
            state,
            request,
            role,
            matches!(event, Event::Transition(..))
        ])?;
    }
    db.execute(
        "INSERT OR REPLACE INTO writer_heads VALUES(?,?,?,?)",
        params![w.as_ref(), e, h.last_seq, digest.as_slice()],
    )?;
    Ok(IngestOutcome::Applied)
}

impl CollectiveStore {
    /// Raw state changes in writer order, including repeated returns to a prior state.
    pub fn transitions(
        &self,
        writer: NodeId,
        target: &ComputeTargetId,
        since: i64,
    ) -> Result<Vec<(i64, AvailabilityState)>> {
        let mut q = self.db.prepare(
            "SELECT at,state FROM verified_leaves JOIN batches ON batch=id
             WHERE writer=? AND target=? AND at>=? AND transition ORDER BY epoch,seq",
        )?;
        Ok(
            q.query_map(params![writer.as_ref(), target.as_str(), since], |row| {
                Ok((row.get(0)?, STATES[row.get::<_, usize>(1)?]))
            })?
            .collect::<rusqlite::Result<_>>()?,
        )
    }
}
