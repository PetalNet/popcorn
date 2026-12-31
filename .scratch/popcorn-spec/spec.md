# Popcorn — Phased Product & Architecture Specification

**Status**: Ratified (Ready for `/to-tickets` and Phase 1 Implementation)  
**Canonical Glossary**: [CONTEXT.md](../../CONTEXT.md)  
**Accepted ADR**: [ADR-0002 — Post-Quantum Identity, Transport & Batched History](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md)  
**Design System**: [DESIGN.md](../../DESIGN.md) · [PRODUCT.md](../../PRODUCT.md)  
**Feasibility Research**: [Combined Feasibility Report](../../docs/research/00-combined-feasibility-report.md) (`docs/research/01`–`05`, `16`–`18`)  
**UI Prototype Reference**: Branch `prototype/desktop-ui-and-harness-ux` (`prototype/popcorn-ui-prototype.html`)

---

## 1. Product Vision & Hard Invariants

**Popcorn** is a cross-platform, ultra-memory-efficient peer-to-peer home AI inference sharing system that lets invite-only trusted **Collectives** pool idle local compute across machines — without a central control plane, without a single administrator, and without an automatic router.

### Non-Negotiable Invariants
1. **Zero central server & no single admin**: Every Collective is self-governed by its Members. Stateless NAT hole-punching helpers (STUN, optional self-/community-hosted Iroh/DERP-style relays) are permitted strictly as blind transport fallbacks behind symmetric NAT/CGNAT or cellular networks, holding zero application state or administrative authority.
2. **Never a router**: Popcorn exposes live truth and immutable **1:1 `Endpoint Bindings`** (`http://127.0.0.1:7410/e/<binding_id>/v1`) mapped to exactly one `(Collective, Node, Compute Target, model revision)`. Arbitrary concurrent **Harnesses** (Claude Code, OpenCode, Codex CLI) or OpenAI SDK clients explicitly choose exact Nodes — never hidden behind a shared gateway, never auto-retrying or silently substituting models.
3. **Hardware owner always wins**: Sitting down at your computer, launching a fullscreen game, hitting **Quiet Hours**, or clicking **Stop Now** takes immediate precedence over every Collective and Harness, relinquishing VRAM cleanly and surfacing explicit interruptions.
4. **End-to-end Post-Quantum Cryptography (PQC)**: Mandatory `X25519MLKEM768` transport key exchange on `iroh 1.7.0` + mutual exporter-bound `ML-DSA-65` authentication; Collective-scoped `ML-DSA-65` Member/Node identities derived from a single 24-word (256-bit) recovery secret; 146-byte QR commitments; hourly Merkle-batched `ML-DSA-65` signed history ([ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md)).
5. **Invite-only trusted Collectives & strict isolation**: A single Node may belong to multiple Collectives simultaneously ("shades of gray") with zero cross-Collective correlation — separate derived keys, `EndpointId`s, connection pools, SQLite databases, and cross-Collective busyness masked as `paused`.
6. **Zero-retention prompt privacy**: Prompts, completions, and generated media live strictly in volatile RAM/VRAM during inference and are never written to disk, local logs, SQLite, or `Usage Receipts`.
7. **Social reciprocity without credit lockouts**: Paired signed `Usage Receipts` expose transparent contribute-vs-consume history alongside local **Priority Tiers** — never hard token/credit paywalls.
8. **Zero-CLI accessibility + CLI/MCP power**: Non-technical household Members install a pure-Rust native desktop app (**GPUI** via `zed-industries/gpui` + **`gpui-kit`** via `longbridge/gpui-kit` — zero WebView, never opening an external web browser) and never touch raw cryptographic keys or terminals, while developers get full CLI and lean 3-tool MCP parity.

---

## 2. Canonical Domain Model

All implementation crates, schemas, CLI flags, MCP fields, and UI copy MUST use the exact terminology defined in [CONTEXT.md](../../CONTEXT.md):

