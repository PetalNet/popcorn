# Popcorn · Combined Feasibility & Prior-Art Research Report

**Date:** 2026-12-31 · **Scope:** Phase 1 MVP Architecture, Phase 2/3 Seams, & Prior-Art Synthesis  
**Status:** Feasibility validated for prototyping · **Canonical Glossary:** [CONTEXT.md](../../CONTEXT.md) · **Wayfinder Map:** [map.md](../../.scratch/popcorn-spec/map.md)

> [!IMPORTANT]
> This document synthesizes all eight primary-source research investigations conducted for **Popcorn** ([01](01-serverless-state-and-history.md), [02](02-p2p-nat-and-inference-transport.md), [03](03-inference-runtime-and-vram-preemption.md), [04](04-idle-detection-and-desktop-ui.md), [05](05-harness-mcp-and-openai-surface.md), [16 · Cocore](16-cocore-prior-art.md), [17 · Pooled](17-pooled-prior-art.md), and [18 · Post-Quantum Cryptography](18-pqc-transport-identity-and-storage.md)). Every technical claim traces back to official docs, RFCs, crate manifests, and pinned upstream commits in those reports.

---

## 1. Executive Verdict

**Popcorn's core architecture is feasible in pure Rust across Linux, macOS, and Windows without a central server, single administrator, or opaque router**—provided we make five disciplined engineering choices surfaced by primary sources:

1. **Drop consensus blockchains for home Nodes.** BFT chains (CometBFT, Substrate GRANDPA) stall finality whenever >1/3 of participants sleep. Use **signed, per-Collective, per-writer event streams** stored in bounded per-Collective SQLite databases and synced directly over **Iroh** (benchmarking direct range sync against `iroh-docs`).
2. **Use `iroh 1.7.0` (QUIC) with stateless relay fallback & strict Household LAN isolation.** Field measurements show NAT hole-punching succeeds ~82.9% on port-restricted cone NATs and only ~39.7% on symmetric NATs. Dedicated relay-disabled LAN endpoints guarantee zero WAN hair-pinning inside a Household, while optional self-/community-hosted stateless relays keep WAN and Phase 2 mobile admin working behind CGNAT/cellular.
3. **Supervise one single-model `llama-server` child per active Compute Target and treat owner return as a process-reap event.** GGUF covers Apple Silicon (Metal), NVIDIA (CUDA), AMD (Vulkan; ROCm qualified separately), and CPU fallback with downloadable binaries. `llama-server` defers saving busy KV slots, so Phase 1 must **not** promise mid-stream pause/resume—close admission immediately, allow an optional Member-approved drain grace period, reap the child process tree, and report interrupted streams cleanly to the Harness.
4. **Run the Rust Node inside the Member's graphical session and decouple the UI.** Desktop idle, fullscreen, and GPU signals require graphical-session visibility across Windows, macOS, X11, and Wayland. Pair the Node with an optional native **`tray-icon` helper + on-demand local web UI** (evaluating **Slint** software rendering as the first self-contained native window alternative) so closing the UI frees 100% of UI memory while the Node stays resident.
5. **Keep the Harness strictly in control via stable MCP/CLI discovery + immutable 1:1 loopback bindings.** MCP push-notification support varies widely across Claude Code, OpenCode, and Codex CLI, so expose two stable tools (`popcorn_availability` + `popcorn_chat` and CLI equivalents) alongside explicit loopback base URLs (`/e/<binding>/v1`). OpenCode targets per-binding providers directly (`--model provider/model`); Claude Code (expects Anthropic Messages) and Codex CLI (rejects `wire_api = "chat"`) delegate explicitly via MCP/CLI with zero auto-routing or silent retries.

Prior-art source reviews of **Cocore** (`620f8ca`) and **Pooled** (`328dc62`) independently validate these choices and contribute battle-tested safeguards: **runtime capability canary probes** (tool-calling & JSON schema checks before advertising), **load-generation invalidation** to eliminate stale-readiness races on preemption, **bounded admission queues**, **coverage/truncation indicators**, and **strict fail-closed schedule parsing**.

