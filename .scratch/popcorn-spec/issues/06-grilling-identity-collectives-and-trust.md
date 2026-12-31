# Define Member identity, multi-Collective membership, invitations, and key lifecycle

Type: grilling
Status: resolved
Blocked by: 01

## Question

With zero central server and no single admin:
1. How is a Member's cryptographic identity created, backed up, recovered, and linked across multiple Nodes and a mobile phone?
2. How are Collectives created, joined via invite, and left — and how are bad/compromised Nodes or revoked Members handled without a central admin?
3. How do multi-Collective membership rules ("shades of gray": e.g., Family vs Close Friends on the same Node), Household grouping tags, and optional local per-Collective / per-Member priority rules work?

## Answer

Locked in [ADR-0001](../../../docs/adr/0001-local-ed25519-identity-delegations-and-roster-leases.md) and glossary terms added to [CONTEXT.md](../../../CONTEXT.md):

1. **Member Root Identity & Multi-Device Pairing (Pure Local Ed25519, ATProto-Extensible)**
   - **No ATProto dependency in core**: Self-generated local Ed25519 root Member key backed up via a 12/24-word recovery phrase or encrypted keyfile. All identity, Roster, permission, and history state stays 100% local/private over Iroh.
   - **Admin Devices vs Worker Nodes**: A Member's first device (and any explicitly promoted device, e.g., Phase 2 mobile phone) acts as an **Admin Device** storing the encrypted Root Key in OS Keychain / passphrase-locked storage. Additional machines pair via Signal-style QR code / 6-digit SAS confirmation (or offline via recovery phrase) and hold only narrowly scoped **Node Delegations** — never the raw Root Key.
   - **Delegation Lifecycle**: Node Delegations are valid until explicitly revoked via a signed **Node Delegation Revocation** broadcast from an Admin Device to all affected Collectives, with an optional 90-day auto-renewal window when an Admin Device is online so forgotten dormant Nodes expire cleanly.
   - **Human-Friendly Profiles (ATProto Future Seam)**: Members never touch raw keys. Signed **Member Profiles** carry display name, optional avatar, friendly Node labels (e.g., `"Billy's 4090"` with hardware summary), local private nicknames/contacts, and an extensible `external_links` / aliases field so optional ATProto/Bluesky DID handle verification can be added later without key migration. Default Profile + Node labels auto-fill per Collective and are optionally overridable per Collective (e.g., `"Dad"` in Family vs `"Billy"` in Friends).
   - **Lost Root Key Recovery**: Primary backup is the recovery phrase/encrypted keyfile. If permanently lost, the Member generates a fresh identity and existing Collective Members retire/replace the old key via normal Collective governance (or fork a fresh Collective in a 2-Member deadlock).

2. **Serverless Collective Governance, Invitations & Roster Leases**
   - **Configurable Roster Governance (set at Collective genesis)**: Default policy allows **any Member to invite** (with an optional N-voucher/2-voucher mode) and requires a **strict >50% majority of Members (never Nodes)** to remove a Member or replace a lost key (2-Member Collectives require both signatures). Any Node owner can **locally block** any peer immediately, overriding the Collective Roster with zero network coordination.
   - **Out-of-Band Invite Tickets**: Single-use, expiring **Invite Tickets** (default 48h; delivered via QR code, copyable blob, or stdin import — never raw CLI argv flags) carrying Collective genesis hash, bootstrap peer hints, inviter signature, and one-time nonce. Frictionless by default, with an optional `"Confirm on Redeem"` toggle, instant pre-redemption inviter cancel, and a visible Collective audit log entry (`"Billy invited Dave"`).
   - **7-Day Renewable Roster Leases**: Online Members periodically sign fresh Roster Lease renewals (7-day default). If a Node stays partitioned past its Roster Lease, it pauses serving *other* Members in that Collective until re-synced (bounding stale access by a revoked Member). **Own Nodes are always exempt**, and if a local majority of a Collective is reachable on a Household LAN, the lease renews over LAN with zero internet.

3. **Multi-Collective Isolation ("Shades of Gray") & Local Priority Tiers**
   - **Strict Per-Collective Isolation**: Each Collective uses separate keys, SQLite databases, authorization contexts, and cryptographic aliases so overlapping Collectives cannot correlate each other.
   - **Household Tag**: Descriptive LAN/location grouping only; confers no implicit cross-Collective authorization.
   - **Local Priority Tiers**: Each Node owner ranks their own workloads and joined Collectives locally (e.g., `Own Nodes > Household/Family > Close Friends`) with optional per-Member overrides. Under contention, higher Priority Tiers win the next admission/queue slot without aborting peers mid-stream, plus an opt-in **"Own workloads preempt guests"** toggle that lets the owner's own Harness immediately drain/preempt lower-tier guest requests.
