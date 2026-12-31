# Design zero-CLI onboarding, hardware capability matching, and model catalog management

Type: grilling
Status: resolved
Blocked by: 03, 04, 06

## Question

Define the end-to-end onboarding and local model management experience for both non-CLI household Members and CLI power users:
1. After installing Popcorn, how does the Node automatically set up its inference backend, profile all Compute Targets, and recommend safe, runnable models/quantizations?
2. How does a Member configure their disk quota, choose which models their Node is allowed to download/run per Compute Target, and join their first Collective?
3. How does optional Harness linking work during onboarding (e.g., one-click Claude Code / OpenCode MCP or CLI setup, or skipping entirely for contribute-only or manual-only Members)?

## Answer

Glossary terms `Model Catalog` and `Model Descriptor` added to [CONTEXT.md](../../../CONTEXT.md).

1. **Zero-CLI Guided Onboarding (with Full `popcorn init` CLI Parity)**
   - **Collective-Aware 5-Step Flow**:
     1. **Identity**: Create a new Member (display name + 24-word recovery secret backup on first Admin Device) OR pair as a Worker Node to an existing Admin Device via 146-byte QR commitment.
     2. **Automatic Hardware Scan & Backend Setup**: Probe all Compute Targets, let the Member name the Node (e.g., `"Billy's 4090"`), choose default `Sharing Profile` (`Auto` / `Dedicated`), and set weekly `Quiet Hours` (plus opt-in desktop keep-awake on AC). Auto-select the best verified GPU backend — embedded Metal on Apple Silicon, CUDA on NVIDIA if driver matches else automatic Vulkan fallback with a friendly driver-update nudge, Vulkan on AMD — auto-fetch pinned accelerator binaries, and run a 1-second self-test before marking Targets ready.
     3. **Create or Join Collective** *(runs BEFORE starter models when joining via an Invite Ticket)*: Redeem a 146-byte QR/blob `Invite Ticket`, create a new Collective, or skip to personal-only mode.
     4. **Model Storage Quota & Starter Models**: Set the Node's `Model Storage Quota` (with a clear GB usage bar). When joining an existing Collective, highlight **"Models your Collective already uses or is requesting"** (filtered to `Great Fit` + remaining quota) right alongside curated starter picks.
     5. **Optional Harness Linking**: Auto-detect installed `claude`, `opencode`, and `codex` binaries on `PATH`; offer 1-click safe MCP/CLI registration (showing config diff + backup before editing) and `popcorn opencode export`, plus a copyable starter prompt snippet explaining how to inspect `popcorn_availability` before offloading — with a prominent **Skip (Contribute Only / Manual Use)** option.

2. **Pluggable Multi-Source Model Catalogs & Canonical Model Descriptors**
   - Inspired by Open WebUI's Hugging Face GGUF browser + custom catalogs, Popcorn treats catalogs as pluggable sources all resolving into one canonical **`Model Descriptor`** (pinned revision, content SHA-256, GGUF header metadata, exact byte size, context limits, source URLs):
     1. **Bundled Curated Starter Catalog** (offline-first, signed static JSON refreshable from signed static releases — zero central server).
     2. **Built-In Live Hugging Face GGUF Browser** (live search + per-quantization size, multimodal tags, and instant hardware-fit comparison before downloading).
     3. **Custom & Collective-Subscribed Catalogs** (Members or Collectives can subscribe to or share custom JSON catalogs — e.g., friend-group coding/fine-tune lists or private mirrors).
     4. **Direct URL / Local `.gguf` Import**.
   - Because every source yields a canonical `Model Descriptor`, **any model in any catalog** (including custom Collective catalogs) can be fit-checked locally and requested across a Collective in Phase 2.

3. **Hardware Fit Tiers, Per-Target Allowlist Schema & Download Integrity**
   - **Three Clear Fit Badges per Compute Target**: **`Great Fit`** (fits entirely inside Target memory + Member reserve at full recommended context), **`Tight Fit`** (fits cleanly at reduced context e.g., 8K, labeled transparently), and **`Won't Fit`** (hidden by default behind an expandable exact GiB breakdown of weights + KV + reserve).
   - **Per-Compute-Target Model Policy Schema**: Phase 1 downloads and pins selected starter models per Compute Target while storing distinct `pinned_installed`, `allowed`, and `blocked` lists so Phase 2 model requests and Phase 3 model policies drop in without migrations.
   - **Zero-Trust Download Integrity**: Strict SHA-256 verification for both signed `llama-server` accelerator packages and GGUF weights (custom HF imports verify against HF LFS SHA-256), resumable chunked downloads, upfront `Model Storage Quota` byte reservations, and atomic staging swaps with clean rollback on failure.