| Concept | Role |
|---|---|
| `Collective` | Invite-only serverless P2P sharing group with its own isolated keys, Roster, and SQLite replica. |
| `Member` | Human participant with a root recovery secret deriving Collective-scoped `ML-DSA-65` identities. |
| `Household` | Optional descriptive LAN/location grouping tag (confers no implicit cross-Collective authorization). |
| `Node` | Lightweight Rust daemon on one machine managing hardware profiling, storage, scheduling, and runtimes. |
| `Compute Target` | Individual execution path on a Node (discrete GPU, Apple unified GPU, NPU, CPU) scheduled independently. |
| `Harness` | External AI client/orchestrator (Claude Code, OpenCode, Codex CLI, SDK script) choosing explicit endpoints. |
| `Admin Device` | Member's first or explicitly promoted device holding the encrypted 24-word root secret. |
| `Node Delegation` | Narrowly scoped, revocable, max-90-day cryptographic grant authorizing a Worker Node or mobile device. |
| `Roster` / `Roster Lease` | Collectively governed Member list + 7-day renewable endorsement bounding offline/partitioned trust. |
| `Priority Tier` | Local Node-owner ranking ordering own workloads and joined Collectives during contention. |
| `Member Profile` | Root-signed display name, optional avatar, friendly Node labels, and ATProto-extensible `external_links`. |
| `Invite Ticket` | Single-use, expiring (48h default) admission artifact transported via 146-byte QR commitment + PQ fetch. |
| `Availability Offer` | Ephemeral (30s renewal / 90s expiry) readiness advertisement of Target state, models, queue, and Quiet Hours. |
| `Usage Receipt` | Independently sealed provider + consumer metadata record (compute-seconds, tokens, outcome — zero prompts). |
| `Availability Forecast` | Locally computed future availability combining declared Quiet Hours with weighted hour-of-week history. |
| `Quiet Hours` | Fail-closed weekly recurring time windows when a Node is off-limits to Collectives. |
| `Sharing Profile` | Per-Target mode (`Auto`, `Dedicated`, `Manual`) controlling whether OS idle/game/power signals gate lending. |
| `Model Storage Quota` | Hard Member-defined disk ceiling enforced via upfront byte reservations across weights, partials, and runtimes. |
| `Endpoint Binding` | Immutable local 1:1 loopback URL (`/e/<binding_id>/v1`) bound to one `(Collective, Node, Target, model revision)`. |
| `Capability Canary` | Startup runtime probe verifying real support for `chat`, `stream`, `tools`, `json_schema`, `vision`. |
| `Model Catalog` / `Model Descriptor` | Pluggable model sources resolving to one canonical SHA-256-pinned descriptor for fit checks, downloads, and requests. |
| `Model Request` / `Fulfillment Claim` | Phase 2 Collective-scoped ranked model/family proposal + short-lived soft lease preventing duplicate downloads. |

---

## 3. Phase 1 — Buildable MVP Core

Phase 1 delivers the complete, usable peer-to-peer home inference sharing network across macOS, Windows, and Linux.

