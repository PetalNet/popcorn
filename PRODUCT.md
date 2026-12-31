# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Real product target: **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) pure Rust GPU-accelerated native desktop window + system tray (zero WebView, zero browser launch) backed directly by the Rust Node daemon; Phase 2 mobile companion in **Flutter + `flutter_rust_bridge`**. Throwaway prototypes: plain local HTML/CSS/JS (zero build step).

## Users

1. **Non-CLI household Members**: Friends, roommates, and family members with idle desktops, gaming PCs, or Mac minis who want zero-friction onboarding, plain-English hardware recommendations, clear Quiet Hours and disk-budget controls, and an instant "I'm using my PC" pause button without touching a terminal.
2. **CLI & Harness power users**: Developers running frontier coding Harnesses (Claude Code, OpenCode, Codex CLI) or OpenAI SDK scripts who inspect live/forecasted Collective availability via CLI or MCP and explicitly target direct 1:1 peer endpoints without an opaque router.

## Product Purpose

Popcorn lets invite-only groups of friends and households pool idle local AI inference compute peer-to-peer—like Folding@Home meets Napster for trusted Collectives—so Members defray frontier model costs while always retaining immediate, uncompromised control over their own machines. Success means a Member can install Popcorn without a CLI, share idle GPUs safely while away, reclaim 100% of VRAM the second they return or launch a game, and let Harnesses inspect and target exact peer endpoints cleanly.

## Positioning

Unlike centralized compute exchanges (e.g., Cocore's WebSocket advisor) or single-room sharded model pools (e.g., Pooled's creator-authoritative WebRTC rooms), Popcorn runs with **zero central control plane, no single administrator, end-to-end Post-Quantum Cryptography (`X25519MLKEM768` + `ML-DSA-65`), strict per-Collective privacy isolation, and an absolute "never a router" invariant** where every peer+model is exposed as an explicit 1:1 OpenAI Chat Completions Endpoint Binding chosen by the Harness or Member.

## Operating Context

- **Native GPUI desktop app + system tray**: A lightweight Rust Node daemon runs inside the Member's graphical session paired with a pure-Rust, GPU-accelerated **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) standalone desktop window and OS system tray (zero WebView, zero external browser). Closing the window tears down the GPUI view state to minimize idle RAM while the Rust Node and tray stay resident.
- **Daily rituals**: Quick glance at tray status / active serving state, 1-click Pause / "Stop Now" (0s VRAM reap), tuning weekly Quiet Hours and `Model Storage Quota`, browsing pluggable `Model Catalogs` (`Great Fit`/`Tight Fit`), reviewing Collective availability heatmaps and `Usage Receipts`, and inspecting live `popcorn_availability` / `popcorn_chat` Harness calls.
- **Canonical domain vocabulary**: Defined in `CONTEXT.md` (`Collective`, `Member`, `Household`, `Node`, `Compute Target`, `Harness`, `Node Delegation`, `Admin Device`, `Roster`, `Roster Lease`, `Priority Tier`, `Member Profile`, `Invite Ticket`, `Availability Offer`, `Usage Receipt`, `Availability Forecast`, `Quiet Hours`, `Sharing Profile`, `Model Storage Quota`, `Endpoint Binding`, `Capability Canary`, `Model Catalog`, `Model Descriptor`).

## Capabilities and Constraints

- **Cross-platform Rust core**: Linux (X11 + Wayland), macOS (Apple Silicon Metal), Windows (CUDA/Vulkan/CPU); Phase 2 iOS & Android mobile companion; Phase 3 non-LLM workloads & security policies.
- **User-first preemption**: Per-Compute-Target `Sharing Profiles` (`Auto`, `Dedicated`, `Manual`; CPU off by default); 15s graceful drain on normal wake, 0s hard reap on fullscreen game / Manual Stop; fail-closed weekly `Quiet Hours`; upfront `Model Storage Quota` reservations.
- **Strict PQC & privacy**: Collective-scoped `ML-DSA-65` roots from a 24-word recovery secret, 146-byte QR commitments for `Invite Tickets` and Worker Node pairing, hourly Merkle-batched SQLite history (128 MiB/Collective), cross-Collective busyness masked as `paused`, prompts and outputs never replicated.
- **Explicit 1:1 Harness contract**: Immutable `/e/<binding_id>/v1` loopback URLs, fail-fast `Capability Canaries`, 1+1 Priority-Tier admission gate, typed mid-stream preemption preserving `partial_text` without `[DONE]`, lean 3-tool MCP (`popcorn_availability`, `popcorn_endpoint_info`, `popcorn_chat`), and `popcorn opencode export`.
- **Explicitly undecided**: Phase 2 model-request UX, Phase 2 mobile companion UX, Phase 3 non-LLM workloads/policy, and final desktop memory-budget benchmarks.

## Brand Commitments

- **Name**: Popcorn.
- **Human-friendly identity**: Members never deal with raw cryptographic keys in the UI—always show signed `Member Profiles`, friendly Node labels (e.g., `"Billy's 4090"`), and plain-English hardware fit badges (`Great Fit`, `Tight Fit`, `Won't Fit`).
- **Visual kinship (user-pinned)**: Model Popcorn's visual craft after **Rex / RexPocket** (`~/Developer/rexpocket/design.md`)—grouped paper (`#F2F2F7` light / `#0A0A0B` dark), crisp cards (`#FFFFFF` / `#161618`), zero gradients/glass/glow, one anchor action blue (`#0A62E8` / `#0A84FF`), strict semantic green/amber/red status, warm neutral icon tiles (`#F2F0EB` / `#E9E7E2`), inset hairlines on two keylines, rounded floating pill/circle chrome (settings, activity eye filter, search), and two-pane master-detail scaling cleanly to single-column/mobile.

## Evidence on Hand

- Canonical glossary (`CONTEXT.md`), phased Wayfinder map (`.scratch/popcorn-spec/map.md`), 8 primary-source research reports (`docs/research/00`–`05`, `16`–`18`), and `ADR-0002`.
- No live backend daemon, real benchmarks, or production telemetry exist yet; all prototype views use explicitly illustrative sample data (e.g., fictional Collectives `Family` and `Close Friends`, sample Nodes like `"Billy's 4090"` and `"M4 Mini"`, sample `popcorn_availability` JSON).

## Product Principles

1. **Hardware owner always wins**: Sitting down at your machine, launching a game, or hitting Quiet Hours takes immediate precedence over every Collective and Harness.
2. **Never a router**: Expose truth (live residency, verified Capability Canaries, queue depth, Quiet Hours countdown, forecasts) and explicit 1:1 endpoints—let the Member or frontier Harness choose.
3. **Zero central authority, zero key-wall UX**: Decentralized PQC cryptography under the hood, friendly household profiles and 146-byte QR codes on the surface.
4. **Honest uncertainty over fake precision**: Show exact coverage, staleness, and `unknown` gaps rather than extrapolating over sleeping machines or fabricated speeds.

## Accessibility & Inclusion

Target WCAG 2.1 AA contrast, full keyboard operability, clear non-color status indicators (text labels + icons alongside color), and readable density for both non-technical household Members and dense developer inspection views.
