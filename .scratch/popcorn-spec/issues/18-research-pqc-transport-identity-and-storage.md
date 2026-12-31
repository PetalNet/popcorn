# Evaluate Post-Quantum Cryptography (PQC) across transport, identity, delegations, and signed history

Type: research
Status: resolved

## Question

Popcorn now requires **Post-Quantum Cryptography (PQC)** across the entire system: P2P transport (Iroh/QUIC + mobile FFI), Member root identities, Node Delegations, Invite Tickets (including QR codes), Roster governance, and per-Collective signed availability/usage history.

Investigate against primary sources (NIST FIPS 203/204/205, IETF drafts, `iroh 1.7.0` / `quinn` / `rustls` / `aws-lc-rs` source, RustCrypto / `libcrux` / `pqcrypto` crates.io & docs.rs):

1. **PQC Transport in `iroh 1.7.0` / QUIC**:
   - Does `iroh 1.7.0` (and its `quinn` / `rustls` TLS 1.3 stack) support hybrid PQ key exchange (`X25519MLKEM768` / FIPS 203 ML-KEM-768) today, or can a custom `rustls` crypto provider (`aws-lc-rs` / `rustls-post-quantum`) be plugged into `iroh`?
   - What about peer authentication in QUIC TLS 1.3 (does `iroh` hardcode Ed25519 raw public keys in its TLS handshake / `EndpointId`, and if so, how can Popcorn layer PQ peer authentication on top of or inside the transport handshake across desktop + iOS/Android FFI)?
2. **PQC Signatures & Identity in Rust (Hybrid vs Pure)**:
   - Compare NIST FIPS 204 (**ML-DSA-44 / ML-DSA-65 / ML-DSA-87**), FIPS 205 (**SLH-DSA**), and **hybrid Ed25519 + ML-DSA-65** (e.g., IETF composite signatures) on key sizes, signature sizes, single-32-byte-seed derivation (for 24-word recovery phrases), signing/verification speed, and Rust crate maturity (`ml-dsa`, `fips204`, `libcrux-ml-dsa`, `aws-lc-rs`, `pqcrypto-mldsa`) across Linux, macOS, Windows, iOS, and Android.
3. **Storage, Bandwidth & QR-Code Impact**:
   - Ticket 01 sized raw availability logs at ~256 B/sample (33.75 MiB per 8-Node/2-Target Collective for 30 days). With ~2.4–3.3 KiB ML-DSA signatures, raw per-sample signing would inflate storage >10x. How should Popcorn keep storage bounded and compact (e.g., Merkle-batched signing per window/page, hash-chained commits signed periodically, or authenticated session channels)?
   - With ~1.3–2.0 KiB ML-DSA public keys and ~2.4–3.3 KiB signatures, how do **Invite Tickets** and Signal-style **Node pairing** stay QR-code-friendly (e.g., compact 32-byte hash commitments + PSK/PAKE over the PQ-encrypted Iroh channel)?
4. **Amendment Impact on Existing Decisions**:
   - Precisely identify what must change in [01-serverless-state-and-history.md](../../../docs/research/01-serverless-state-and-history.md), [02-p2p-nat-and-inference-transport.md](../../../docs/research/02-p2p-nat-and-inference-transport.md), [Ticket 06](./06-grilling-identity-collectives-and-trust.md), and [ADR-0001](../../../docs/adr/0001-local-ed25519-identity-delegations-and-roster-leases.md).

## Answer

Prototype **mandatory `X25519MLKEM768` key exchange in `iroh 1.7.0`**, **mutual `ML-DSA-65` authentication bound to each completed TLS connection's exporter** (treating Iroh's Ed25519 `EndpointId` strictly as a transport locator), **Collective-scoped `ML-DSA-65` roots derived from a 24-word (256-bit) recovery secret**, **146-byte QR commitment Invite Tickets**, and **hourly Merkle-batched signed history**.

- **Transport (`iroh 1.7.0`)**: `iroh 1.7.0` prefers `X25519MLKEM768` by default (`tls-ring-ml-kem` / `tls-aws-lc-rs`) but permits classical fallback; override `CryptoProvider` with a singleton `X25519MLKEM768` group, verify `HandshakeData`, disable 0-RTT early data, and gate all Popcorn traffic behind mutual exporter-bound `ML-DSA-65` authentication. (Requiring PQ peer auth *inside* TLS itself would require forking Iroh/Noq or replacing the transport.)
- **Identity & Recovery**: Derive distinct Collective-scoped `ML-DSA-65` roots (1,952 B pubkey, 3,309 B sig, 532 µs sign / 44 µs verify on Apple M4) from a single 256-bit (24-word) recovery secret (drop the 12-word option); hybrid RFC 10073 (`ML-DSA-65 + Ed25519`) costs only +32 B pubkey / +64 B sig.
- **Compact QR Codes**: A **146-byte binary QR** (fits Version 10-Q) carries a one-use secret + commitments to the Collective genesis and signed Invite Ticket; the joining Node fetches the full signed Invite Ticket over the PQ-protected connection. Same commitment pattern applies to Signal-style Node pairing.
- **Bounded SQLite History**: Per-sample `ML-DSA-65` signing inflates 30-day availability storage from 33.75 MiB to **461.56 MiB**; switching to **hourly Merkle-batched seals** (RFC 9162 §2.1, SHA-384) brings 30-day replicas down to **44.90 MiB** (1.33× baseline) and daily-bundled 90-day hourly forecast rows to **8.78 MiB** inside a **128 MiB** per-Collective disk budget.

**Full report & proposed amendments**: [18-pqc-transport-identity-and-storage.md](../../../docs/research/18-pqc-transport-identity-and-storage.md) (branch `research/pqc-transport-identity-and-storage`).
