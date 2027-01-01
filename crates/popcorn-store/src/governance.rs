//! Verified governance records are outside the history eviction policy.
use crate::{CollectiveStore, Result, StoreError};
use popcorn_core::MemberId;
use popcorn_pqc::*;
use rusqlite::{OptionalExtension, TransactionBehavior::Immediate, params};

impl CollectiveStore {
    pub fn pin_genesis(&self, genesis: &CollectiveGenesis) -> Result<Roster> {
        self.scope(genesis.body.collective_id)?;
        let roster = genesis.initial_roster()?;
        self.db
            .execute("INSERT INTO genesis VALUES(1,?)", [genesis.sealed_bytes()?])?;
        Ok(roster)
    }
    pub fn roster(&self, revision: u64) -> Result<Roster> {
        if revision == 0 {
            let bytes: Vec<u8> = self
                .db
                .query_row("SELECT body FROM genesis", [], |r| r.get(0))?;
            return Ok(decode_record::<CollectiveGenesis>(&bytes)?.initial_roster()?);
        }
        let bytes: Vec<u8> = self.db.query_row(
            "SELECT body FROM roster_revisions WHERE revision=?",
            [revision],
            |r| r.get(0),
        )?;
        Ok(decode_record::<RosterTransition>(&bytes)?.body.next)
    }
    pub fn append_roster_revision(&self, transition: &RosterTransition) -> Result<()> {
        transition.verify(&self.roster(transition.body.previous_revision)?)?;
        self.db.execute(
            "INSERT INTO roster_revisions VALUES(?,?)",
            params![transition.body.next.revision, transition.sealed_bytes()?],
        )?;
        Ok(())
    }
    pub fn save_roster_lease(
        &mut self,
        lease: &RosterLease,
        revocation_set_digest: [u8; 48],
        now: i64,
    ) -> Result<()> {
        let roster = self.roster(lease.body.roster_revision)?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let highest = tx
            .query_row(
                "SELECT body FROM roster_leases ORDER BY revision DESC,seq DESC LIMIT 1",
                [],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|v| decode_record::<RosterLease>(&v))
            .transpose()?
            .map(|l| l.body);
        let mut state = LeaseState {
            roster: &roster,
            revocation_set_digest,
            highest,
        };
        lease.verify_lease(&mut state, now)?;
        tx.execute(
            "INSERT OR IGNORE INTO roster_leases VALUES(?,?,?)",
            params![roster.revision, lease.body.lease_seq, lease.sealed_bytes()?],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_member_profile(
        &self,
        profile: &SignedMemberProfile,
        roster: &Roster,
    ) -> Result<()> {
        self.check_roster(roster)?;
        self.scope(profile.body.collective_id)?;
        let m = profile.body.member_id;
        profile.verify(
            &roster
                .members
                .get(&m)
                .ok_or(StoreError::Invalid("unknown member"))?
                .public_key,
        )?;
        if self.db.execute(
            "INSERT INTO member_profiles VALUES(?,?,?)
                ON CONFLICT DO UPDATE SET revision=excluded.revision,body=excluded.body
                WHERE excluded.revision>revision OR body=excluded.body",
            params![m.as_ref(), profile.body.revision, profile.sealed_bytes()?],
        )? == 0
        {
            return Err(PqcError::Rollback.into());
        }
        Ok(())
    }
    pub fn member_profile(&self, m: MemberId) -> Result<Option<SignedMemberProfile>> {
        self.db
            .query_row(
                "SELECT body FROM member_profiles WHERE member=?",
                [m.as_ref()],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|v| Ok(decode_record(&v)?))
            .transpose()
    }
    pub fn set_local_block(&self, m: MemberId, blocked: bool) -> Result<()> {
        let sql = if blocked {
            "INSERT OR IGNORE INTO local_blocks VALUES(?)"
        } else {
            "DELETE FROM local_blocks WHERE member=?"
        };
        self.db.execute(sql, [m.as_ref()])?;
        Ok(())
    }
    pub fn is_locally_blocked(&self, m: MemberId) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM local_blocks WHERE member=?)",
            [m.as_ref()],
            |r| r.get(0),
        )?)
    }
}