### 3.1 Cryptography, Identity & Multi-Collective Governance ([Ticket 06](./issues/06-grilling-identity-collectives-and-trust.md), [Ticket 18](./issues/18-research-pqc-transport-identity-and-storage.md), [ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md))
- **Root Identity**: A 256-bit (24-word) recovery secret (or passphrase-encrypted keyfile) lives strictly on **Admin Devices** (OS Keychain / encrypted keystore) and derives an independent **ML-DSA-65** (FIPS 204) root keypair per Collective via HKDF.
- **Transport Security**: Stock `iroh 1.7.0` (`tls-aws-lc-rs`, `rustls 0.23.46`, `aws-lc-rs 1.19.0`) configured with a singleton `CryptoProvider` enforcing **mandatory `X25519MLKEM768`** (classical-only key exchange disabled; 0-RTT early data disabled; verified post-handshake via `noq::crypto::rustls::HandshakeData`). Because Iroh hardcodes Ed25519 `EndpointId`s in TLS, Popcorn treats `EndpointId` strictly as a transport locator and gates stream 0 behind **mutual exporter-bound `ML-DSA-65` authentication** before releasing any Popcorn frame.
- **Worker Node Pairing & Delegations**: Worker Nodes generate local Collective-scoped `ML-DSA-65` + Iroh keys and pair with an Admin Device via a **146-byte QR commitment** (Version 10-Q) + PQ-protected exchange (optional 6-digit SAS verification; never enter the 24-word phrase on a Worker Node). `Node Delegations` carry a **hard 90-day maximum lifetime** (silently auto-renewed while an Admin Device is online) and support immediate signed revocation broadcasts.
- **Collective Governance & Invitations**:
  - Configurable at Collective genesis: default allows **any Member to invite directly** (optional N-voucher or `>50%` admission modes); **strict `>50%` Member majority** (never Node count; 2-Member Collectives require both) to remove a Member, replace a lost root key, or amend policy.
  - Any Node owner can **locally block** any peer immediately, overriding the Collective Roster locally.
  - Single-use, expiring (48h default) **Invite Tickets** use a **146-byte QR commitment** (never passed in raw CLI argv); joining Nodes fetch the full signed ticket over a PQ-protected Iroh stream. Optional `"Confirm on Redeem"`, pre-redemption cancel, and visible audit entry (`"Billy invited Dave"`).
  - **7-day renewable `Roster Leases`**: Online Members periodically co-sign Roster + revocation-set digests. Nodes partitioned past their lease pause serving *other* Members until re-synced (**own Nodes always exempt**; local majority on a Household LAN renews offline without internet).
- **Profiles & ATProto Seam**: Signed `Member Profiles` store display name, optional avatar, friendly Node labels (per-Collective overridable), and an extensible `external_links` field so optional ATProto/Bluesky DID handle verification can bolt on later without key migration.
- **Multi-Collective Isolation & Priority Tiers**: Separate derived keys, `EndpointId`s, connection pools, and SQLite databases per Collective. Local **Priority Tiers** (e.g., `Own Nodes > Family > Close Friends`, plus per-Member overrides) govern contention; opt-in `"Own workloads preempt guests"` lets the owner's own Harness immediately drain guest jobs.

### 3.2 Serverless State, History, Reciprocity & Forecasting ([Ticket 01](./issues/01-research-serverless-state-and-history.md), [Ticket 07](./issues/07-grilling-state-sync-and-availability-history.md))
- **Ephemeral `Availability Offers`**: Delivered over PQC sessions (30s renewal, 90s expiry; never persisted in SQLite) carrying Collective-local alias, Compute Target, installed vs resident (`loaded`/`cold`) models, `WorkloadKind`, verified `Capability Canary` flags, `policy_filtered` flag, queue depth, `start_s`/`tok_s` + `basis`, `quiet_in_s`, and `next_open_s`.
- **5-State Privacy-Preserving History**: 5-minute coverage samples + state transitions across `offered`, `busy` (*this* Collective only), `quiet`, `paused` (owner active/gaming/manual — never naming apps/games), and `unknown` (offline/sleeping). When serving Collective A, Collective B sees `paused` in both live offers and durable history.
- **Paired `Usage Receipts`**: Independently sealed by provider and consumer sharing `request_id`, recording `compute_seconds`, `input_tokens`/`output_tokens` (tagged `measured`/`estimated`/`missing`), request count, and outcome (`completed`/`preempted`/`failed`). Own-to-own traffic is excluded from Collective receipts. UI shows **Confirmed** paired totals (±5% tolerance) as headline, unilateral receipts as **Pending**, and disagreements as **Disputed** — zero hard credit lockouts.
- **Bounded Storage & Hourly Merkle Batches**: **128 MiB/Collective** SQLite WAL cap (16 MiB governance reserve, 24 MiB WAL/compaction, 88 MiB history/indexes):
  - **30 days** raw 5-min samples + `Usage Receipts` sealed into **hourly RFC 9162 §2.1 SHA-384 Merkle batches signed with `ML-DSA-65`** (~44.90 MiB/replica baseline).
  - **90 days** daily-bundled hourly availability summaries (~8.78 MiB/replica).
  - **13 months** daily totals (~1–2 MiB).
  - Opportunistic anti-entropy peer sync via per-writer head vectors; strict deduplication on `(writer, epoch, seq)`; competing-fork quarantine; explicit coverage/truncation indicators.
