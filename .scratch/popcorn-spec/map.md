# Popcorn Phased Architecture & Product Specification

Labels: `wayfinder:map`

## Destination

A feasibility-backed, phased product and architecture specification for **Popcorn** (ready to hand off to `/to-tickets` and implementation), validating the core P2P, decentralized state, VRAM lifecycle, and Harness integration bets upfront and sequencing the full vision cleanly into **Phase 1** (core cross-platform Rust Node daemon, serverless P2P coordination & history, user-first scheduling/VRAM preemption/disk quotas, direct non-routed 1:1 OpenAI endpoints + CLI/MCP for Harnesses, non-CLI desktop UI), **Phase 2** (network-wide model & model-family request workflow, iOS & Android mobile admin companion app), and **Phase 3** (non-LLM workloads such as image generation, inference-content & model-level security filtering).

## Notes

- **Domain & glossary**: Consult [CONTEXT.md](../../CONTEXT.md) before every ticket and update it inline as new domain terms crystallize.
- **Skills to consult per ticket**: `grilling` and `domain-modeling` for `grilling` tickets; `research` for `research` tickets; `prototype` for `prototype` tickets.
- **Tracker**: Local Markdown (`.scratch/popcorn-spec/map.md` and `.scratch/popcorn-spec/issues/NN-<slug>.md`).
- **Hard invariants locked during charting**:
  - **Greenfield** repo in `~/Developer/popcorn` (separate from any existing local projects).
  - **Language & platforms**: Ultra-memory-efficient Rust core running across Linux, macOS, and Windows; supports Apple Silicon (Metal / MLX or llama.cpp), NVIDIA (CUDA), AMD (ROCm/Vulkan), and CPU fallback; mobile companion targets both iOS and Android.
  - **Zero central control plane / no single admin**: Stateless NAT hole-punching helpers (STUN, libp2p circuit relay, or self-/community-hosted Iroh/DERP-style relays) are acceptable fallbacks behind symmetric NAT/CGNAT or cellular mobile, but hold zero application state or admin authority.
  - **Invite-only trusted Collectives first**: A single Node may belong to multiple Collectives simultaneously with per-Collective access/priority rules ("shades of gray").
  - **Reciprocity**: Expose historical contribute-vs-consume metrics across the Collective for social accountability, plus optional local Node-owner priority tuning — no hard credit/token lockouts.
  - **Never a router**: Explicit 1:1 targeting only. Each peer+model is exposed as its own explicit OpenAI-compatible Chat Completions endpoint (e.g., local loopback port or path-per-peer over P2P tunnel) so arbitrary concurrent Harnesses/clients choose exact Nodes with zero opaque routing.
  - **User-first hardware respect**: Members always retain full control over their own machines (Quiet Hours, idle/gaming preemption, full VRAM unloading, disk space quotas).
  - **Post-Quantum Cryptography (PQC)**: Mandatory `X25519MLKEM768` transport key exchange on `iroh 1.7.0` + mutual exporter-bound `ML-DSA-65` authentication, Collective-scoped `ML-DSA-65` Member/Node identities derived from a 256-bit (24-word) recovery secret, 146-byte QR commitments for Invite Tickets & pairing, and hourly Merkle-batched signed history ([ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md)).

## Decisions so far

<!-- the index: one line per closed ticket, enough to judge relevance, then zoom the link for the detail the ticket holds -->

