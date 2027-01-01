//! Node-private data. No Collective sync code reads this database.
use crate::{DAY, Result, StoreError, connect};
use popcorn_core::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::Path;

pub struct NodeState {
    db: Connection,
}
#[derive(Debug, PartialEq, Eq)]
pub struct ModelStorageQuota {
    pub limit_bytes: u64,
    pub reserved_bytes: u64,
    pub installed_bytes: u64,
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledModel {
    pub model_id: String,
    pub requested_by: String,
    pub collective: String,
    pub installed_at_unix: i64,
    pub last_used_unix: Option<i64>,
}
impl InstalledModel {
    pub fn provenance(&self) -> String {
        format!("Requested by {} ({})", self.requested_by, self.collective)
    }
    pub fn unused_for_30d(&self, now: i64) -> bool {
        now.saturating_sub(self.last_used_unix.unwrap_or(self.installed_at_unix)) >= 30 * DAY
    }
}
fn get<T: DeserializeOwned>(db: &Connection, key: &str) -> Result<Option<T>> {
    db.query_row("SELECT body FROM settings WHERE key=?", [key], |r| {
        r.get::<_, Vec<u8>>(0)
    })
    .optional()?
    .map(|b| Ok(from_canonical_cbor_strict(&b)?))
    .transpose()
}
fn put<T: Serialize>(db: &Connection, key: &str, value: &T) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO settings VALUES(?,?)",
        params![key, to_canonical_cbor(value)?],
    )?;
    Ok(())
}
fn quota(db: &Connection) -> Result<ModelStorageQuota> {
    let limit_bytes = get(db, "quota")?.unwrap_or_default();
    Ok(db.query_row(
        "SELECT coalesce(sum(bytes) FILTER(WHERE body IS NULL),0),coalesce(sum(bytes)
                FILTER(WHERE body IS NOT NULL),0) FROM storage",
        [],
        |r| {
            Ok(ModelStorageQuota {
                limit_bytes,
                reserved_bytes: r.get(0)?,
                installed_bytes: r.get(1)?,
            })
        },
    )?)
}
impl NodeState {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let db = connect(&dir.as_ref().join("node.sqlite"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS bindings(id TEXT PRIMARY KEY,body BLOB NOT NULL,superseded_at_unix INTEGER) STRICT;
 CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,body BLOB NOT NULL) STRICT;
 CREATE TABLE IF NOT EXISTS storage(id TEXT PRIMARY KEY,bytes INTEGER NOT NULL CHECK(bytes>0),body BLOB) STRICT;
 CREATE TABLE IF NOT EXISTS personal_metrics(request TEXT PRIMARY KEY,body BLOB NOT NULL) STRICT;")?;
        Ok(Self { db })
    }
    pub fn register_binding(&self, b: &EndpointBinding) -> Result<()> {
        self.db.execute(
            "INSERT INTO bindings VALUES(?,?,?)",
            params![
                b.binding_id.as_str(),
                to_canonical_cbor(b)?,
                b.superseded_at_unix
            ],
        )?;
        Ok(())
    }
    pub fn supersede_binding(&self, id: &BindingId, now: i64) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE bindings SET superseded_at_unix=?
                WHERE id=? AND superseded_at_unix IS NULL",
            params![now, id.as_str()],
        )? == 1)
    }
    pub fn binding(&self, id: &BindingId) -> Result<Option<EndpointBinding>> {
        let row = self
            .db
            .query_row(
                "SELECT body,superseded_at_unix FROM bindings WHERE id=?",
                [id.as_str()],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .optional()?;
        row.map(|(body, at)| {
            let mut b: EndpointBinding = from_canonical_cbor_strict(&body)?;
            b.superseded_at_unix = at;
            Ok(b)
        })
        .transpose()
    }
    pub fn resolve_binding(&self, id: &BindingId) -> Result<Option<EndpointBinding>> {
        let b = self.binding(id)?;
        if b.as_ref().is_some_and(EndpointBinding::is_superseded) {
            return Err(StoreError::Gone);
        }
        Ok(b)
    }
    pub fn set_policy(&self, id: &ComputeTargetId, p: &TargetModelPolicy) -> Result<()> {
        put(&self.db, &format!("policy/{id}"), p)
    }
    pub fn policy(&self, id: &ComputeTargetId) -> Result<Option<TargetModelPolicy>> {
        get(&self.db, &format!("policy/{id}"))
    }
    pub fn set_priority(&self, p: &PriorityTierConfig) -> Result<()> {
        put(&self.db, "priority", p)
    }
    pub fn priority(&self) -> Result<Option<PriorityTierConfig>> {
        get(&self.db, "priority")
    }
    pub fn set_quiet_hours(&self, s: &QuietHoursSchedule) -> Result<()> {
        s.validate()?;
        put(&self.db, "quiet", s)
    }
    pub fn quiet_hours(&self) -> Result<Option<QuietHoursSchedule>> {
        get(&self.db, "quiet")
    }
    pub fn storage_quota(&self) -> Result<ModelStorageQuota> {
        quota(&self.db)
    }
    pub fn set_storage_quota(&mut self, bytes: u64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let q = quota(&tx)?;
        if q.reserved_bytes + q.installed_bytes > bytes || bytes > i64::MAX as u64 {
            return Err(StoreError::Quota);
        }
        put(&tx, "quota", &bytes)?;
        tx.commit()?;
        Ok(())
    }
    pub fn reserve(&mut self, id: &str, bytes: u64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let q = quota(&tx)?;
        if bytes > q.limit_bytes - q.reserved_bytes - q.installed_bytes {
            return Err(StoreError::Quota);
        }
        tx.execute("INSERT INTO storage VALUES(?,?,NULL)", params![id, bytes])?;
        tx.commit()?;
        Ok(())
    }
    pub fn release(&self, id: &str) -> Result<bool> {
        Ok(self.db.execute("DELETE FROM storage WHERE id=?", [id])? == 1)
    }
    pub fn finish_install(
        &mut self,
        id: &str,
        target: &ComputeTargetId,
        m: &InstalledModel,
    ) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        if tx.execute(
            "UPDATE storage SET body=? WHERE id=? AND body IS NULL",
            params![to_canonical_cbor(m)?, id],
        )? == 0
        {
            return Err(StoreError::Invalid("missing reservation"));
        }
        let key = format!("policy/{target}");
        let mut p: TargetModelPolicy = get(&tx, &key)?.unwrap_or_default();
        if !p.pinned_installed.contains(&m.model_id) {
            p.pinned_installed.push(m.model_id.clone())
        }
        put(&tx, &key, &p)?;
        tx.commit()?;
        Ok(())
    }
    pub fn installed_model(&self, id: &str) -> Result<Option<InstalledModel>> {
        self.db
            .query_row(
                "SELECT body FROM storage WHERE id=? AND body IS NOT NULL",
                [id],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|b| Ok(from_canonical_cbor_strict(&b)?))
            .transpose()
    }
    pub fn mark_used(&mut self, id: &str, at: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(Immediate)?;
        let mut m: InstalledModel = from_canonical_cbor_strict(&tx.query_row(
            "SELECT body FROM storage WHERE id=?",
            [id],
            |r| r.get::<_, Vec<u8>>(0),
        )?)?;
        m.last_used_unix = m.last_used_unix.max(Some(at));
        tx.execute(
            "UPDATE storage SET body=? WHERE id=?",
            params![to_canonical_cbor(&m)?, id],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn record_personal_usage(&self, r: &UsageReceipt) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO personal_metrics VALUES(?,?)",
            params![r.request_id.as_str(), to_canonical_cbor(r)?],
        )?;
        Ok(())
    }
    pub fn personal_usage(&self) -> Result<Vec<UsageReceipt>> {
        self.db
            .prepare("SELECT body FROM personal_metrics")?
            .query_map([], |r| r.get::<_, Vec<u8>>(0))?
            .map(|b| Ok(from_canonical_cbor_strict(&b?)?))
            .collect()
    }
}