- **Local `Availability Forecasts` & Telemetry**: Declared `Quiet Hours` (`0%`) + recency-weighted hour-of-week empirical probability (last 4–8 weeks, UTC + local offset, DST-safe), suppressing predictions with `<3 observed weeks` (`unknown`). `start_s`/`tok_s` populated from observed real-request EWMA (`basis: "recent"`) plus an optional idle 2s micro-benchmark on install (`basis: "bench"`); never fabricated from hardware specs.

### 3.3 Inference Runtime, Scheduling & User-First VRAM Preemption ([Ticket 03](./issues/03-research-inference-runtime-and-vram-preemption.md), [Ticket 08](./issues/08-grilling-node-scheduling-vram-and-preemption.md))
- **Runtime Supervision**: One supervised, single-model `llama-server` (`llama.cpp`) child process per active Compute Target (`--cache-ram 0`), supporting Metal (Apple Silicon), CUDA (NVIDIA, with automatic Vulkan fallback if driver mismatches), Vulkan (AMD/NVIDIA), and opt-in CPU (disabled by default; ROCm qualified separately). Every load carries a monotonic `loadGen` ID invalidated *before* cancellation to prevent late startup races.
- **Per-Target `Sharing Profiles`**: `Auto` (default for interactive desktops/laptops; requires fresh OS idle evidence, AC power, normal thermals, no fullscreen/GameMode/watchlist hit, outside Quiet Hours), `Dedicated` (headless servers/Mac minis; always-on outside Quiet Hours), and `Manual`. Node-wide **Quiet Hours** and **Manual Pause / Stop Now** override every Target and Collective.
- **Tiered Preemption & Anti-Thrashing**:
  - Starts **paused** on boot until fresh checks pass.
  - **Gentle OS wake**: Close admissions immediately, drain active LLM completion up to **15s** (default), then abort and reap the child process tree (Unix process group `SIGTERM` → `SIGKILL`; Windows Job Object kill-on-close).
  - **Fullscreen game / watchlist app / Manual `Stop Now`**: **0s immediate hard abort & reap** to reclaim VRAM instantly.
  - **Quiet Hours boundary**: Reject new admissions whose estimated runtime exceeds `quiet_in_s`; hard-evict at exact boundary.
  - **Defaults**: 5m idle threshold, 10m warm-idle hold (then unload), optional 3s brief-bump filter, 2m post-return cooldown, AC-only on battery devices, OS thermal veto, opt-in AC desktop keep-awake (default OFF on laptops). No Phase 1 mid-stream KV-cache pause/resume.
- **Memory & Disk Protection**: Physical memory pools tracked once (never double-counting CUDA+Vulkan or CPU+Metal). Defaults: **≥25% or ≥8 GiB free** on Apple unified memory (capped below `recommendedMaxWorkingSetSize`); **≥1 GiB free** on discrete GPUs; reject silent CPU spill or context truncation. **Model Storage Quota** enforces upfront byte reservations across weights, partial downloads, and accelerator binaries; pinned models are never silently deleted.

