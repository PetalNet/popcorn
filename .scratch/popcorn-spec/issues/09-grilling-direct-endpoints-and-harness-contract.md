# Design the non-routed 1:1 OpenAI endpoint model, CLI, and MCP contract

Type: grilling
Status: resolved
Blocked by: 02, 05

## Question

Locking Popcorn's "never a router" invariant:
1. How are explicit 1:1 OpenAI Chat Completions endpoints addressed and exposed on the client machine so arbitrary concurrent clients/Harnesses (dozens to thousands) can target specific peer Nodes and models directly over P2P tunnels without any opaque router?
2. What exact CLI commands and MCP tools/resources expose live Collective availability, installed/loaded models, Quiet Hours countdowns, and historical forecasts to Harnesses (Claude Code, OpenCode, manual users)?
3. What happens when a Member targets an installed-but-unloaded ("cold") model on a remote Node — explicit load semantics, cold-start timeout, and streaming status?

## Answer

Glossary terms `Endpoint Binding` and `Capability Canary` added to [CONTEXT.md](../../../CONTEXT.md).

1. **Immutable 1:1 Loopback Endpoint Bindings ("Never a Router")**
   - **Addressing**: Single local loopback HTTP listener (`127.0.0.1:7410`) serving immutable, opaque per-binding base paths (`/e/<binding_id>/v1`) backed by a lazy local registry — scaling cleanly to thousands of addressable bindings on one socket. For clients that drop URL path prefixes, provide on-demand port aliases via `popcorn bind --port <N> <binding_id>`.
   - **Strict Immutability**: Each `binding_id` maps 1:1 to `(Collective, Node, Compute Target, exact model revision)`. If a remote Node updates a model's quantization/revision or removes it, the old `binding_id` returns HTTP `410 Gone` (`binding_superseded`) and a fresh `binding_id` is minted — zero silent swaps or fallback routing.
   - **Local Loopback Security**: Single per-user local bearer token stored in `0600` config / OS Keychain (referenced via `POPCORN_LOCAL_TOKEN` for SDKs/OpenCode, never printed into MCP tool results), paired with strict `Host: 127.0.0.1:*` and reject-`Origin` checks to defeat browser CSRF and DNS rebinding.

2. **Cold-Model Loading, Bounded Admission & Capability Canaries**
   - **Cold-Start Loading**: Explicitly targeting a `cold` (installed-but-unloaded) Endpoint Binding auto-loads the model on demand if the Compute Target is idle (or holding only an unused warm-idle model), streaming SSE keep-alives during load with a **60-second** cold-start timeout. If the Target is actively serving another model, return HTTP `409`/`503` immediately (never evicting an active peer request for a cold swap).
   - **Bounded Admission Gate**: **1 running + 1 cancellable wait slot** per Compute Target across all Collectives, ordered by local Priority Tier. Excess concurrent requests receive immediate HTTP `429` (`queue_full`) with zero Usage Receipts recorded. Client disconnect immediately cancels waiting or active backend work.
   - **Fail-Fast Capability Canaries**: Every `(model revision, runtime, config)` executes startup **Capability Canaries** (`chat`, `stream`, `tools`, `json_schema`, `vision`) and publishes verified flags + `max_context_tokens`. Requests using unverified/unsupported fields fail fast with HTTP `400` (`unsupported_capability`) before touching the GPU (with an opt-in power-user bypass flag/header).

3. **Mid-Stream Preemption & Failure Contract (Resolves Preemption Recovery Fog Item)**
   - **HTTP/SSE**: Emit a typed SSE error event (`node_preempted`, `quiet_hours`, `peer_disconnected`) and close the stream **without** a synthetic `data: [DONE]` marker (or return HTTP `503`/`429` with typed JSON error + `Retry-After` before headers).
   - **MCP/CLI (`popcorn_chat`)**: Return structured status `{ "status": "interrupted", "reason": "...", "partial_text": "...", "usage": {...} }`, keeping partial output strictly separated from successful completions so the Harness explicitly decides whether to retry elsewhere or finish on its frontier model. SDK guides mandate `max_retries=0` / `maxRetries: 0`.

4. **Lean MCP Surface, CLI Parity & Harness Integration**
   - **MCP Server (`popcorn mcp`, stdio)**: Strictly **3 stable tools** — `popcorn_availability` (compact columnar snapshot + opt-in `horizon_s` forecast), `popcorn_endpoint_info` (detailed limits, canary results, & forecasts on demand), and `popcorn_chat` (single explicit request by `endpoint_id`, zero routing, zero tokens leaked into model context).
   - **CLI Parity**: `popcorn availability`, `popcorn endpoint` (including `--id <id> --json` for SDK adapters), `popcorn chat`, `popcorn bind`, `popcorn status`, and **`popcorn opencode export`** generating explicit per-binding OpenCode provider configs (e.g., `billy-4090/coder-8b`) with zero opaque routing (optional live OpenCode reload plugin later). Claude Code and Codex CLI delegate explicitly via MCP/CLI.