---

## 2. Unified Reference Architecture

```mermaid
flowchart TD
    subgraph ClientSide["Client Machine (Member + Harnesses)"]
        H1["OpenCode (Direct provider/model)"]
        H2["Claude Code / Codex CLI (MCP or CLI)"]
        H3["OpenAI SDK Clients (max_retries = 0)"]
        MCP["Popcorn Local CLI & MCP Server"]
        HTTP["Local Loopback Listener (/e/binding/v1)"]
        LocalDB["Per-Collective SQLite State & History"]
        ClientIroh["Iroh 1.7.0 Client Endpoints (LAN + WAN)"]

        H1 --> HTTP
        H3 --> HTTP
        H2 --> MCP
        MCP --> LocalDB
        MCP --> HTTP
        HTTP --> ClientIroh
        LocalDB <--> ClientIroh
    end

    subgraph Transport["Serverless P2P Layer (Zero App State)"]
        LAN["Household Direct LAN (Relay-Disabled mDNS)"]
        WAN["Direct QUIC Hole-Punching / Optional Stateless Relays"]
    end

    subgraph ServingNode["Serving Node (Rust Daemon in Graphical Session)"]
        ServerIroh["Iroh 1.7.0 Server Endpoints"]
        Auth["Collective AuthZ & Local Priority Gate"]
        Policy["Activity, Quiet Hours, Fullscreen & GPU Policy"]
        Sup["Compute Target Supervisor (Load Generation Guard)"]
        Llama["Supervised llama-server Child (1 Model / Target)"]
        Canary["Capability Canary Probes (Tools / JSON Schema)"]
        Tray["Optional Native tray-icon + On-Demand Web UI"]
        ServerDB["Per-Collective SQLite Log & Compaction"]

        ServerIroh --> Auth
        Policy --> Auth
        Policy --> Sup
        Auth --> Sup
        Sup --> Llama
        Canary --> Llama
        Tray <--> Policy
        ServerIroh <--> ServerDB
    end

    ClientIroh <--> LAN
    ClientIroh <--> WAN
    LAN <--> ServerIroh
    WAN <--> ServerIroh
```

---

## 3. Recommended Phase 1 Stack & Concrete Pins