### 3.4 Non-Routed 1:1 OpenAI Endpoints, CLI & MCP Contract ([Ticket 05](./issues/05-research-harness-mcp-and-openai-surface.md), [Ticket 09](./issues/09-grilling-direct-endpoints-and-harness-contract.md))
- **Immutable 1:1 Loopback Bindings**: Single local loopback listener (`127.0.0.1:7410`) serving opaque paths `/e/<binding_id>/v1` (plus on-demand `popcorn bind --port <N> <binding_id>` aliases for path-stripping clients). Model revision change or removal returns HTTP `410 Gone` (`binding_superseded`) and mints a fresh `binding_id`.
- **Loopback Security**: Per-user local bearer token in `0600` config / OS Keychain (`POPCORN_LOCAL_TOKEN`, never echoed into MCP results) + strict `Host: 127.0.0.1:*` and reject-`Origin` validation.
- **Cold Load, Admission & Canaries**: Targeting an idle `cold` binding auto-loads the model on demand with SSE keep-alives (**60s** timeout); active-other-model targets return HTTP `409`/`503` immediately. **1 running + 1 cancellable wait slot** per Compute Target ordered by Priority Tier (excess returns HTTP `429 queue_full`, zero receipts). Startup **`Capability Canaries`** verify `chat`, `stream`, `tools`, `json_schema`, `vision`, and `max_context_tokens`; unsupported requests fail fast with HTTP `400 unsupported_capability`.
- **Typed Interruption Contract**: HTTP/SSE emits a typed error event (`node_preempted`, `quiet_hours`, `peer_disconnected`) and closes **without** `[DONE]`. MCP/CLI returns `{ "status": "interrupted", "reason": "...", "partial_text": "...", "usage": {...} }` so the Harness explicitly decides next steps. SDK guidance mandates `max_retries=0`.
- **Lean MCP & CLI**:
  - `popcorn mcp` (stdio): strictly **3 tools** — `popcorn_availability` (compact columnar snapshot + optional `horizon_s`), `popcorn_endpoint_info`, and `popcorn_chat`.
  - CLI parity: `popcorn init`, `popcorn status`, `popcorn availability`, `popcorn endpoint`, `popcorn chat`, `popcorn bind`, and **`popcorn opencode export`** generating explicit per-binding OpenCode providers (e.g., `billy-4090/qwen2.5-coder-32b`).

### 3.5 Zero-CLI Onboarding, Pluggable Catalogs & GPUI Native Desktop App ([Ticket 04](./issues/04-idle-detection-and-desktop-ui.md), [Ticket 10](./issues/10-grilling-onboarding-and-hardware-profiling.md), [Ticket 11](./issues/11-prototype-desktop-ui-and-harness-ux.md))
- **Collective-Aware 5-Step Onboarding (`popcorn init` parity)**: (1) Create Member (24-word backup) or 146B QR Worker pairing → (2) Auto hardware scan, Node label, `Sharing Profile`, `Quiet Hours`, auto-fetched SHA-256-verified GPU backend + 1s self-test → (3) Create or join Collective via 146B QR `Invite Ticket` → (4) `Model Storage Quota` + starter models highlighting what the joined Collective already uses → (5) Optional 1-click Harness linking (`claude`, `opencode`, `codex` config diff + backup + starter prompt snippet) or Skip.
- **Pluggable `Model Catalogs`**: Bundled signed starter catalog, live Hugging Face GGUF browser, custom/Collective-subscribed JSON catalogs, and local `.gguf` import — all resolving to canonical SHA-256 `Model Descriptors`, scored `Great Fit` / `Tight Fit` / `Won't Fit` per Target, stored in per-Target `pinned_installed` / `allowed` / `blocked` lists, downloaded via resumable SHA-256-verified atomic staging.
- **Native Desktop App (GPUI + `gpui-kit` — Pure Rust, Zero WebView, Zero Browser Launch)**:
  - Standalone **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) GPU-accelerated native desktop window + OS system tray sharing the same Rust workspace and types directly with the in-session Rust Node daemon (zero WebView overhead, zero IPC serialization bloat, never launching an external web browser). Closing the window tears down the GPUI window surface while keeping the Rust Node and system tray resident.
  - **Validated 4-Page Information Architecture** ([DESIGN.md](../../DESIGN.md), RexPocket + Material 3): `Home` (My-Device-first rail with ONLY own Nodes, live running inference + `Pause 2h` / `Stop Now`, `My Collectives` summary rows + QR Invite Ticket, Quick Controls), `Usage` (confirmed reciprocity metrics, 7×24 heatmap with Quiet Hours & 2h mobile buckets, Contributed vs. Consumed bars, recent runs), `Endpoints` (1,500-Node-scalable model-aggregated search resolving to interactive 1:1 `/e/<id>/v1` bindings + MCP/CLI previews), and `Models` (per-device unified `0–120 GB` `Model Storage Quota`, Collective Requests inbox/composer, pluggable catalogs, Allow/Block policy seam).