- [Evaluate serverless P2P state, membership, and availability history](./issues/01-research-serverless-state-and-history.md): Prototype signed, per-Collective event streams with bounded SQLite retention and direct Iroh sync instead of a BFT blockchain so sleeping Nodes record offline and reconcile on return.
- [Evaluate Rust P2P transport and NAT traversal for streaming inference and mobile admin](./issues/02-research-p2p-nat-and-inference-transport.md): Prototype `iroh 1.7.0` with one bidirectional QUIC stream per explicitly selected Node+model, a relay-disabled Household LAN path, optional self-hosted WAN relays, and foreground-first mobile FFI.
- [Evaluate embeddable cross-platform inference runtimes, hardware profiling, and fast VRAM unloading](./issues/03-research-inference-runtime-and-vram-preemption.md): Use one supervised, single-model `llama-server` child per active Compute Target (GGUF on Metal/CUDA/Vulkan/CPU), reap it on Member return, and surface interrupted streams rather than promising KV-cache resume.
- [Evaluate cross-platform idle detection and low-memory desktop UI stacks for Rust](./issues/04-research-idle-detection-and-desktop-ui.md): Run the Rust Node in the Member's graphical session for OS idle/fullscreen/GPU signals, paired with an optional native `tray-icon` helper and on-demand local web UI (Slint as native fallback).
- [Evaluate Harness integration patterns for non-routed multi-endpoint offloading](./issues/05-research-harness-mcp-and-openai-surface.md): Expose stable CLI and MCP availability tools plus direct 1:1 Chat Completions URLs (`/e/<binding>/v1`), using direct provider targeting in OpenCode and explicit MCP/CLI delegation in Claude Code and Codex CLI.
- [Evaluate graze-social/cocore as potential prior art for Popcorn](./issues/16-research-cocore-prior-art.md): Adopt Cocore's signed receipts, capability canary probes, coverage/truncation indicators, and bounded admission/child teardown, while avoiding its centralized WebSocket advisor and auto-retrying router dispatch.
- [Evaluate Nehanth/pooled as potential prior art for Popcorn](./issues/17-research-pooled-prior-art.md): Adopt Pooled's local resource checks, cancellation safeguards, and explicit readiness signals, adapt its non-relayed bounded weight transfers for future Household caching, and avoid its creator-authoritative roster, WebRTC activation sharding, and shared room queue.
- [Define Member identity, multi-Collective membership, invitations, and key lifecycle](./issues/06-grilling-identity-collectives-and-trust.md): Local Collective-scoped `ML-DSA-65` roots from a 24-word secret on Admin Devices + QR-paired Node Delegations (hard 90-day cap, ATProto-extensible profiles), configurable Collective governance (default any-Member invite, >50% removal, instant local block), 7-day LAN-renewable Roster Leases (own Nodes exempt), strict per-Collective isolation, and local Priority Tiers. ([ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md))
- [Evaluate Post-Quantum Cryptography (PQC) across transport, identity, delegations, and signed history](./issues/18-research-pqc-transport-identity-and-storage.md): Enforce mandatory `X25519MLKEM768` in `iroh 1.7.0` + mutual exporter-bound `ML-DSA-65` auth, Collective-scoped `ML-DSA-65` roots from a 24-word (256-bit) seed, 146-byte QR commitments, and hourly Merkle-batched seals (44.90 MiB / 30d vs 461.56 MiB per-sample, 128 MiB per-Collective budget). ([ADR-0002](../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md))
- [Design decentralized availability state, historical metrics, and forecasting model](./issues/07-grilling-state-sync-and-availability-history.md): 5-state privacy-preserving availability (`offered`/`busy`/`quiet`/`paused`/`unknown`, cross-Collective busy masked as `paused`), dual-status paired Usage Receipts (compute-seconds + tokens + counts, own-to-own excluded), 30d/90d/13m retention in 128 MiB with opportunistic peer sync, schedule-first + weighted hour-of-week forecasts (<3 weeks suppressed), and real-EWMA + optional idle 2s micro-benchmark telemetry.
- [Design user-first scheduling, Quiet Hours, idle/game detection, and VRAM preemption](./issues/08-grilling-node-scheduling-vram-and-preemption.md): Per-Target `Auto`/`Dedicated`/`Manual` Sharing Profiles (CPU off by default), tiered preemption (15s drain on wake, 0s hard reap on game/Stop, pre-boundary Quiet Hours gate), 5m idle / 10m warm / 2m cooldown, fail-closed weekly Quiet Hours, AC+thermal+watchlist guards, hard physical memory reserves, and upfront Model Storage Quota reservations.
- [Design the non-routed 1:1 OpenAI endpoint model, CLI, and MCP contract](./issues/09-grilling-direct-endpoints-and-harness-contract.md): Single loopback listener with immutable opaque `/e/<binding_id>/v1` Endpoint Bindings (`410 Gone` on revision change, `popcorn bind --port` alias, local bearer + Host/Origin checks), auto-load cold models (60s SSE keep-alive), 1+1 Priority-Tier admission gate, fail-fast Capability Canaries, typed stream interruption preserving `partial_text` without `[DONE]`, 3-tool MCP (`popcorn_availability`/`popcorn_endpoint_info`/`popcorn_chat`), and `popcorn opencode export`.

## Not yet specified

- **Cross-home distributed model sharding**: Whether and how a single model larger than one Node's VRAM could ever be split across multiple Nodes in a Collective (depends on P2P WAN latency/bandwidth findings and runtime architecture).
- **Peer-to-peer model weight distribution & LAN caching**: Whether Nodes download model weights exclusively from upstream registries (e.g., Hugging Face) or also seed/cache weights directly across Households and Collectives (depends on P2P transport, runtime format, and Phase 2 model request design).
- **Cross-platform packaging, OS service installation & serverless auto-updates**: Concrete installers (macOS DMG/LaunchAgent, Windows MSI/Service, Linux systemd/AppImage/deb) and signed self-update mechanics without a central control plane (depends on desktop UI stack and onboarding decisions).
- **Prompt privacy & Node-side observability**: What a Node owner can or cannot inspect/log about incoming Collective inference requests (depends on identity/trust and Phase 3 policy tickets).

## Out of scope

- **Open public internet compute marketplace**: Serving untrusted strangers over the public internet, tokenomics/crypto payments, Sybil resistance, and hostile-operator sandboxing — ruled out by the invite-only trusted Collective trust model.
- **Automatic opaque inference router**: Any central or local black-box gateway that hides individual Nodes or auto-selects models/peers behind a single shared endpoint — violates Popcorn's core "never a router" invariant.
