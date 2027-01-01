use crate::*;
use rusqlite::{Connection, TransactionBehavior::Immediate};

#[derive(Debug, PartialEq, Eq)]
pub struct CoverageReport {
    pub oldest_sample_unix: Option<i64>,
    pub truncated: bool,
    pub db_bytes: u64,
    pub budget_bytes: u64,
    pub confirmed_replica_count: u32,
}
impl CollectiveStore {
    pub fn set_confirmed_replica_count(&self, count: u32) -> Result<()> {
        self.db.execute("UPDATE metadata SET replicas=?", [count])?;
        Ok(())
    }
    pub fn coverage_report(&self) -> Result<CoverageReport> {
        let (oldest_sample_unix, truncated, confirmed_replica_count) = self.db.query_row(
            "SELECT (SELECT min(t) FROM (SELECT min(at) t FROM verified_leaves
                WHERE state IS NOT NULL
                UNION ALL SELECT min(bucket) FROM hourly_availability_summaries
                UNION ALL SELECT min(bucket) FROM daily_totals)),truncated,replicas
                FROM metadata",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut db_bytes = std::fs::metadata(&self.path)?.len();
        for ext in ["sqlite-wal", "sqlite-shm"] {
            match std::fs::metadata(self.path.with_extension(ext)) {
                Ok(m) => db_bytes += m.len(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(CoverageReport {
            oldest_sample_unix,
            truncated,
            confirmed_replica_count,
            db_bytes,
            budget_bytes: self.budget,
        })
    }
    /// Local projections are never exported as signed evidence. Retire complete
    /// batches, keeping the signed stream frontier even after all raw data ages out.
    pub fn run_compaction(&mut self, now_unix: i64) -> Result<CoverageReport> {
        let raw = now_unix.saturating_sub(RAW_RETENTION_SECS);
        let hourly = now_unix.saturating_sub(HOURLY_RETENTION_SECS);
        let daily = now_unix.saturating_sub(DAILY_RETENTION_SECS);
        let tx = self.db.transaction_with_behavior(Immediate)?;
        tx.execute(
            "INSERT INTO hourly_availability_summaries SELECT
                writer,target,at/3600*3600,state,count(*) FROM verified_leaves
                JOIN batches ON batch=id
                WHERE ends<? AND state IS NOT NULL AND NOT transition GROUP BY 1,2,3,4
                ON CONFLICT DO UPDATE SET n=n+excluded.n",
            [raw],
        )?;
        tx.execute("DELETE FROM batches WHERE ends<?", [raw])?;
        tx.execute(
            "INSERT INTO daily_totals SELECT writer,target,bucket/86400*86400,state,sum(n)
                FROM hourly_availability_summaries
                WHERE bucket<? GROUP BY 1,2,3,4
                ON CONFLICT DO UPDATE SET n=n+excluded.n",
            [hourly],
        )?;
        tx.execute(
            "DELETE FROM hourly_availability_summaries WHERE bucket<?",
            [hourly],
        )?;
        tx.execute("DELETE FROM daily_totals WHERE bucket<?", [daily])?;
        tx.execute("DELETE FROM model_requests WHERE expires<?", [raw])?;
        tx.execute("DELETE FROM claims WHERE expires<=?", [now_unix])?;
        tx.execute(
            "DELETE FROM notifications WHERE day<date(?,'unixepoch')",
            [raw],
        )?;
        tx.commit()?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        let tx = self.db.transaction_with_behavior(Immediate)?;
        while over_budget(&tx, self.budget)? {
            let mut removed = 0;
            for sql in [
                "DELETE FROM daily_totals WHERE bucket=(SELECT min(bucket) FROM daily_totals)",
                "DELETE FROM hourly_availability_summaries
                WHERE bucket<(SELECT min(bucket)+86400
                FROM hourly_availability_summaries)",
                "DELETE FROM batches WHERE id IN (SELECT id FROM batches ORDER BY ends LIMIT 1)",
                "DELETE FROM quarantined_forks
                WHERE rowid=(SELECT min(rowid) FROM quarantined_forks)",
            ] {
                removed = tx.execute(sql, [])?;
                if removed > 0 {
                    break;
                }
            }
            if removed == 0 {
                break;
            }
            tx.execute("UPDATE metadata SET truncated=1", [])?;
        }
        tx.commit()?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        let report = self.coverage_report()?;
        if report.db_bytes > self.budget {
            return Err(StoreError::Budget);
        }
        Ok(report)
    }
}
// Count live pages, including indexes. FULL auto-vacuum reclaims freed pages at commit.
fn over_budget(db: &Connection, budget: u64) -> Result<bool> {
    let live: u64 = db.query_row(
        "SELECT (page_count-freelist_count)*page_size
                FROM pragma_page_count,pragma_freelist_count,pragma_page_size",
        [],
        |r| r.get(0),
    )?;
    // Smaller custom caps scale down the reserves instead of evicting all history.
    let wal = WAL_COMPACTION_RESERVE_BYTES.min(budget / 4);
    let governance = GOVERNANCE_RESERVE_BYTES.min(budget / 8);
    let history = budget - wal - governance;
    if live <= history {
        return Ok(false);
    }
    let protected: u64 = db.query_row(
        "SELECT coalesce(sum(pgsize),0) FROM dbstat
                WHERE aggregate AND name IN (SELECT name FROM sqlite_schema
                WHERE tbl_name IN
                ('genesis','roster_revisions','roster_leases','delegations',
                 'revocations','local_blocks','member_profiles','invite_tickets','audit_log'))",
        [],
        |r| r.get(0),
    )?;
    Ok(live > history + protected || live > budget - wal)
}
