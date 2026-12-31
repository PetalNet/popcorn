# Design user-first scheduling, Quiet Hours, idle/game detection, and VRAM preemption

Type: grilling
Status: resolved
Blocked by: 03, 04

## Question

Define the complete user-respecting Node availability & resource lifecycle:
1. How do scheduled **Quiet Hours** (when the Node is off-limits to the Collective), automatic keyboard/mouse idle detection, and GPU-heavy app (e.g., gaming / video editing) triggers interact?
2. When a Member returns to their machine mid-inference, what is the exact preemption policy — graceful drain of the current completion while blocking new requests vs immediate abort vs pause/checkpoint — and how fast is full VRAM/unified-memory unloading guaranteed?
3. How are disk space quotas enforced for model downloads, and how are multiple Compute Targets on a single Node scheduled independently (e.g., primary gaming GPU pauses while secondary GPU or CPU stays available)?

## Answer

Glossary terms `Quiet Hours`, `Sharing Profile`, and `Model Storage Quota` added to [CONTEXT.md](../../../CONTEXT.md).

1. **Per-Compute-Target Sharing Profiles & Node-Wide Overrides**
   - **Three explicit Sharing Profiles** configurable per Compute Target:
     - **`Auto`** *(default for interactive desktops/laptops)*: Requires affirmative fresh OS idle evidence, allowed power/thermal state, no fullscreen/GameMode/watchlist conflict, and open schedule outside Quiet Hours.
     - **`Dedicated`** *(for headless Mac minis / home servers)*: Always-on outside Quiet Hours with no graphical-session idle requirement.
     - **`Manual`**: Shares only when explicitly enabled by the Member.
   - **Multi-Compute-Target Independence**: Each Compute Target runs its own supervised `llama-server` child and policy (e.g., primary gaming GPU on `Auto` while a secondary headless GPU stays `Dedicated`). **CPU Compute Targets default to disabled** unless explicitly opted in. One-click Node-wide **Quiet Hours** and **Manual Pause** always override every Compute Target and Collective.

2. **Tiered Preemption, VRAM Eviction & Anti-Thrashing State Machine**
   - **Start Paused**: Node starts paused until fresh idle/eligibility checks pass. Every Compute Target load carries a monotonic **load-generation ID** invalidated *before* cancellation so late startup callbacks can never reopen admission (Pooled Issue #354 / PR #427 guard).
   - **Tiered Preemption Urgency**:
     - **Normal Member return (keyboard/mouse wake)**: Close new admission immediately, gracefully drain the active completion up to a configurable cap (**15 seconds default**), then abort the stream and reap the `llama-server` child process tree (Unix process group `SIGTERM` → `SIGKILL`; Windows Job Object kill-on-close).
     - **Fullscreen game / GPU-heavy app / Manual "Stop Now"**: **Immediate 0-second hard abort & reap** to relinquish VRAM instantly.
     - **Scheduled Quiet Hours boundary**: Stop admitting new requests whose estimated completion time exceeds `quiet_in_s`, and hard-evict anything still running at the exact Quiet Hours start time.
   - **Anti-Thrashing Defaults**: **5-minute** idle threshold to enter `offered`, **10-minute** warm-idle hold while remaining idle (then unload model), optional **3-second** brief-bump input filter, and **2-minute** post-return cooldown before re-entering sharing. Phase 1 makes no mid-stream KV-cache pause/resume promise; aborted streams surface explicitly to the Harness.

3. **Quiet Hours, Power, Thermals & Layered Contention Protection**
   - **Quiet Hours**: Weekly recurring blocks per day-of-week (supporting midnight wrap and DST-safe local time) plus one-click temporary overrides (`"Pause 2h"`, `"Pause until tomorrow"`). **Strictly fail-closed**: invalid or corrupt schedule configs preserve the last valid restrictions or pause sharing rather than failing open.
   - **Power, Thermals & Sleep**: **AC-only** by default on battery-equipped machines (immediate drain/pause on unplug, with an optional battery-floor override), OS thermal-pressure veto (`serious`/`critical` on macOS, high-temp threshold where available), and an **opt-in** `"Keep awake while plugged in & outside Quiet Hours"` toggle (offered clearly during desktop/server onboarding; default **OFF** on laptops — never wake-locking screens silently).
   - **Layered GPU Contention Defense**: Combine OS idle sensing, fullscreen/GameMode signals, an editable **app-process watchlist** (games, Blender, Premiere, OBS, etc.), and pre-admission GPU-idle checks. Where an OS cannot attribute competing mid-inference GPU workloads (e.g., macOS / Windows WDDM), disclose the limitation clearly and offer a strict-isolation opt-in toggle rather than disabling GPU sharing outright.

4. **Physical Memory-Pool Reserves & Model Storage Quota**
   - **Physical Memory-Pool Reserves**: Track shared physical memory pools once (never double-counting CUDA+Vulkan on one card or CPU+Metal on Apple Silicon). Enforce configurable Member reserves (defaults: **≥25% or ≥8 GiB free** on Apple unified memory capped below `recommendedMaxWorkingSetSize`; **≥1 GiB free** on discrete GPUs) and reject silent CPU offload spill or context truncation.
   - **Model Storage Quota**: Hard upfront byte reservation covering completed model weights, in-progress partial downloads, and auto-fetched runtime binaries (separate from the 128 MiB/Collective SQLite history budget). Never silently delete a Member's pinned models — reject excess downloads with a clear free-space / unpin prompt (with opt-in LRU auto-eviction limited strictly to unpinned models).
