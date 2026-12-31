# Evaluate Harness integration patterns for non-routed multi-endpoint offloading

Type: research
Status: resolved

## Question

Popcorn explicitly refuses to be an automatic router: instead, Harnesses (Claude Code, OpenCode, Codex CLI, and MCP-capable agents) inspect live & forecasted Collective availability via CLI or MCP and explicitly choose which direct 1:1 OpenAI Chat Completions endpoints to call.

Investigate against primary sources:
1. **MCP specification & client capabilities**: Tools, Resources, Resource Templates, and dynamic `listChanged` / resource subscriptions — which features are actually supported today by Claude Code, OpenCode, and major MCP hosts?
2. **Multi-endpoint OpenAI Chat Completions usage in Harnesses**: How do OpenCode, Claude Code (e.g., subagents, bash/CLI delegation, MCP tool wrappers, custom providers), and OpenAI-compatible SDK clients configure or invoke multiple dynamic OpenAI base URLs concurrently (dozens to hundreds of distinct peer endpoints without a router)?
3. **Availability telemetry shape**: What concise, token-efficient schema for live Node availability, loaded vs cold models, estimated speed, queue depth, and Quiet Hours countdown gives a frontier Harness the clearest signal to decide whether to offload a task vs keep it on the frontier model?

## Answer

Expose **stable CLI and MCP query/dispatch tools** for fresh Collective availability alongside **explicit 1:1 loopback OpenAI Chat Completions endpoints** (`/e/<binding>/v1`), keeping every routing and retry decision strictly inside the Harness.

- **MCP notification variance**: Dynamic `listChanged`/resource refresh differs across Claude Code, OpenCode, and Codex CLI (where tool-list refresh is off by default), so Harnesses should invoke a fresh availability query before dispatch rather than relying solely on push updates.
- **Harness-specific endpoint patterns**: **OpenCode** supports direct per-endpoint provider IDs (`--model provider/model`); **Claude Code** (custom endpoints expect Anthropic Messages) and **Codex CLI** (rejects `wire_api = "chat"`) should invoke Chat-only Popcorn endpoints explicitly via Popcorn's MCP or CLI delegation tools.
- **SDK concurrency**: OpenAI Python/Node SDK clients can bind 1:1 per endpoint URL concurrently with automatic retries disabled so Harnesses explicitly own failure/preemption recovery.
- **Availability telemetry**: Return freshness timestamp, model residency (hot vs cold), queue depth, estimated TTFT, decode tok/s, and Quiet Hours countdown so the frontier Harness can judge whether a task finishes before preemption.

**Full report**: [05-harness-mcp-and-openai-surface.md](../../../docs/research/05-harness-mcp-and-openai-surface.md) (branch `research/harness-mcp-and-openai-surface`).
