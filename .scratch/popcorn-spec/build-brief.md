# Popcorn — Autonomous Full-Push Execution Brief (Phases 1–3)

Build **Popcorn** end-to-end across **Phase 1, Phase 2, and Phase 3** in `/Users/parker/Developer/popcorn`, running fully autonomously until every phase is implemented, reviewed, and verified.

## Source of Truth (Read First)
Read and treat these committed files on `main` as binding requirements:
1. [spec.md](./spec.md) — Phased product & architecture specification (Phase 1 → Phase 2 → Phase 3)
2. [CONTEXT.md](../../CONTEXT.md) — Canonical domain glossary (use these exact terms in code, schemas, CLI, MCP, and UI)
3. [ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md) — Mandatory Post-Quantum Cryptography contract
4. [DESIGN.md](../../DESIGN.md), [.impeccable/design.json](../../.impeccable/design.json), and [PRODUCT.md](../../PRODUCT.md) — Visual design system (`Quiet Household Utility`: RexPocket + Material 3)
5. [00-combined-feasibility-report.md](../../docs/research/00-combined-feasibility-report.md) (and detailed reports `docs/research/01`–`05`, `16`–`18` as needed)
6. Git branch `prototype/desktop-ui-and-harness-ux` (`prototype/popcorn-ui-prototype.html`) as visual/behavioral reference for the 4-page IA (`Home`, `Usage`, `Endpoints`, `Models`)

## Hard Non-Negotiable Invariants
- **Zero central server & no single admin**: Stateless relays only as blind transport fallback; zero central state or push relay.
- **Never a router**: Immutable 1:1 loopback `Endpoint Bindings` (`/e/<binding_id>/v1`) mapped to one `(Collective, Node, Compute Target, model revision)`, returning `410 Gone` on revision change. Zero hidden routing, zero silent model swaps, zero auto-retries.
- **Mandatory end-to-end PQC**: `iroh` with mandatory `X25519MLKEM768` (classical-only and 0-RTT disabled, verified post-handshake) + mutual exporter-bound `ML-DSA-65` auth on stream 0; Collective-scoped `ML-DSA-65` roots from a 24-word (256-bit) recovery secret; 146-byte QR commitments; hourly RFC 9162 §2.1 SHA-384 Merkle-batched `ML-DSA-65` history inside 128 MiB/Collective SQLite WAL.
- **Hardware owner always wins**: Supervised single-model worker per Compute Target, tiered preemption (15s LLM / 45s atomic image gentle wake drain; 0s hard reap on fullscreen game or Manual `Stop Now`), fail-closed weekly `Quiet Hours`, physical memory-pool reserves, upfront `Model Storage Quota` reservations, zero-retention volatile-only prompt privacy.
- **Pure-Rust Native Desktop (Never Launch a Browser)**: Build the desktop app with **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) + OS system tray — zero WebView, never opening an external web browser.
- **Phase 2 Mobile Companion**: **Flutter + `flutter_rust_bridge`** over the shared Rust core crates, matching `DESIGN.md`.

## Autonomous Execution & Agent Orchestration Rules
- **Orchestrator**: Gemini Neon (High) owns planning, dependency ordering, live research validation, integration, and final gates.
- **Builder & Reviewer Separation (Astra Medium)**:
  - Break `spec.md` into ordered, vertical-slice milestones across Phase 1 → Phase 2 → Phase 3 before writing code.
  - Delegate implementation slices to **Astra Medium** builder subagents (isolated workspaces/branches where parallelizable) and run every completed slice through an independent **Astra Medium** reviewer subagent auditing correctness, tests, PQC/security invariants, `CONTEXT.md` terminology, and `DESIGN.md` fidelity.
  - No builder may self-approve; fix all material review findings before merging into `main`.
