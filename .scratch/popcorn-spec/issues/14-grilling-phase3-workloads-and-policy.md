# Design Phase 3 non-LLM workloads and model/inference security policies

Type: grilling
Status: resolved
Blocked by: 03, 08, 09

## Question

Design clean architectural seams in Phase 1 so Phase 3 capabilities drop in without rewrites:
1. **Non-LLM workloads (e.g., image generation)**: How should the Node's backend abstraction, endpoint surface, and preemption policy (e.g., letting an active image generation finish while blocking new requests when the owner wakes up) generalize beyond OpenAI Chat Completions?
2. **Model & inference security policies**: What opt-in controls should a Node owner have to block specific models/categories or apply optional per-Collective / inference-level policy checks without violating privacy expectations inside trusted Collectives?

## Answer

### 1. Non-LLM Workload Seam (`WorkloadKind` + Same 1:1 Surface)
- **Typed `WorkloadKind` trait** in the Rust Node core: `chat_completions` (Phase 1), `embeddings` (Phase 1/3), `image_generation` (Phase 3, e.g., `stable-diffusion.cpp` / Flux / SDXL), and `audio_transcription` (Phase 3).
- **Same non-routed 1:1 `Endpoint Binding` surface**: Every workload binds explicitly to `/e/<binding_id>/v1/*` using OpenAI-standard sub-paths (`/v1/chat/completions`, `/v1/embeddings`, `/v1/images/generations`, `/v1/audio/transcriptions`), declared explicitly in canonical `Model Descriptors` and `Availability Offers` so Harnesses never guess capabilities.
- **Supervised single-model worker child per Compute Target**: Each workload backend implements the same lifecycle contract (load with memory-pool cap, health/canary probe, monotonic `loadGen`, drain, and 0s hard reap) so VRAM eviction and preemption stay uniform.

### 2. Workload-Aware Preemption for Atomic Jobs
- **Gentle OS wake (`Auto` idle end)**: Immediately closes new admissions on the Compute Target and grants atomic non-streaming workloads (`image_generation`) a configurable finish grace window (default **45s**, vs. **15s** for streaming LLM completions) so an in-flight image finishes instead of discarding completed diffusion steps.
- **Unconditional hard-reap override**: **Fullscreen game detection** and **Manual `Stop Now`** ALWAYS hard-reap the worker child in **0s** and free VRAM immediately regardless of workload type.

### 3. Prompt Privacy & Node-Side Observability (Resolves Fog Item)
- **Zero-retention by default**: Popcorn never writes prompts, completions, or generated images to disk, local logs, SQLite, or `Usage Receipts` — payloads exist strictly in volatile RAM/VRAM during execution. `Usage Receipts` record only metadata (requester, model revision, token/step counts, GPU-seconds, completion/preemption outcome).
- **Honest trust-boundary disclosure**: Onboarding and Harness docs explicitly state that the serving Node processes inference plaintext in volatile memory (inside invite-only trusted Collectives; hardware GPU TEE enclaves are not required).
- **Mandatory transparency for local filtering**: If a Node owner enables any Phase 3 inference policy filter, their `Availability Offer` MUST advertise `policy_filtered: true` so consuming Members and Harnesses know before sending prompts.

### 4. Layered Opt-In Model & Inference Security Policies
- **Phase 1–2 foundation**: Per-Compute-Target and per-Collective **model/workload/tag allowlists & blocklists** (e.g., allow `Family` to run `image_generation` or abliterated models while restricting `Close Friends` to coding LLMs) plus hard resource caps (max tokens, diffusion steps, image resolution).
- **Phase 3 opt-in inference policy hook**: Optional local, zero-log **policy classifier hook** (e.g., local safety classifier model on the Node) that evaluates prompts/outputs in volatile memory without storing content and returns a typed `policy_rejected` error (never silently mutating output). Disabled by default; transparently advertised via `policy_filtered: true`.