- **Cross-Platform Graphical-Session Packaging & Serverless Updates**:
  - macOS notarized `.dmg` + `LaunchAgent`; Windows `.msi` (WiX) + user-session autostart; Linux `.deb` / AppImage + `systemd --user` unit (keeping the Node in the graphical session for OS idle/fullscreen detection).
  - Opt-in self-updater reading **ML-DSA-65-signed** release manifests from static release mirrors (e.g., GitHub Releases) with user confirmation — zero central runtime dependency; Nodes operate indefinitely if mirrors are unreachable.

---

## 4. Phase 2 — Network-Wide Model Requests & Mobile Companion

Phase 2 builds directly on Phase 1's canonical `Model Descriptors`, per-Target policy lists, and PQC Iroh transport with zero breaking schema migrations.

### 4.1 Network-Wide Model & Model-Family Request Workflow ([Ticket 12](./issues/12-grilling-model-request-workflow.md))
- **Signed `Model Request`**: Collective-scoped (`ML-DSA-65`-signed, never auto-fanned across Collectives) carrying a **ranked candidate list** of canonical `Model Descriptors` (1 exact model or 5–10 distillations/quantizations from any catalog), `desired_node_count` (default `1`, max `5`), and `ttl` (default `14 days`, auto-closing when fulfilled or cancelled). Receiving Nodes enforce a local cap of **max 5 active open requests per Member per Collective** + `Mute Member Requests`.
- **Hardware-Filtered Calm Notifications**: In-app badge/inbox shows fitting requests; optional OS/mobile alerts fire ONLY for `Great Fit` candidates fitting remaining `Model Storage Quota` (not already installed/blocked, not yet fulfilled), respecting `Quiet Hours` and a **3/day** cap.
- **Anti-Thundering-Herd `Fulfillment Claim`**: 1-click **Accept & Download** pre-selects the highest-ranked `Great Fit` variant (with picker + explicit non-starter source provenance badge), reserves quota bytes, broadcasts a signed short-lived **`Fulfillment Claim`** (30m lease refreshed during download), and performs a ~2s jittered check before downloading. Once `active_claims + hosting >= desired_node_count`, peer UIs flip to `Already claimed (N/M)` with an optional `Install anyway` override.
- **Download Source, Household LAN Seeding & Retention**: Pulls from verified upstream HTTPS/HF URLs by default, with optional **non-relayed Household LAN peer transfer** (strictly bounded, SHA-256 verified) when another Node on the same LAN already holds the exact hash (full WAN P2P seeding is excluded to protect residential upload caps). Accepted models are stored as **`pinned_installed`** with provenance (`Requested by <Member> (<Collective>)`) and an informational `Unused for 30d` cleanup hint.

### 4.2 iOS & Android Mobile Companion App ([Ticket 13](./issues/13-grilling-mobile-admin-companion.md))
- **Architecture**: **Flutter + `flutter_rust_bridge`** over the shared PQC Iroh Rust core, sharing Popcorn's [DESIGN.md](../../DESIGN.md) RexPocket + Material 3 design system.
- **Pairing, Privilege & Biometrics**: Scanning a 146-byte QR from a desktop `Admin Device` issues a hardware-backed scoped **`Node Delegation` (`admin-remote`, 90d renewable)** in iOS Secure Enclave / Android StrongBox (no root seed on the phone by default), with an explicit biometric-gated **Promote to `Admin Device`** option. 1-tap when unlocked for `Stop Now`, `Pause 2h`, `Quiet Hours`, and `Accept & Download`; OS biometrics (`FaceID` / `BiometricPrompt`) required for Admin promotion, Delegation revocation, Invite Tickets, and Collective Roster votes.
- **Scope**: Full remote own-Node administration (live inference monitor, `Stop Now`/`Pause 2h`, `Quiet Hours`, `Usage` heatmaps/receipts, 1,500-Node Collective search, `Model Requests` remote accept/submit, 146B QR pairing/invites) — **phones never serve local inference**.
- **Serverless Connectivity & Thin Sync**: Foreground-first PQC Iroh P2P (with stateless relay fallback on cellular) + OS background refresh (zero central APNs/FCM server), plus optional self-hosted **`ntfy` / UnifiedPush webhook** fired directly by a Member's own home Node. Displays explicit `Offline / Sleeping` state, never queues `Stop Now`, supports **15-minute short-TTL signed intents** for `Quiet Hours` / `Accept & Download` (optionally relayed via another online Household Node as an encrypted own-Node mailbox), and caps mobile cache at **≤16 MiB** (Wi-Fi-preferred, querying own online home Nodes first).