- **Research-Backed Autonomous Decisions**:
  - Do NOT stop to ask the user routine product, crate, API, or implementation questions.
  - Whenever any new technical question arises (e.g., exact `iroh`, `aws-lc-rs`, FIPS 204 `ml-dsa`, `gpui`, `gpui-kit`, `llama.cpp`, `tray-icon`, `flutter_rust_bridge`, or OS idle/fullscreen API details), run live primary-source online research against official docs/repos/crates first, choose the strongest research-backed default consistent with `spec.md`, document any major trade-off in `docs/adr/`, and continue autonomously.
  - Only pause for user input if truly blocked by something external you cannot solve locally (e.g., signing certificates, paid developer accounts, unavailable target OS/device SDKs, or requesting the remote test machine's SSH host for the Live Two-Machine Pool gate if not yet supplied — build and test everything possible locally first, ship deterministic CI/build scripts for external targets, and ask once cleanly when ready for the remote host).

## Phase Completion & Verification Gates
Complete and verify each phase in full before moving to the next:

### 1. Phase 1 Gate (Buildable MVP Core)
- Workspace crates (`popcorn-core`, `popcorn-pqc`, `popcorn-net`, `popcorn-store`, `popcorn-runtime`, `popcorn-node`, `popcorn-cli`, `popcorn-desktop`) compile cleanly with zero stubs/TODOs on critical paths.
- Automated unit + integration tests pass (`cargo test --workspace`) covering:
  - Mandatory `X25519MLKEM768` + exporter-bound `ML-DSA-65` auth (including negative tests rejecting classical-only and wrong-Collective peers)
  - 146-byte QR ticket commitment + PQ redemption, 90d `Node Delegation` & 7d `Roster Lease` expiry/revocation
  - 5-state cross-Collective busy masking, dual-status paired `Usage Receipts`, hourly Merkle-batched SQLite retention & anti-entropy sync, local `Availability Forecast` `<3 weeks` suppression
  - `llama-server` supervision + monotonic `loadGen` + tiered preemption/reaping + physical memory-pool reserves + upfront `Model Storage Quota`
  - 1:1 `/e/<id>/v1` endpoints (`410 Gone`, bearer + `Host`/`Origin` checks, 1+1 Priority-Tier gate, `Capability Canaries`, typed interruption without `[DONE]`), 3-tool `popcorn mcp`, `popcorn opencode export`
  - Pluggable `Model Catalogs` + SHA-256 verification and 5-step onboarding (`popcorn init`)
- Native **GPUI + `gpui-kit`** desktop app builds cleanly and implements the validated 4-page IA (`Home`, `Usage`, `Endpoints`, `Models`), tray controls, Light/Dark modes, and `DESIGN.md` tokens.
- Cross-platform graphical-session installer configs (macOS `.dmg`/LaunchAgent, Windows `.msi`, Linux `.deb`/AppImage/`systemd --user`) and `ML-DSA-65`-signed manifest updater implemented and tested.

### 2. Phase 2 Gate (Model Requests & Flutter Mobile Companion)
- Signed `Model Request` (single model + 5–10 variant families, 5-open-request/Member cap, Quiet Hours & 3/day notification gating), soft-lease `Fulfillment Claim` anti-thundering-herd tests, non-relayed Household LAN SHA-256 peer transfer tests, and mobile remote-accept handoff verified.
- **Flutter + `flutter_rust_bridge`** mobile app (`mobile/`) builds against the shared Rust core with `DESIGN.md` tokens, hardware-backed `admin-remote` delegation + biometric `Admin Device` promotion hooks, 15m offline command intents (never queuing `Stop Now`), ≤16 MiB thin cache, optional self-hosted `ntfy`/UnifiedPush webhook support on the home Node, and passing Rust + Flutter tests.

### 3. Phase 3 Gate (Non-LLM Workloads & Security Policies)
- `WorkloadKind` trait expanded to `image_generation`, `audio_transcription`, and `embeddings` on the same 1:1 `/e/<binding_id>/v1/*` OpenAI-standard paths with supervised per-Target workers.
- Workload-aware preemption verified (45s gentle wake grace for atomic images, unconditional 0s hard reap on fullscreen game / `Stop Now`).
- Zero-retention volatile-only prompt privacy verified in tests, plus per-Target & per-Collective allowlists/blocklists, resource caps, and the opt-in zero-log local policy classifier hook (`policy_filtered: true`, typed `policy_rejected`).

### 4. Final Live Two-Machine Pool + OpenCode E2E Gate
- Deploy and run real `popcorn-node` instances on BOTH **this Mac** AND the **remote test machine** (ask the user once for the remote SSH host if not already provided in the prompt, after local Phase 1–3 gates pass).
- Pool both physical machines into a live **Collective** over real PQC `X25519MLKEM768` + mutual exporter-bound `ML-DSA-65` Iroh transport (redeeming a real 146-byte Invite Ticket / pairing flow, verifying real hardware profiling, model download + SHA-256 verification, and `Capability Canaries`).
- Run `popcorn opencode export` and hook **`/Users/parker/.opencode/bin/opencode`** (`opencode 1.19.6`) directly into BOTH machines' explicit 1:1 `/e/<binding_id>/v1` endpoints:
  - Verify live `opencode run` completions against this Mac's Node AND against the remote test machine's Node (zero routing, explicit 1:1 targeting).
  - Verify live mid-stream preemption (`Stop Now` on the serving Node cleanly evicting VRAM and surfacing a typed interruption without `[DONE]`).
  - Verify paired signed `Usage Receipts` syncing across both machines, `popcorn availability` / GPUI desktop app (`Home`, `Usage`, `Endpoints`, `Models`) reflecting live multi-machine state, and a live Phase 2 `Model Request` + `Fulfillment Claim` round-trip.
- Leave both machines cleanly pooled, healthy, and ready for the user to use immediately via `opencode` and the GPUI desktop app.

## Final Handoff
Commit clean, atomic milestones on `main` as you progress. When all 3 phases and the Live Two-Machine Pool + OpenCode E2E Gate pass all build, test, and Astra Medium review gates, output a concise final summary with exact test results, live pooled Node & OpenCode usage commands, any newly added ADRs, and any platform-specific artifacts requiring external hardware/signing.