| Subsystem | Recommended Choice | Pinned Versions / APIs | Fallback / Alternative | Source Report |
|---|---|---|---|---|
| **Serverless State & History** | Signed per-Collective, per-writer canonical CBOR streams + **hourly Merkle-batched ML-DSA-65 seals** (44.90 MiB/30d, 128 MiB budget) + bounded SQLite + direct anti-entropy | `ML-DSA-65` (FIPS 204), RFC 9162 SHA-384 Merkle, `rusqlite 0.44.0` (WAL) | `iroh-docs 0.101.0` + `iroh-blobs 0.103.1` (outer metadata only; avoid yanked `0.103.0`); `loro 1.21.4` | [01](01-serverless-state-and-history.md) · [18](18-pqc-transport-identity-and-storage.md) |
| **P2P Transport, NAT & PQC** | `iroh 1.7.0` QUIC with **mandatory `X25519MLKEM768`** (singleton `CryptoProvider`, 0-RTT off) + **mutual exporter-bound `ML-DSA-65` auth** (`popcorn/pq/1`) + relay-disabled LAN endpoint | `iroh 1.7.0` (`tls-aws-lc-rs`), `rustls 0.23.46`, `aws-lc-rs 1.19.0`, `iroh-relay 1.7.0`, `iroh-mdns-address-lookup 0.6.1` | `tls-ring-ml-kem` (`noq::crypto::rustls::X25519MLKEM768`) if AWS build issues; `rust-libp2p 0.57.1` TCP fallback | [02](02-p2p-nat-and-inference-transport.md) · [18](18-pqc-transport-identity-and-storage.md) |
| **Phase 2 Mobile FFI** | Foreground-first Rust core exposed to Swift & Kotlin with OS network-change hooks | `iroh-ffi`, `uniffi 0.33.0`, iOS `NWPathMonitor`, Android `ConnectivityManager` | `boringtun 0.7.1` C FFI if generic IP tunneling ever needed | [02](02-p2p-nat-and-inference-transport.md) |
| **Inference Runtime** | Supervised single-model `llama-server` child per active Compute Target (GGUF) | `llama.cpp b13876` (Metal, CUDA 13.5, Vulkan, CPU; ROCm qualified separately) | `llama-cpp-2 0.1.161` in a separate Rust child; `mlx-lm` / `mlx-rs` optional Apple worker | [03](03-inference-runtime-and-vram-preemption.md) |
| **Hardware Profiling** | Cross-platform inventory + native per-backend probes + `--list-devices` reconciliation | `sysinfo 0.40.5`, `nvml-wrapper 0.13.0`, `objc2-metal`, `objc2-io-kit`, `ash` (Vulkan), AMD SMI | `wgpu 31.0.1` for adapter inventory (no free-VRAM counter) | [03](03-inference-runtime-and-vram-preemption.md) |
| **Idle, Gaming & GPU Sensing** | Graphical-session native OS probes; require fresh idle evidence before sharing | Win32 (`windows`), macOS Quartz/IOKit (`core-graphics2`), Linux X11 (`x11rb`), Wayland (`wayland-client`, `zbus`, `ext-idle-notify-v1`), GameMode, DRM/sysfs | Fail safe (disable automatic GPU sharing if competing GPU loads cannot be distinguished) | [04](04-idle-detection-and-desktop-ui.md) |
| **Desktop UI & Tray** | Independent `tray-icon` helper + short-lived local web UI (`127.0.0.1:0`, fragment token) | `tray-icon 0.29` (`ksni` D-Bus on Linux to avoid GTK3/AppIndicator) | `Slint 1.19.1` software renderer (self-contained native window); Tauri v2 (`externalBin`) for packaging | [04](04-idle-detection-and-desktop-ui.md) |
| **Harness Surface** | Stable local stdio MCP server + CLI + single loopback HTTP listener with immutable binding paths | `popcorn_availability`, `popcorn_chat`, `http://127.0.0.1:PORT/e/<binding>/v1` | Local port-per-binding alias for clients that strip base URL paths | [05](05-harness-mcp-and-openai-surface.md) |

---

## 4. Deep-Dive Synthesis Across All Five Pillars

### Pillar 1 · Serverless State, Membership & Historical Forecasting ([01](01-serverless-state-and-history.md))
- **Why not a blockchain?** CometBFT (`v0.38.27`) and Substrate GRANDPA (`stable2609`) require >2/3 of voting power online to finalize blocks. In a 3-Member household Collective, a single sleeping laptop halts consensus. Independent per-writer signed streams let awake Nodes record availability locally during partitions and reconcile on reconnect.
- **Strict Collective isolation:** Give each Collective its own keys, SQLite database, authorization context, opaque discovery identifiers, and disk quota. Never copy raw events between Collectives. A Compute Target offered to two Collectives is advertised as an *offer* (not additive physical capacity), and every completed request is attributed to exactly one Collective.
- **Cryptographic honesty:** Ed25519 signatures + BLAKE3 hash chains prove *who* signed bytes and make forks/missing links detectable (quarantine conflicting digests for the same `(writer, epoch, seq)`—never silently pick the latest timestamp). They do *not* prove a GPU was physically idle or that clocks weren't skewed.
- **Bounded retention & forecasting:**
  - **Current offers:** Renew every 30s, expire after 90s (in-memory/ephemeral; never conflated with history).
  - **Raw availability & receipts:** Retain 30 days (5-minute coverage samples + state transitions; ~33.75 MiB per 8-Node/2-Target Collective before indexes).
  - **Compacted summaries:** 90 days of hourly buckets + 13 months of daily totals, committed with signed stream ranges, coverage fraction, and explicit gap markers. Silence after sleep counts as `unknown`, never `unavailable` or `offered`; Quiet Hours count as `unavailable`. Handle UTC + local offset + DST repeated hours cleanly.
