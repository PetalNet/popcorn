# Evaluate Harness integration patterns for non-routed multi-endpoint offloading

Type: research
Status: open

## Question

Popcorn explicitly refuses to be an automatic router: instead, Harnesses (Claude Code, OpenCode, Codex CLI, and MCP-capable agents) inspect live & forecasted Collective availability via CLI or MCP and explicitly choose which direct 1:1 OpenAI Chat Completions endpoints to call.

Investigate against primary sources:
1. **MCP specification & client capabilities**: Tools, Resources, Resource Templates, and dynamic `listChanged` / resource subscriptions — which features are actually supported today by Claude Code, OpenCode, and major MCP hosts?
2. **Multi-endpoint OpenAI Chat Completions usage in Harnesses**: How do OpenCode, Claude Code (e.g., subagents, bash/CLI delegation, MCP tool wrappers, custom providers), and OpenAI-compatible SDK clients configure or invoke multiple dynamic OpenAI base URLs concurrently (dozens to hundreds of distinct peer endpoints without a router)?
3. **Availability telemetry shape**: What concise, token-efficient schema for live Node availability, loaded vs cold models, estimated speed, queue depth, and Quiet Hours countdown gives a frontier Harness the clearest signal to decide whether to offload a task vs keep it on the frontier model?
