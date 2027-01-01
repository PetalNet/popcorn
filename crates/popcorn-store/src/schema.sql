CREATE TABLE IF NOT EXISTS metadata(
    id INTEGER PRIMARY KEY CHECK(id=1),
    collective BLOB NOT NULL,
    truncated INTEGER DEFAULT 0,
    replicas INTEGER DEFAULT 1
) STRICT;
CREATE TABLE IF NOT EXISTS genesis(
    id INTEGER PRIMARY KEY CHECK(id=1),
    body BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS roster_revisions(
    revision INTEGER PRIMARY KEY,
    body BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS roster_leases(
    revision INTEGER,
    seq INTEGER,
    body BLOB NOT NULL,
    PRIMARY KEY(revision,seq)
) STRICT;
CREATE TABLE IF NOT EXISTS delegations(
    writer BLOB,
    serial INTEGER,
    body BLOB NOT NULL,
    PRIMARY KEY(writer,serial)
) STRICT;
CREATE TABLE IF NOT EXISTS revocations(
    writer BLOB,
    serial INTEGER,
    body BLOB NOT NULL,
    PRIMARY KEY(writer,serial)
) STRICT;
CREATE TABLE IF NOT EXISTS local_blocks(
    member BLOB PRIMARY KEY
) STRICT;
CREATE TABLE IF NOT EXISTS member_profiles(
    member BLOB PRIMARY KEY,
    revision INTEGER NOT NULL,
    body BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS invite_tickets(
    nonce BLOB PRIMARY KEY,
    body BLOB NOT NULL,
    expires INTEGER NOT NULL,
    claimant BLOB,
    status TEXT NOT NULL CHECK(status IN ('issued','pending','redeemed','cancelled'))
) STRICT;
CREATE TABLE IF NOT EXISTS audit_log(
    at INTEGER NOT NULL,
    message TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS staged_leaves(
    writer BLOB,
    epoch INTEGER,
    seq INTEGER,
    at INTEGER NOT NULL,
    leaf BLOB NOT NULL,
    request TEXT,
    role INTEGER,
    PRIMARY KEY(writer,epoch,seq),
    UNIQUE(request,role)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS writer_heads(
    writer BLOB,
    epoch INTEGER,
    last_seq INTEGER NOT NULL,
    digest BLOB NOT NULL,
    PRIMARY KEY(writer,epoch)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS batches(
    id INTEGER PRIMARY KEY,
    writer BLOB NOT NULL,
    epoch INTEGER NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq INTEGER NOT NULL,
    ends INTEGER NOT NULL,
    seal BLOB NOT NULL,
    UNIQUE(writer,epoch,first_seq)
) STRICT;
CREATE INDEX IF NOT EXISTS batch_age ON batches(ends);
CREATE TABLE IF NOT EXISTS verified_leaves(
    batch INTEGER REFERENCES batches ON DELETE CASCADE,
    seq INTEGER,
    at INTEGER NOT NULL,
    leaf BLOB NOT NULL,
    target TEXT,
    state INTEGER CHECK(state BETWEEN 0 AND 4),
    request TEXT,
    role INTEGER,
    transition INTEGER NOT NULL,
    PRIMARY KEY(batch,seq)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS receipt_role ON verified_leaves(request,role) WHERE request IS NOT NULL;
CREATE TABLE IF NOT EXISTS quarantined_forks(
    digest BLOB PRIMARY KEY,
    seal BLOB NOT NULL,
    leaves BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS hourly_availability_summaries(
    writer BLOB,
    target TEXT,
    bucket INTEGER,
    state INTEGER,
    n INTEGER NOT NULL,
    PRIMARY KEY(writer,target,bucket,state)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS daily_totals(
    writer BLOB,
    target TEXT,
    bucket INTEGER,
    state INTEGER,
    n INTEGER NOT NULL,
    PRIMARY KEY(writer,target,bucket,state)
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS model_requests(
    id TEXT PRIMARY KEY,
    member BLOB NOT NULL,
    expires INTEGER NOT NULL,
    open INTEGER NOT NULL,
    body BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS muted_members(
    member BLOB PRIMARY KEY
) STRICT;
CREATE TABLE IF NOT EXISTS claims(
    request TEXT REFERENCES model_requests ON DELETE CASCADE,
    node BLOB,
    issued INTEGER NOT NULL,
    expires INTEGER NOT NULL,
    body BLOB NOT NULL,
    PRIMARY KEY(request,node)
) STRICT;
CREATE TABLE IF NOT EXISTS notifications(
    day TEXT PRIMARY KEY,
    n INTEGER NOT NULL
) STRICT;
