---
status: superseded by ADR-0002
---

# Local Ed25519 Root Identity with Scoped Node Delegations and Roster Leases

Popcorn uses self-generated local Ed25519 root Member keys with Signal-style scoped **Node Delegations** and 7-day renewable **Roster Leases** synced strictly per Collective over Iroh, rather than AT Protocol DIDs/PDS repos or a consensus blockchain. This preserves Popcorn's zero-central-server, offline Household LAN, and strict per-Collective privacy invariants while leaving an extensible `external_links` field on signed **Member Profiles** so optional ATProto/Bluesky handle verification can be bolted on later without migrating keys or breaking Collectives.

## Considered Options

- **Native AT Protocol DIDs & PDS repos (Cocore-style)**: Rejected for core because it introduces hosted PDS and PLC directory dependencies, creates account-signup friction for non-CLI household Members, and defaults to publicly readable repos that leak Collective and home-network metadata.
- **BFT Consensus Blockchain (CometBFT / GRANDPA)**: Rejected because >2/3 online quorum requirements stall whenever a minority of household machines sleep.
- **Synced Master Key Across Every Node**: Rejected because compromising or losing a single desktop machine would expose the Member's root identity across every Collective.
- **Indefinite Offline Roster Trust (No Lease)**: Rejected because a partitioned Node could honor a revoked Member indefinitely; a 7-day auto-renewed Roster Lease bounds stale access while keeping own-Node traffic exempt and allowing LAN-only renewal whenever a local majority is reachable.

## Consequences

- First installed device (and any explicitly promoted device, such as a Member's phone) acts as an **Admin Device** storing the Root Key in OS Keychain / passphrase-locked storage; additional machines join as ordinary Worker Nodes holding only revocable Node Delegations (auto-renewed on a 90-day window when an Admin Device is online, or killed immediately via signed revocation).
- Every Collective maintains completely isolated keys, SQLite databases, and cryptographic aliases; human-friendly **Member Profiles** and Node labels (e.g., `"Billy's 4090"`) auto-populate per Collective and can be overridden per Collective.
- Optional ATProto/Bluesky DID linking remains a non-breaking additive feature via `external_links` on signed Member Profiles.
