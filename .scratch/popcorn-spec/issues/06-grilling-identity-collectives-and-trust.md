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

Locked in [ADR-0002](../../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md) (superseding [ADR-0001](../../../docs/adr/0001-local-ed25519-identity-delegations-and-roster-leases.md) after [Ticket 18](./18-research-pqc-transport-identity-and-storage.md)) and glossary terms added to [CONTEXT.md](../../../CONTEXT.md):

1. **Member Root Identity & Multi-Device Pairing (Local ML-DSA-65, Collective-Scoped Roots, ATProto-Extensible)**
   - **No ATProto dependency in core**: A local 256-bit (24-word) recovery secret (or encrypted keyfile; 12-word option dropped) on **Admin Devices** derives a distinct **ML-DSA-65** (FIPS 204) root key per Collective via HKDF. All identity, Roster, permission, and history state stays 100% local/private over PQC-protected Iroh connections.
   - **End-to-End Transport PQC**: Stock `iroh 1.7.0` with a custom `CryptoProvider` enforces mandatory `X25519MLKEM768` (no classical fallback, 0-RTT disabled) plus mutual exporter-bound `ML-DSA-65` authentication on stream 0 before any Popcorn data flows; Iroh's Ed25519 `EndpointId` acts strictly as a transport locator.
   - **Admin Devices vs Worker Nodes**: A Member's first device (and any explicitly promoted device, e.g., Phase 2 mobile phone) acts as an **Admin Device** storing the encrypted 256-bit recovery secret in OS Keychain / passphrase-locked storage. Ordinary Worker Nodes generate their own Collective-scoped `ML-DSA-65` + Iroh keys, pair via a compact **146-byte QR commitment** + channel-bound PQ exchange (optional 6-digit SAS comparison only; never enter the root recovery phrase on an ordinary Worker Node), and hold only scoped **Node Delegations** bound to their PQ key and exact `EndpointId`s.
   - **Delegation Lifecycle**: Hard **90-day maximum Node Delegation** lifetime (auto-renewed silently while an Admin Device is online so forgotten dormant Nodes expire cleanly) plus immediate signed **Node Delegation Revocation** broadcast from an Admin Device to all affected Collectives.
   - **Human-Friendly Profiles (ATProto Future Seam)**: Members never touch raw keys. Root-signed **Member Profiles** carry display name, optional avatar, friendly Node labels (e.g., `"Billy's 4090"` with hardware summary), local private nicknames/contacts, and an extensible `external_links` / aliases field so optional ATProto/Bluesky DID handle verification can be added later without key migration. Default Profile + Node labels auto-fill per Collective and are optionally overridable per Collective (e.g., `"Dad"` in Family vs `"Billy"` in Friends).
   - **Lost Root Key Recovery**: Primary backup is the 24-word recovery secret / encrypted keyfile. If permanently lost, the Member generates a fresh identity and existing Collective Members retire/replace the old key via >50% Collective governance (revoking affected grants and issuing fresh ones, or forking a fresh Collective in a 2-Member deadlock).

2. **Serverless Collective Governance, Invitations & Roster Leases**
   - **Configurable Roster Governance (set at Collective genesis)**: Default policy allows **any Member to invite and admit directly** (with optional N-voucher or >50% majority admission modes configurable at Collective creation) and requires a **strict >50% majority of Members (never Nodes)** to remove a Member, replace a lost key, or change policy (2-Member Collectives require both signatures). Any Node owner can **locally block** any peer immediately, overriding the Collective Roster with zero network coordination.
   - **Compact QR Invite Tickets**: Single-use, expiring **Invite Tickets** (default 48h; never passed via raw CLI argv flags). Because ML-DSA-65 keys/signatures exceed comfortable QR capacity, the QR code carries a **146-byte binary commitment** (Version 10-Q: one-use secret + commitments to the Collective genesis and signed Invite Ticket), and the joining Node fetches the full signed Invite Ticket from a reachable issuer Node over the PQ-protected connection. Frictionless by default, with an optional `"Confirm on Redeem"` toggle, pre-redemption inviter cancel, and a visible Collective audit log entry (`"Billy invited Dave"`).
   - **7-Day Renewable Roster Leases**: Online Members periodically sign fresh ML-DSA-65 Roster Lease renewals over the Roster revision and revocation-set digests (7-day default). If a Node stays partitioned past its Roster Lease, it pauses serving *other* Members in that Collective until re-synced (bounding stale access by a revoked Member). **Own Nodes are always exempt**, and if a local majority of a Collective is reachable on a Household LAN, the lease renews over LAN with zero internet.

3. **Multi-Collective Isolation ("Shades of Gray") & Local Priority Tiers**
   - **Strict Per-Collective Isolation**: Each Collective uses separate derived `ML-DSA-65` roots, Node signing keys, Iroh `EndpointId`s, authenticated connection pools, SQLite databases, and cryptographic aliases so overlapping Collectives cannot correlate each other.
   - **Household Tag**: Descriptive LAN/location grouping only; confers no implicit cross-Collective authorization.
   - **Local Priority Tiers**: Each Node owner ranks their own workloads and joined Collectives locally (e.g., `Own Nodes > Household/Family > Close Friends`) with optional per-Member overrides. Under contention, higher Priority Tiers win the next admission/queue slot without aborting peers mid-stream, plus an opt-in **"Own workloads preempt guests"** toggle that lets the owner's own Harness immediately drain/preempt lower-tier guest requests.