---

## 5. Phase 3 — Non-LLM Workloads & Security Policies ([Ticket 14](./issues/14-grilling-phase3-workloads-and-policy.md))

- **Non-LLM Workloads (`WorkloadKind` Seam)**: Generalizes Phase 1's `WorkloadKind` trait (`chat_completions`, `embeddings`, `image_generation` e.g. `stable-diffusion.cpp`/Flux/SDXL, `audio_transcription`) on the exact same 1:1 `/e/<binding_id>/v1/*` OpenAI-standard sub-paths (`/v1/images/generations`, `/v1/embeddings`, `/v1/audio/transcriptions`), each backed by its own supervised single-model worker child per Compute Target.
- **Workload-Aware Preemption**: On gentle OS wake, atomic non-streaming workloads (`image_generation`) immediately close new admissions and receive a configurable finish grace (default **45s**, vs 15s for streaming LLMs) so in-flight images complete cleanly; **fullscreen game detection and Manual `Stop Now` unconditionally hard-reap in 0s** regardless of workload.
- **Layered Security Policies & Transparent Filtering**:
  - Builds on Phase 1–2 per-Target & per-Collective model/workload/tag allowlists/blocklists and hard resource caps (max tokens, steps, resolution).
  - Adds an optional Phase 3 local, **zero-log policy classifier hook** evaluating prompts/outputs strictly in volatile memory and returning typed `policy_rejected` errors (never silently mutating output). Disabled by default; whenever enabled, the Node MUST advertise `policy_filtered: true` in its `Availability Offers`.

---

## 6. Architectural Seams Built in Phase 1

To prevent rewrites in Phases 2 and 3, Phase 1 MUST include these lightweight schema/trait hooks from day one:
1. `Model Descriptor` carries canonical content `sha256`, `workload_kind`, `source_urls`, and `catalog_origin`.
2. Per-Target policy storage models `pinned_installed`, `allowed`, and `blocked` lists plus per-Collective scope hooks.
3. `Usage Receipt` accounts for `compute_seconds` alongside token counts so non-LLM workloads plug straight into reciprocity.
4. `Availability Offer` includes `workload_kind` and `policy_filtered: bool` (always `false` in Phase 1).
5. `Member Profile` includes extensible `external_links` for future ATProto/DID verification.
6. Core networking, PQC, storage, and RPC crates compile cleanly for both desktop (GPUI) and mobile (`flutter_rust_bridge` FFI) targets without UI coupling.

---

## 7. Explicitly Out of Scope

- **Open public internet compute marketplace**: Serving untrusted strangers, cryptocurrency/tokenomics payouts, Sybil resistance, and hostile-operator sandboxing.
- **Automatic opaque inference router**: Any shared gateway or black-box dispatcher hiding individual Nodes or auto-retrying/swapping models behind one endpoint.
- **Cross-home distributed model sharding**: Splitting a single model larger than one GPU across multiple home Nodes over WAN (every model executes whole on one Compute Target).
- **Mandatory central push relay or centralized discovery server**: Zero central control-plane infrastructure at any phase.