- **Unresolved governance trade-off (feeds Ticket 06):** Strict majority approval for roster changes prevents single-admin abuse, but a 2-Member Collective stalls if one key is lost. Lease-based roster expiry bounds stale access by an offline revoked Node, trading partition tolerance against revocation window.

### Pillar 2 · P2P Transport, NAT Traversal & Mobile Admin ([02](02-p2p-nat-and-inference-transport.md))
- **NAT & CGNAT reality:** ProbeLab's DCUtR field study recorded **82.9%** direct traversal on port-restricted cone NATs (`3,042/3,669`) and **39.7%** on symmetric NATs (`213/536`). Stateless relays are therefore mandatory fallback infrastructure—not a convenience—and must hold zero Popcorn application state (membership, availability, prompts, or history).
- **Why `iroh 1.7.0` wins Phase 1:** Stable 1.x Rust core, built-in QUIC connection migration across path changes, self-hostable `iroh-relay 1.7.0`, and first-party Swift/Kotlin bindings (`iroh-ffi` + `uniffi 0.33.0`). Start from `presets::Minimal` (avoiding default Number 0 public relays/PKARR lookup unless explicitly enabled) and keep `rust-libp2p 0.57.1` as the TCP fallback (noting libp2p's default 120s / 128 KiB circuit relay caps will kill long SSE streams unless raised).
- **Zero WAN hair-pinning inside a Household:** Run a dedicated local endpoint with `RelayMode::Disabled`, public lookup disabled, `PortmapperConfig::Disabled`, and on-link interface binding via `iroh-mdns-address-lookup 0.6.1`. Advertise only opaque hints (no Collective or model names). Verify zero WAN bytes via packet capture.
- **Scaling "15 to thousands of endpoints":** Separate *addressable URLs* (thousands fit in one loopback listener + lazy lookup table) from *active connections & streams* (bounded by QUIC flow control—e.g., 1,000 active streams × 64 KiB receive window ≈ 62.5 MiB buffer ceiling before app overhead). Use a separate control stream so saturated inference can never block a Member's stop command.
- **Phase 2 mobile admin:** Both iOS suspension and Android Doze halt background sockets. Design the mobile app as **foreground-first**: wire `NWPathMonitor` (iOS) and `ConnectivityManager` (Android) into `Endpoint::network_change()`, give every mutating admin action an idempotent operation ID, mark cached status with its age, and reconcile on foreground resume.

### Pillar 3 · Inference Runtimes, Hardware Profiling & Fast VRAM Eviction ([03](03-inference-runtime-and-vram-preemption.md))
- **Why supervised `llama-server` subprocesses win Phase 1:** One single-model child per active Compute Target gives a clean OS process boundary across Metal, CUDA, Vulkan, and CPU fallback without forcing Members to install CUDA toolkits or compile from source. Launch with explicit `--device`, `--ctx-size`, `--parallel`, `--no-webui`, and `--cache-ram 0` (avoiding the default 8,192 MiB RAM prompt cache).
- **Binary sizes (`llama.cpp b13876` compressed archives):**
  - macOS arm64 (Metal embedded): **17.16 MiB**
  - Linux x64 CPU / Vulkan / CUDA 13.5 + runtime: **23.78 / 31.61 / 642.14 MiB**
  - Windows x64 CPU / Vulkan / CUDA 13.5 + runtime / ROCm 10.0: **26.55 / 29.82 / 627.21 / 414.36 MiB**
  - *Strategy:* Ship the tiny baseline binary and auto-fetch signed, hash-pinned accelerator packages on demand within the Member's disk quota, keeping one rollback version.
- **VRAM eviction & preemption truth:**
  - `llama-server` idle sleep (`--sleep-idle-seconds`) emits its sleeping callback *before* `destroy()` finishes, and Metal residency sets default to a 3-minute live keepalive. **Process termination (`SIGTERM` to Unix process group -> `SIGKILL`, or Windows Job Object kill-on-close)** is the only reliable boundary for urgent owner return.
  - Even after process exit, measure OS VRAM / Apple Silicon wired-memory recovery *separately* (note Windows WDDM hides per-process NVML memory, and Ollama's `waitForVRAMRecovery` heuristic skips Metal/integrated GPUs entirely).
  - **No Phase 1 mid-stream KV pause/resume:** `llama-server`'s slot save endpoint defers busy slots, and custom `llama-cpp-2` checkpointing requires full sampler/grammar/RNG/cursor parity plus prompt-state disk retention. Phase 1 closes admission immediately, honors an optional Member grace period, reaps the child, and surfaces an explicit stream interruption to the Harness.
- **Accurate hardware & fit profiling:** Combine `sysinfo 0.40.5` with `nvml-wrapper 0.13.0`, `objc2-metal`/`objc2-io-kit`, `ash` (Vulkan), and AMD SMI—tracking physical memory-pool identities so CUDA + Vulkan on one GPU (or CPU + Metal on Apple Silicon) are never double-counted. Compute exact tensor bytes + KV cache (`slots × Σ layers (K_w·K_b + V_w·V_b)`—e.g., 1 GiB for 8,192 FP16 slots on a 32-layer/8-KV-head model, or 4 GiB for 4×8,192 slots) + scratch/Member reserve, and verify `--fit` never silently degrades advertised context length or spills to CPU.

### Pillar 4 · Cross-Platform Idle Detection & Low-Memory Desktop UI ([04](04-idle-detection-and-desktop-ui.md))
- **Graphical-session requirement:** A Windows Session 0 service cannot read interactive user input (`GetLastInputInfo`). Run the Rust Node in the Member's graphical login session (or pair with an authenticated per-session helper).
- **OS sensing quirks:**
  - **Windows:** `GetLastInputInfo` (handle 49.7-day 32-bit tick wrap via `wrapping_sub`), `SHQueryUserNotificationState` (`QUNS_RUNNING_D3D_FULL_SCREEN`, `QUNS_BUSY`, `QUNS_PRESENTATION_MODE`), PDH `\GPU Engine(*)\Utilization Percentage` (separate 3D/compute/video engines), DXGI budget, NVML, `GetSystemPowerStatus`.
  - **macOS:** `CGEventSourceSecondsSinceLastEventType(HIDSystemState, AnyInput)` (avoids Accessibility/Input Monitoring event-tap prompts!) + `IOHIDSystem` `HIDIdleTime` fallback; `NSWorkspace.frontmostApplication` (optional opt-in AX fullscreen); `IOAccelerator` `PerformanceStatistics` (avoid `powermetrics`, which requires root!).
  - **Linux X11 & Wayland:** X11 `XScreenSaverQueryInfo` + EWMH `_NET_WM_STATE_FULLSCREEN` + GameMode; Wayland `ext-idle-notify-v1` (prefer inhibitor-respecting `get_idle_notification`, plus GNOME `org.gnome.Mutter.IdleMonitor` via `zbus` and KWin support—note KScreenLocker returns `NotSupported` for freedesktop ScreenSaver idle time on Wayland). GPU via NVML, AMDGPU sysfs `gpu_busy_percent`, and Linux DRM `/proc/<pid>/fdinfo` (`drm-engine-*`).
- **Avoiding self-triggering:** Aggregate GPU utilization cannot distinguish a newly launched windowed game from Popcorn's own inference. Prefer per-process GPU telemetry; where the OS cannot attribute competing loads, fail safe (disable automatic GPU lending when the Member requires game protection, clearly explaining why).
- **UI lifecycle & RAM:** Decouple UI from the Node. Start with an optional **`tray-icon 0.29`** helper (`ksni` on Linux to avoid GTK3/AppIndicator) that launches an on-demand local web UI on `127.0.0.1:0` authenticated via a single-use URL-fragment secret + strict Host/Origin/CSP checks and idle auto-shutdown. Evaluate **Slint 1.19.1** (software renderer + integrated `SystemTrayIcon`) as the first self-contained native window alternative, and benchmark real steady-state RSS/PSS/`phys_footprint` before locking memory budgets (upstream Tauri v2 Hello World peaks at ~343.5 MiB on Linux startup; Slint's macOS example uses ~73 MiB open).

### Pillar 5 · Harness Integration & Non-Routed OpenAI Surface ([05](05-harness-mcp-and-openai-surface.md))
- **MCP notification reality:** Push updates (`listChanged`, `resources/subscribe` / 2026 `subscriptions/listen`) are inconsistent across Claude Code (no auto resource refresh in `-p`/Agent SDK), OpenCode (catalog invalidation), and Codex CLI (`mcp_tool_list_changed` off by default). **Never rely on dynamic tool-catalog mutation or push subscriptions** for live availability—keep two fixed MCP tools (`popcorn_availability`, `popcorn_chat`) and query fresh snapshots before dispatch.
- **Concrete Harness paths:**
  - **OpenCode:** Configure one `@opencode/ai/providers/openai-compatible` provider per explicit binding (`http://127.0.0.1:7410/e/<id>/v1`) and launch concurrent tasks via `opencode run --model desk/coder-8b ... & opencode run --model mini/coder-8b ...`, or refresh dynamically via `ctx.provider.transform` + `ctx.provider.reload()`.
  - **Claude Code:** Custom gateway endpoints expect Anthropic Messages (`/v1/messages`), not Chat Completions. Delegate to Popcorn via MCP (`mcp__popcorn__popcorn_availability`, `mcp__popcorn__popcorn_chat`) or CLI (`popcorn chat --endpoint <id>`)—including inside parallel background subagents.
  - **Codex CLI:** Explicitly rejects `wire_api = "chat"` in provider configs. Delegate via Popcorn's local MCP tools or CLI.
  - **Python / Node OpenAI SDKs:** Instantiate one client per selected binding URL with `max_retries=0` / `maxRetries: 0` so automatic SDK retries never mask preemption or silently duplicate work.
- **Token-efficient availability snapshot (~406 bytes minified vs ~590 bytes object-per-row):** Return a columnar JSON table (`id, node, target, state, age_s, queue, start_s, tok_s, quiet_in_s, next_open_s, basis`) with `ttl_s`, pagination cursor, and explicit `null` for unknowns. Making `quiet_in_s` and `start_s + output_tokens / tok_s` first-class lets a frontier Harness mathematically verify whether a job finishes before Quiet Hours.

---

## 5. Prior-Art Synthesis: Adopt, Adapt, Avoid

We audited the full source code, issues, and PRs of **[graze-social/cocore](https://github.com/graze-social/cocore)** (commit `620f8ca`, v0.9.63 — ATProto federated compute cooperative, Rust provider + TS advisor/console + Swift macOS shell) and **[Nehanth/pooled](https://github.com/Nehanth/pooled)** (commit `328dc62`, v2.0.0/2.0.1 — JS/WebGPU/PeerJS/WebRTC distributed multi-GPU inference rooms).

| Pattern / Mechanism | Prior Art Source | Disposition | How Popcorn Applies It |
|---|---|---|---|
| **Runtime capability canary probes** (test forced tool-call & JSON schema before advertising) | Cocore (`openai_http.rs`, Issue #166) | **Adopt** | Run startup canary checks per `(model revision, runtime, config)` and expose verified capabilities in `popcorn_availability` so Harnesses don't hit broken tool parsers. |
| **Load-generation invalidation on preemption** | Pooled (Issue #354, PR #427) | **Adopt** | Assign a monotonic load ID per Compute Target; invalidate it *before* cancelling work so a slow startup callback can never publish stale readiness after Member return. |
| **Bounded admission gate + typed pre-generation rejection** | Cocore (`admission.rs`, Issue #202) & Pooled (`http.js`) | **Adopt** | Enforce 1 running request (optional 1 cancellable waiter) per Compute Target across all Collectives; return HTTP `429`/`503` without writing false usage receipts. |
| **Explicit loopback hardening & stream failure semantics** | Pooled (`http.js`, `openai.js`) & Cocore (Issue #204, PR #255) | **Adopt** | Bind `127.0.0.1` only, validate `Host`/`Origin`, require local auth, cancel backend immediately on client disconnect, and emit stream error without synthetic `[DONE]`. |
| **Coverage, truncation & unknown-gap reporting** | Cocore (`model-activity.ts`) | **Adopt** | Report exact coverage fractions and truncation markers on history/forecasts; never treat silent/sleeping periods as idle or zero demand. |
| **State-replay regression guard (`A → B → A`)** | Cocore (PR #284, PR #283) | **Adopt** | Deduplicate synced events by `(writer, epoch, seq)` identity rather than content hash alone so legitimate returns to an earlier state replay properly. |
| **Fail-closed schedule parsing & download byte reservation** | Cocore (`schedule.rs`, `ModelsView.swift`) & Pooled (`roomnode.js`) | **Adapt** | Reject invalid Quiet Hours configs by preserving prior restrictions/pausing (never failing open); reserve disk bytes before starting downloads and run dry-run fit explanations. |
| **Bounded, non-relayed peer weight transfers** | Pooled (`room.js`, `ice.js`, PR #430) | **Adapt (Fog / Phase 2+)** | Reuse 64 KiB chunked direct-only transfers for a future Household weight cache, adding enforced disk quotas and independently trusted content digests (flagged missing in Pooled's `SECURITY.md`). |
| **Centralized WebSocket advisor / creator-authoritative roster** | Cocore (`infra/advisor`) & Pooled (`room/authz.js`) | **Avoid** | Both fail when the coordinator/creator is offline. Popcorn Nodes authorize locally from signed per-Collective state over direct Iroh connections. |
| **Open-dispatch auto-retry router & shared room queue** | Cocore (`inference-dispatch.server.ts`) & Pooled (`cli/lib/room.js`) | **Avoid** | Violates Popcorn's "never a router" invariant. Apply Cocore's *explicit-pin single-attempt* rule to **every** Popcorn binding. |
| **One-way friends list, HTTP 402 payment gates & zero-token free metering** | Cocore (`friends.server.ts`, `admission.server.ts`, `advisor.rs`) | **Avoid** | Popcorn uses mutual/Collective revocable grants, zero hard lockouts, and real measured token/time accounting for social reciprocity visibility. |
| **WAN cross-GPU activation sharding & screen wake-locks** | Pooled (`README.md` bench: 27.9 → 7.2 tok/s @ 50 ms delay; `protocol.md`) | **Avoid (Phase 1)** | Confirms keeping single-Node execution for Phase 1 and keeping cross-home sharding parked in Fog of War. Never wake-lock a Member's screen against their power policy. |

---

## 6. Consolidated Prototype Acceptance Gates

Before freezing v0.1 defaults in the final specification, our research identifies **eight concrete measurements** that cannot be inferred from docs alone:

1. **Idle resource budget across Collectives:** Measure baseline-adjusted RSS/PSS/`phys_footprint`, wakeups/min, and bytes/hour on Linux, macOS, and Windows with 1 vs 4 Collectives comparing direct Iroh streams, `iroh-docs`, and private `rust-libp2p`.
2. **Real-world NAT & relay survival:** Stratify residential NAT, double NAT, CGNAT, and cellular handoffs; stream SSE >120s and >128 KiB over forced relays; packet-capture Household LAN to verify **zero WAN bytes**.
3. **Preemption & true VRAM recovery latency:** Measure p50/p95/p99 from Member input / fullscreen game launch / Quiet Hours boundary to (a) admission close, (b) stream abort, (c) child reap, and (d) verified OS VRAM / Apple unified wired-memory reclamation + competing allocation success.
4. **Stale-readiness & crash resilience:** Preempt mid-load, kill the Node mid-generation, verify zero orphan `llama-server` processes, zero leaked VRAM, and zero stale readiness callbacks reviving admission.
5. **UI memory delta & self-triggering test:** Measure `tray-icon` + on-demand web UI vs Slint software renderer across 10 open/close cycles; confirm opening settings never triggers a false GPU-pressure pause.
6. **Direct-endpoint scaling & Harness interop:** Test 15, 100, and 500+ bindings with 1/8/32 concurrent requests across OpenCode (tool calls + streaming), Claude Code (MCP/CLI subagents), Codex CLI (MCP/CLI), and Python/Node SDKs (`max_retries=0`); verify zero cross-Node substitutions on failure.
7. **Partition, replay & revocation correctness:** Partition 8 Nodes for 1h / 7d / 45d; test `A → B → A` replay, duplicate receipts, lost-key recovery, and revoking a Member in Collective A while keeping Collective B intact.
8. **Mobile foreground handoff & battery:** Measure Wi-Fi ↔ cellular reconnect p50/p95, idempotent admin command reconciliation after iOS suspension / Android Doze, and energy delta vs disconnected baseline.

---

## 7. Next Step: Unblocked Wayfinder Frontier

All 7 research tickets are now closed on [map.md](../../.scratch/popcorn-spec/map.md). The next phase moves to one-per-session `grilling` tickets to lock product & protocol decisions on top of this research:

1. **[Define Member identity, multi-Collective membership, invitations, and key lifecycle](../../.scratch/popcorn-spec/issues/06-grilling-identity-collectives-and-trust.md)** — Resolve roster governance (majority vs deadlock recovery), revocation lease windows, multi-Node key delegation, and Collective priority rules.
2. **[Design user-first scheduling, Quiet Hours, idle/game detection, and VRAM preemption](../../.scratch/popcorn-spec/issues/08-grilling-node-scheduling-vram-and-preemption.md)** — Lock the availability state machine, grace-period vs hard-abort rules, multi-Compute-Target independence, and disk quota enforcement.
3. **[Design the non-routed 1:1 OpenAI endpoint model, CLI, and MCP contract](../../.scratch/popcorn-spec/issues/09-grilling-direct-endpoints-and-harness-contract.md)** — Lock binding URLs/IDs, exact `popcorn_availability` / `popcorn_chat` schemas, capability canary exposure, and cold-model load semantics.

### Index of Individual Primary-Source Reports
- [01 · Serverless state, membership and availability history](01-serverless-state-and-history.md)
- [02 · P2P NAT traversal and inference transport](02-p2p-nat-and-inference-transport.md)
- [03 · Inference runtimes and VRAM preemption](03-inference-runtime-and-vram-preemption.md)
- [04 · Idle detection and desktop UI](04-idle-detection-and-desktop-ui.md)
- [05 · Harness integration and direct Chat Completions](05-harness-mcp-and-openai-surface.md)
- [16 · Cocore prior art for Popcorn](16-cocore-prior-art.md)
- [17 · Nehanth/pooled as prior art for Popcorn](17-pooled-prior-art.md)
- [18 · Post-quantum transport, identity and bounded history](18-pqc-transport-identity-and-storage.md) · [ADR-0002](../adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md)
