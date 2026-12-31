---
status: accepted
---

# Post-Quantum ML-DSA-65 Identity, Mandatory X25519MLKEM768 Transport, and Batched History

Supersedes [ADR-0001](0001-local-ed25519-identity-delegations-and-roster-leases.md) to enforce end-to-end Post-Quantum Cryptography (PQC) across Popcorn. Each Member controls a local 256-bit (24-word) recovery secret on **Admin Devices** and derives a distinct **ML-DSA-65** (FIPS 204) root per Collective via HKDF. Every Node generates independent Collective-scoped ML-DSA-65 signing keys and Iroh transport keys, authorized by a root-signed **Node Delegation** capped at a hard 90-day maximum lifetime. All P2P connections run on stock `iroh 1.7.0` with a custom `CryptoProvider` enforcing **mandatory `X25519MLKEM768`** (zero classical fallback, 0-RTT disabled) plus **mutual exporter-bound `ML-DSA-65` authentication** on stream 0 before any Popcorn application data flows, treating Iroh's Ed25519 `EndpointId` strictly as a transport locator.

## Considered Options

- **Hybrid RFC 10073 (`ML-DSA-65 + Ed25519`) signatures**: Rejected for Phase 1 in favor of pure `ML-DSA-65` to keep a single NIST Category 3 key/signature format (1,952 B pubkey / 3,309 B signature, 532 µs sign / 44 µs verify on Apple M4) and clean single-seed recovery; composite suites remain a clean versioned upgrade path.
- **Forking Iroh/Noq for PQ authentication inside TLS 1.3**: Rejected for Phase 1 because stock `iroh 1.7.0` already enforces `X25519MLKEM768` confidentiality via `CryptoProvider`, and gating every stream behind mutual exporter-bound `ML-DSA-65` authentication prevents active Ed25519 impersonation from reaching any Popcorn data without maintaining a transport fork.
- **Per-sample `ML-DSA-65` signing of availability history**: Rejected because 3,309-byte signatures inflate 30-day availability replicas from 33.75 MiB to **461.56 MiB** (13.68×); hourly Merkle-batched seals (RFC 9162 §2.1, SHA-384) bring 30-day replicas back to **44.90 MiB** (1.33× baseline) and daily-bundled 90-day forecast rows to **8.78 MiB**.
- **Mandatory >50% majority for every invite admission**: Kept configurable per Collective at genesis (default: any Member can invite and admit directly, optional N-voucher/majority mode, strict >50% majority for removal and lost-key replacement, plus instant local Node-owner block).

## Consequences

- **Recovery & pairing**: 24-word (256-bit) recovery secret only (12-word option dropped). Ordinary Worker Nodes never store the root secret and pair via a compact **146-byte binary QR commitment** (Version 10-Q) + channel-bound PQ exchange (optional 6-digit SAS comparison only, never standalone PAKE).
- **Invite Tickets**: Delivered via a **146-byte binary QR commitment** + one-use secret (48h expiry), with the joining Node fetching the full signed Invite Ticket over the PQ-protected connection.
- **Delegations & Roster Leases**: Hard **90-day max Node Delegation** (auto-renewed while an Admin Device is online, plus immediate signed revocation); 7-day majority-renewed **Roster Leases** over the Roster and revocation-set digests (own Nodes exempt; LAN-renewable).
- **Storage & relay bounds**: Start with a **128 MiB** per-Collective SQLite budget (16 MiB governance, 24 MiB WAL/temp, 88 MiB history/indexes). Self-hosted WAN relays must terminate hybrid-capable TLS (`X25519MLKEM768`) since Iroh's custom `CryptoProvider` applies to relay HTTPS as well.
- **ATProto seam preserved**: Signed Collective-scoped **Member Profiles** retain an extensible `external_links` field for future optional ATProto/Bluesky DID verification without breaking PQ keys or Collectives.
