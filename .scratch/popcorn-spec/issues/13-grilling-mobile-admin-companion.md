# Design Phase 2 iOS and Android mobile companion app for Node administration

Type: grilling
Status: resolved
Blocked by: 02, 06, 08

## Question

Design the Phase 2 iOS & Android mobile companion app:
1. How does the mobile app pair with a Member's identity and securely communicate directly with their own Nodes over cellular/Wi-Fi without a central server?
2. Which remote admin controls and views live in the mobile app (instant pause/evict VRAM, Quiet Hours overrides, live status & historical usage/forecasts, model allowlist & Phase 2 model request approvals)?
3. What cross-platform mobile architecture fits best alongside Popcorn's Rust core (e.g., Flutter / React Native / Swift+Kotlin with UniFFI Rust bindings) for battery efficiency and maintainability?

## Answer

### 1. Cross-Platform Architecture & Rust Integration
- **Flutter + `flutter_rust_bridge`** over the shared Rust core (`iroh 1.7.0` with mandatory `X25519MLKEM768` + mutual exporter-bound `ML-DSA-65` authentication): single UI codebase for iOS and Android aligned with Popcorn's RexPocket + Material 3 design system (`DESIGN.md`), keeping all PQC cryptography, QUIC/relay transport, and state validation inside Rust.

### 2. Pairing, Hardware-Backed Key Privilege & Biometric Guardrails
- **Default least-privilege pairing**: Scanning the **146-byte QR** from a desktop `Admin Device` issues a hardware-backed scoped **`Node Delegation` (`admin-remote` role, 90-day renewable)** stored in iOS Secure Enclave / Android StrongBox — no 24-word root secret on the phone by default.
- **Opt-in `Admin Device` promotion**: A Member may explicitly promote their phone to an `Admin Device` (encrypted root key gated by OS biometrics) if they want to issue `Invite Tickets` or sign Collective Roster governance votes from mobile.
- **Biometric split**:
  - **1-tap when unlocked** (zero friction): `Stop Now`, `Pause 2h`, `Quiet Hours` overrides, and `Accept & Download` for `Model Requests`.
  - **OS biometric confirmation required** (FaceID / Android `BiometricPrompt`): `Promote to Admin Device`, `Revoke Node Delegation`, `Issue Invite Ticket`, and Collective Roster removal votes.

### 3. Functional Scope (Remote Admin, Never Inference Serving)
- Full remote administration of a Member's own Nodes + Collective visibility:
  - Live running inference monitor + instant `Stop Now` (0s VRAM reap) / `Pause 2h` / `Resume`.
  - `Quiet Hours` & `Sharing Profile` adjustments.
  - `Usage & Activity` heatmaps, daily bars, and signed `Usage Receipt` reciprocity summaries.
  - 1,500-Node-scalable Collective availability browsing.
  - Phase 2 `Model Requests` inbox (1-click remote `Accept & Download` + submit outgoing requests) and per-Node `Model Storage Quota` / allowlist viewing.
  - 146-byte QR pairing & Invite Ticket scanner/generator.
- **Explicit boundary**: The phone never runs or serves local GGUF inference to Collectives.

### 4. Serverless Connectivity, Offline Commands & Thin Mobile Sync
- **Foreground-first PQC Iroh P2P + OS background refresh**: Connects directly (with stateless Iroh relay fallback on cellular/CGNAT) whenever the app opens, plus opportunistic OS background refresh — zero central push server and zero mandatory APNs/FCM metadata relay. Power users who want instant wake alerts can configure an optional self-hosted **`ntfy` / UnifiedPush webhook** fired directly by their own home Node.
- **Offline / sleeping home Node handling**: Display explicit `Offline / Sleeping` reachability state. Never queue `Stop Now` (an offline Node already holds zero VRAM). Allow a **short-TTL (15-minute) signed pending intent** for `Quiet Hours` updates or `Accept & Download` commands (optionally forwarded via another online `Household` Node acting as an encrypted own-Node mailbox), clearly distinguishing `Pending delivery` from `Applied`.
- **Thin mobile cache (≤16 MiB, Wi-Fi-preferred)**: Instead of mirroring 128 MiB/Collective SQLite replicas onto cellular devices, the mobile app queries the Member's own online home Nodes directly for live status, 7d/30d/90d usage rollups, and filtered matching `Model Requests`, falling back to direct PQC Collective peer queries only if all own Nodes are offline.
