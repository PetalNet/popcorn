//! Collective-scoped signed requests and renewable download leases.
use crate::{CollectiveStore, Result, StoreError};
use chrono::{DateTime, TimeZone};
use popcorn_core::*;
use popcorn_pqc::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};

pub const MAX_OPEN_REQUESTS: usize = 5;
pub const MAX_DAILY_NOTIFICATIONS: u32 = 3;

fn request(db: &Connection, id: &RequestId) -> Result<Option<SignedModelRequest>> {
    db.query_row(
        "SELECT body FROM model_requests WHERE id=?",
        [id.as_str()],
        |r| r.get::<_, Vec<u8>>(0),
    )
    .optional()?
    .map(|v| Ok(decode_record(&v)?))
    .transpose()
}
impl CollectiveStore {
    pub fn model_request(&self, id: &RequestId) -> Result<Option<SignedModelRequest>> {
        request(&self.db, id)
    }
    pub fn save_model_request(
        &mut self,
        signed: &SignedModelRequest,
        roster: &Roster,
        now: i64,
    ) -> Result<()> {
        let r = &signed.body;
        self.scope(r.collective_id)?;
        self.check_roster(roster)?;
        r.validate()?;
        signed.verify(
            &roster
                .members
                .get(&r.requester_member_id)
                .ok_or(StoreError::Invalid("unknown member"))?
                .public_key,
        )?;
        let open = r.status == ModelRequestStatus::Open;
        if open && !r.is_open_at(now) {
            return Err(StoreError::Invalid("inactive request"));
        }
        let tx = self.db.transaction_with_behavior(Immediate)?;
        if let Some(old) = request(&tx, &r.request_id)? {
            if old.body == *r {
                return Ok(());
            }
            let mut original = old.body;
            if original.status != ModelRequestStatus::Open {
                return Err(StoreError::Invalid("closed request"));
            }
            original.status = r.status;
            if original != *r {
                return Err(StoreError::Invalid("request conflict"));
            }
        } else if open {
            let n: usize = tx.query_row(
                "SELECT count(*) FROM model_requests WHERE member=? AND open AND expires>?",
                params![r.requester_member_id.as_ref(), now],
                |r| r.get(0),
            )?;
            if n >= MAX_OPEN_REQUESTS {
                return Err(StoreError::RequestLimit);
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO model_requests VALUES(?,?,?,?,?)",
            params![
                r.request_id.as_str(),
                r.requester_member_id.as_ref(),
                r.expires_at_unix,
                open,
                signed.sealed_bytes()?
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn mute_member_requests(&self, member_id: MemberId) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO muted_members VALUES(?)",
            [member_id.as_ref()],
        )?;
        Ok(())
    }
    pub fn is_member_muted(&self, member_id: MemberId) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM muted_members WHERE member=?)",
            [member_id.as_ref()],
            |r| r.get(0),
        )?)
    }
    pub fn save_claim(
        &mut self,
        signed: &SignedFulfillmentClaim,
        delegation: &NodeDelegation,
        roster: &Roster,
        revocations: &[NodeDelegationRevocation],
        now: i64,
    ) -> Result<()> {
        let c = &signed.body;
        self.scope(c.collective_id)?;
        self.check_roster(roster)?;
        delegation.verify(roster, now, revocations)?;
        if delegation.body.scope != DelegationScope::Worker
            || delegation.body.issued_at_unix > c.issued_at_unix
        {
            return Err(StoreError::Invalid("claim authority"));
        }
        signed.verify(&delegation.body.node_ml_dsa_pk)?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let r = request(&tx, &c.request_id)?
            .ok_or(StoreError::Invalid("unknown request"))?
            .body;
        if !r.is_open_at(now) || !c.matches_request(&r, now) {
            return Err(StoreError::Invalid("inactive or unrelated claim"));
        }
        tx.execute(
            "INSERT INTO claims VALUES(?,?,?,?,?)
                ON CONFLICT DO UPDATE SET
                issued=excluded.issued,expires=excluded.expires,body=excluded.body
                WHERE excluded.issued>issued",
            params![
                c.request_id.as_str(),
                c.node_id.as_ref(),
                c.issued_at_unix,
                c.expires_at_unix,
                signed.sealed_bytes()?
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn active_claims(&self, id: &RequestId, now: i64) -> Result<Vec<SignedFulfillmentClaim>> {
        self.db
            .execute("DELETE FROM claims WHERE expires<=?", [now])?;
        let mut q = self.db.prepare(
            "SELECT c.body FROM claims c JOIN model_requests r ON r.id=c.request
                WHERE request=?1 AND issued<=?2 AND c.expires>?2 AND r.open AND r.expires>?2",
        )?;
        q.query_map(params![id.as_str(), now], |r| r.get::<_, Vec<u8>>(0))?
            .map(|v| Ok(decode_record(&v?)?))
            .collect()
    }
    pub fn already_claimed(&self, id: &RequestId, hosting: usize, now: i64) -> Result<bool> {
        let r = request(&self.db, id)?
            .ok_or(StoreError::Invalid("unknown request"))?
            .body;
        Ok(r.is_open_at(now)
            && is_already_claimed(
                hosting,
                self.active_claims(id, now)?.len(),
                r.desired_node_count,
            ))
    }
    /// Call only for a fitting, unblocked candidate after quota and hosting checks.
    pub fn try_notification<T: TimeZone>(
        &self,
        member: MemberId,
        now: DateTime<T>,
        schedule: &QuietHoursSchedule,
    ) -> Result<bool> {
        if schedule.is_manually_paused_at(now.timestamp())
            || schedule.is_quiet_at_tz(now.clone())
            || self.is_member_muted(member)?
        {
            return Ok(false);
        }
        Ok(self.db.execute(
            "INSERT INTO notifications VALUES(?,1) ON CONFLICT DO UPDATE SET n=n+1 WHERE n<?",
            params![now.date_naive().to_string(), MAX_DAILY_NOTIFICATIONS],
        )? == 1)
    }
}
