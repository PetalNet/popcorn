# 05 · Harness integration and direct Chat Completions

**Research date** 2026-12-31 · **Scope** Phase 1 · **Status** Recommendation for prototype

[Ticket 05](../../.scratch/popcorn-spec/issues/05-research-harness-mcp-and-openai-surface.md) · [Popcorn glossary](../../CONTEXT.md) · [Architecture constraints](../../.scratch/popcorn-spec/map.md) · [Availability evidence](01-serverless-state-and-history.md)

This review uses official documentation and source code. Branch references describe the inspected implementation. The examples propose a Popcorn contract. Installed versions, latency and concurrency limits require runtime tests.

## Phase 1 recommendation

**Expose two stable, local MCP tools and equivalent CLI commands.** The Harness first requests a filtered snapshot, then chooses one exact endpoint per task or keeps the task on its frontier model. A direct SDK call or an explicit invocation tool sends one request to the chosen Node. A single local MCP server can serve every Collective the calling Member can access. No peer needs its own MCP server or tool definition.

- `popcorn_availability(collective, model?, input_tokens?, horizon_s?, limit?, cursor?)` and `popcorn availability --json` return the same compact snapshot. Filter by the requested constraints, preserve stable identity order, report truncation and allow paging. Include cold choices and upcoming changes when requested.
- `popcorn_chat(endpoint_id, messages, max_completion_tokens)` and `popcorn chat --endpoint ID` make one explicit Chat Completions request. Require an endpoint ID even for a single candidate. Resolve it locally to the exact Collective, Node, Compute Target, model and tunnel address. Reject stale or unavailable targets with a reason. Never substitute another endpoint or retry on a different Node. The Harness decides whether to refresh, retry or keep the work.
- Keep the local endpoint registry authoritative. Expose base URLs and models through an explicit CLI lookup for SDK consumers. For model-facing results, use short opaque endpoint IDs scoped to the local registry. Never reuse an ID or URL for a different binding. Keep credentials outside model context. A local lookup such as `popcorn endpoint --id a7 --json` returns the base URL, model and credential reference to the SDK adapter.

## MCP feature support

The protocol distinguishes callable tools (`tools/list`, `tools/call`) from readable resources (`resources/list`, `resources/read`) and parameterized URI templates (`resources/templates/list`). Tools can return structured JSON with an output schema and a text representation for clients that consume text. A template advertises a URI pattern, and the client reads an expanded URI. [MCP tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools) · [MCP resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)

Catalog changes and live values have different signals. A server advertising `listChanged` signals changes to a tool or resource catalog with `notifications/tools/list_changed` or `notifications/resources/list_changed`. A server advertising `resources.subscribe` can notify a watcher of a particular URI with `notifications/resources/updated`. The watcher reads again for the new value. The 2025-11-25 revision uses `resources/subscribe` for URI watches. The 2026-07-28 revision uses `subscriptions/listen` with `toolsListChanged`, `resourcesListChanged` or `resourceSubscriptions` filters. [2025 resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources) · [2026 resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources) · [2026 tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools) · [Revision changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)

Claude Code v2.1.323 and later can use the 2026 revision with compatible servers and fall back to the earlier handshake. Support for a catalog notification establishes neither a URI watch nor automatic replacement of text already in the Harness context. [Claude Code client runtimes](https://code.claude.com/docs/en/mcp#mcp-client-runtimes) · [MCP subscriptions](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions)

| Harness or host | Tools | Resources | Resource Templates | Tool list changes | Resource list changes | Per-URI updates |
|---|---|---|---|---|---|---|
| [Claude Code interactive](https://code.claude.com/docs/en/mcp#use-mcp-resources) | Yes | List, read, @ attachment | Unverified | [Refresh](https://code.claude.com/docs/en/mcp#dynamic-tool-updates) | [Refresh](https://code.claude.com/docs/en/mcp#dynamic-tool-updates) | Unverified |
| [Claude Code `-p` and Agent SDK](https://code.claude.com/docs/en/mcp#dynamic-tool-updates) | Yes | [List/read tools](https://code.claude.com/docs/en/tools-reference), plain text @ in `-p` | Unverified | Refresh | No automatic refresh | Unverified |
| [OpenCode dev](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/tool/plugin/mcp-resource.ts) | [Yes](https://opencode.ai/docs/mcp-servers/) | List and read | Listed, fill URI before reading | [Refresh](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/mcp/connection.ts) | [Catalog invalidation](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/mcp/client.ts) | Unverified |
| [Codex CLI main](https://developers.openai.com/codex/mcp/) | Yes | [List and read](https://github.com/openai/codex/blob/main/codex-rs/core/src/tools/handlers/mcp_resource_spec.rs) | [Separate list tool](https://github.com/openai/codex/blob/main/codex-rs/core/src/tools/handlers/mcp_resource_spec.rs) | [Opt-in, off by default](https://github.com/openai/codex/blob/main/codex-rs/features/src/lib.rs) | Unverified | Unverified |
| [VS Code editor MCP client](https://code.visualstudio.com/api/extension-guides/ai/mcp) | Yes | Browse, attach | Parameter picker | [Refresh](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/mcp/common/mcpServer.ts) | [Handler emits event](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/mcp/common/mcpServerRequestHandler.ts) | [Filesystem watch](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/mcp/common/mcpResourceFilesystem.ts) |
| [Grok Build](https://docs.grok.com/build/agents-window/mcp.md) | Yes | Supported | Unverified | Unverified | Unverified | Unverified |
| [ChatGPT web plugins](https://developers.openai.com/codex/mcp/) | Remote tools | [Optional app UI resource](https://developers.openai.com/plugins/concepts/mcp-server) | Unverified | Unverified | Unverified | Unverified |

**Reading the matrix.** Unverified means the cited implementation or documentation does not establish that behavior. A handler may invalidate a cache without delivering new text to the model. The VS Code row covers the editor client, including the deprecated Local Harness. Test native Copilot separately. ChatGPT web's remote connection would require a separately reachable service, so the local stdio design targets local Harnesses. [VS Code compatibility notes](https://code.visualstudio.com/api/extension-guides/ai/mcp) · [ChatGPT and Codex connection modes](https://developers.openai.com/codex/mcp/)

- Claude Code retains the previous catalog after a refresh failure. Its event subscription feature is distinct from watching a resource URI. [Dynamic updates](https://code.claude.com/docs/en/mcp#dynamic-tool-updates) · [MCP events](https://code.claude.com/docs/en/mcp#subscribe-to-events-from-an-mcp-server)
- OpenCode's `list_mcp_resources` includes templates and `read_mcp_resource` takes a concrete URI. The client requests catalog changes and the connection signals resource changes. [Resource tools](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/tool/plugin/mcp-resource.ts) · [Client](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/mcp/client.ts) · [Connection](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/mcp/connection.ts)
- Codex exposes `list_mcp_resources`, `list_mcp_resource_templates` and `read_mcp_resource`. Its `mcp_tool_list_changed` flag controls tracking and refresh. [Tools](https://github.com/openai/codex/blob/main/codex-rs/core/src/tools/handlers/mcp_resource_spec.rs) · [Tracker](https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/tool_list_changes.rs) · [Refresh](https://github.com/openai/codex/blob/main/codex-rs/codex-mcp/src/connection_manager.rs)

Use a fresh tool call before dispatch. An optional `popcorn://collectives/{id}/availability` resource can serve an interactive viewer later. Keep changing queue depths, countdowns and model residency in the snapshot body. This keeps the tool catalog constant even when hundreds of endpoints come and go.

## One endpoint per Node and model

Use one local listener with **distinct, immutable base paths**. The local Node accepts the loopback request and opens a tunnel to the named serving Node. Each path has exactly one destination. A port per binding is an alternative for a Harness that drops path prefixes. No shared `/v1/chat/completions` selects a destination from a model name.

| Collective | Node | Compute Target | Model | Endpoint ID | Base URL |
|---|---|---|---|---|---|
| home | desk | gpu0 | coder-8b | a7 | `http://127.0.0.1:7410/e/a7/v1` |
| home | mini | gpu0 | coder-8b | b2 | `http://127.0.0.1:7410/e/b2/v1` |

The registry binds the ID to the full tuple and model revision. A changed binding gets a new ID. The same model on another Compute Target or in another Collective gets a separate path. Bind loopback only, authenticate the local caller and authorize the tunnel against the serving Node's current Collective policy. Keep the local credential separate from any frontier provider key. Reject unknown IDs, model mismatches and withdrawn access before generation. These are proposed Popcorn rules. [Architecture constraints](../../.scratch/popcorn-spec/map.md) · [Availability evidence](01-serverless-state-and-history.md)

**Wire contract.** The OpenAI create operation takes a model and conversation messages. The SDK appends `/chat/completions` to its base URL. A regular response carries choices with messages and finish reasons. With `stream: true`, server-sent events carry choice deltas. A final usage chunk can have empty choices and may be missing after interruption. [Create Chat Completion](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [Streaming events](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events/) · [Python request path](https://github.com/openai/openai-python/blob/main/src/openai/resources/chat/completions/completions.py)

```bash
curl --fail-with-body --no-buffer http://127.0.0.1:7410/e/a7/v1/chat/completions \
  -H "Authorization: Bearer $POPCORN_A7_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"model":"coder-8b","messages":[{"role":"user","content":"Summarize the supplied diff."}],"max_completion_tokens":160,"stream":true}'
```

Start with text, one choice, an output cap and streaming. Publish per-model context limits and supported options in endpoint details. Test tool calls, tool-result messages, structured output, usage, image inputs and alternate token-limit fields before advertising them. An OpenCode coding session may need a broader contract than a single text task. Fail explicitly on unsupported options. [Chat request fields](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [OpenCode request construction](https://github.com/anomalyco/opencode/blob/dev/packages/ai/src/protocols/openai-chat.ts)

## Direct invocation by Harness

The proposed CLI starts one local stdio server per Harness connection. These are alternative registration commands for the same interface. The `popcorn` commands and tool names below are proposed, while the registration syntax comes from the Harnesses. [Claude Code](https://code.claude.com/docs/en/mcp#installing-mcp-servers) · [OpenCode](https://opencode.ai/docs/mcp-servers/#local) · [Codex CLI](https://github.com/openai/codex/blob/main/codex-rs/cli/src/mcp_cmd.rs)

```bash
claude mcp add --transport stdio popcorn -- popcorn mcp
opencode mcp add popcorn -- popcorn mcp
codex mcp add popcorn -- popcorn mcp
```

**OpenCode.** Configure a provider per distinct base URL. Current OpenCode uses `providers`, `package` and `settings.baseURL`. The compatible package lists Chat first, the default for an unbundled model. An agent selects `provider/model`. Use stable provider IDs for pinned choices. For frequent churn, use the availability and invocation tools. [Providers](https://opencode.ai/docs/providers/) · [Chat adapter](https://github.com/anomalyco/opencode/blob/dev/packages/ai/src/providers/openai-compatible.ts) · [Default selection](https://github.com/anomalyco/opencode/blob/dev/packages/ai/src/provider.ts) · [Request path](https://github.com/anomalyco/opencode/blob/dev/packages/ai/src/protocols/openai-chat.ts) · [Agents](https://opencode.ai/docs/agents/) · [Plugin API](https://opencode.ai/docs/build/plugins/server/)

```json
{
  "providers": {
    "desk": {
      "name": "Desk",
      "env": ["POPCORN_A7_TOKEN"],
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": {"baseURL": "http://127.0.0.1:7410/e/a7/v1"},
      "models": {"coder-8b": {"name": "Coder 8B"}}
    },
    "mini": {
      "name": "Mini",
      "env": ["POPCORN_B2_TOKEN"],
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": {"baseURL": "http://127.0.0.1:7410/e/b2/v1"},
      "models": {"coder-8b": {"name": "Coder 8B"}}
    }
  }
}
```

Launch separate runs for independent tasks. Each uses the same wire model name and a different provider. The shell waits for both. Use a bounded pool for larger batches. The default background service shares configuration, so test changes against that service and use `--standalone` when a private server is needed. [Run model selection](https://opencode.ai/docs/models/) · [Server lifecycle](https://opencode.ai/docs/cli/) · [Run implementation](https://github.com/anomalyco/opencode/blob/dev/packages/cli/src/run/run.ts)

```bash
opencode run --model desk/coder-8b "Explain the parser tests" &
opencode run --model mini/coder-8b "Summarize the README" &
wait
```

A configured subagent can pin `model: desk/coder-8b`. A subagent without a model inherits the parent model. For a changing inventory, a plugin can register `ctx.provider.transform` to add one provider per binding with `editor.add`, replace its source snapshot and call `ctx.provider.reload()`. The next registry read rebuilds the catalog. Retest already-open sessions and preserve stable IDs across refreshes. Keep queue and timing changes out of provider configuration. [Subagent model rules](https://opencode.ai/docs/agents/) · [Provider transforms and reload](https://opencode.ai/docs/build/plugins/server/)

**Claude Code.** Subagents can select a model and receive specific MCP servers or Bash access. The documented custom endpoint uses Anthropic Messages at `/v1/messages` and the other provider integrations use their own protocols. A Chat-only endpoint therefore fits as an explicit MCP call or a CLI subprocess. Give each subagent a task and an endpoint ID, or let it inspect availability first. The model name alone leaves the Node ambiguous when both Nodes serve `coder-8b`. [Subagents](https://code.claude.com/docs/en/sub-agents) · [Tools](https://code.claude.com/docs/en/tools-reference) · [Gateway formats](https://code.claude.com/docs/en/llm-gateway-protocol)

For a configured server named `popcorn`, a project subagent can use this frontmatter in `.claude/agents/review.md`. The parent can run separate background subagents with different endpoint IDs. The subagent's own model stays on the parent provider and its tool call delegates the bounded task. [Subagent fields and background execution](https://code.claude.com/docs/en/sub-agents) · [MCP permission names](https://code.claude.com/docs/en/permissions)

```yaml
---
name: review
description: Review a supplied excerpt on a specified Popcorn endpoint.
model: inherit
tools: mcp__popcorn__popcorn_availability, mcp__popcorn__popcorn_chat
---
Use the specified endpoint only. Check freshness and report failure to the parent.
```

With Bash access, supply a task through stdin and keep the destination separate from the text. The CLI should build the request from validated arguments and the local registry. Restrict tool permissions and treat the returned text as untrusted input. [Claude Code tools](https://code.claude.com/docs/en/tools-reference) · [Permission rules](https://code.claude.com/docs/en/permissions)

```bash
popcorn availability --collective home --model coder-8b --input-tokens 600 --json
popcorn chat --endpoint a7 --max-completion-tokens 160 < excerpt.txt
```

**Codex CLI.** The provider configuration accepts the Responses wire API and explicitly rejects `wire_api = "chat"`. Use a local MCP tool or run the CLI from a permitted shell. Keep the parent model on its configured provider. [Provider implementation](https://github.com/openai/codex/blob/main/codex-rs/model-provider-info/src/lib.rs) · [MCP configuration](https://developers.openai.com/codex/mcp/)

For example, the Harness calls `popcorn_availability({"collective":"home","model":"coder-8b","input_tokens":600})` and then `popcorn_chat({"endpoint_id":"b2","messages":[{"role":"user","content":"Summarize the excerpt."}],"max_completion_tokens":100})`. Each call names a single binding. For several tasks, issue independent calls where the Harness supports parallel execution. A shell or SDK batch can supply concurrency when tool calls are serialized.

**SDKs.** In Python, instantiate `AsyncOpenAI(base_url=..., api_key=...)` per selected binding. In JavaScript, use `new OpenAI({baseURL, apiKey})` and independent `client.chat.completions.create(...)` promises. Both clients append `/chat/completions` to the configured base path. Include `/v1` in the base URL. Set `max_retries=0` or `maxRetries: 0` for explicit retry decisions. Both SDKs otherwise retry some failures. [Python client](https://github.com/openai/openai-python/blob/main/src/openai/_client.py) · [URL handling](https://github.com/openai/openai-python/blob/main/src/openai/_base_client.py) · [Chat](https://github.com/openai/openai-python/blob/main/src/openai/resources/chat/completions/completions.py) · [Retries](https://github.com/openai/openai-python#retries) · [Node.js client](https://github.com/openai/openai-node/blob/main/src/client.ts) · [Chat](https://github.com/openai/openai-node/blob/main/src/resources/chat/completions/completions.ts) · [Retries](https://github.com/openai/openai-node#retries)

Example using already selected endpoint records. Each task owns its client. Limit active requests independently of catalog size. A long-lived Harness can reuse clients keyed by exact binding and close them on eviction.

```python
import asyncio
from openai import AsyncOpenAI

async def dispatch(jobs, concurrency):
    if concurrency < 1:
        raise ValueError("concurrency must be positive")
    slots = asyncio.Semaphore(concurrency)

    async def run(endpoint, messages):
        async with slots:
            async with AsyncOpenAI(
                base_url=endpoint.base_url,
                api_key=endpoint.local_token,
                max_retries=0,
                timeout=endpoint.timeout_s,
            ) as client:
                return await client.chat.completions.create(
                    model=endpoint.model, messages=messages, max_completion_tokens=160
                )

    return await asyncio.gather(
        *(run(endpoint, messages) for endpoint, messages in jobs),
        return_exceptions=True,
    )
```

In Node.js, the same pair can run concurrently with a separate client per binding. The result order follows the submitted jobs. For larger batches, run a bounded number of these jobs at a time and recheck freshness as each starts. [Node.js SDK](https://github.com/openai/openai-node) · [Promise.allSettled](https://tc39.es/ecma262/#sec-promise.allsettled) · [Python task scheduling](https://docs.python.org/3/library/asyncio-task.html#asyncio.gather)

```js
import OpenAI from "openai";

const results = await Promise.allSettled(selected.map(({baseURL, token, model, messages}) => {
  const client = new OpenAI({baseURL, apiKey: token, maxRetries: 0, timeout: 30000});
  return client.chat.completions.create({model, messages, max_completion_tokens: 160});
}));
```

For dozens to hundreds of bindings, keep only registry records for idle endpoints. Resolve credentials at dispatch, limit in-flight jobs per Harness and enforce admission per Compute Target on the serving Node. A catalog of 500 entries can serve a batch of eight without opening 500 connections. Eight is a prototype setting. Never mutate a shared client's base URL between concurrent calls. For repeated work, bound the client cache and invalidate it on credential changes.

## Proposed availability snapshot

Request a single Collective, optionally a model, estimated input size and forecast horizon. Return a small page of candidates with one column legend. The default page size of eight is a prototype choice. Use stable endpoint order, expose the cursor and let the Harness ask for more. Filters can narrow by model, required capabilities or a minimum time window. Keep credentials and raw Member history outside the snapshot.

```json
{
  "v": 1,
  "collective": "home",
  "as_of": "2026-12-31T21:00:00Z",
  "ttl_s": 10,
  "model": "coder-8b",
  "input_tokens": 600,
  "columns": ["id","node","target","state","age_s","queue","start_s","tok_s","quiet_in_s","next_open_s","basis"],
  "rows": [
    ["a7","desk","gpu0","loaded",1,2,18,40,300,0,"recent"],
    ["b2","mini","gpu0","cold",3,0,8,24,45,0,"history"],
    ["c4","laptop","cpu","quiet",2,0,null,null,0,900,"schedule"]
  ],
  "next": null
}
```

| Field | Proposed meaning |
|---|---|
| `v`, `collective`, `model`, `input_tokens` | Schema version, scope, exact model and estimated prompt size used for timing. For a mixed-model page replace the shared model with a row index into a model table. |
| `id`, `node`, `target` | Opaque endpoint ID and Collective-local aliases. The ID alone selects the registered binding. SDK consumers can request a separate mapping from ID to base URL, model and local credential reference. |
| `state` | `loaded` means resident and accepting work. `cold` means loadable and accepting work. `busy`, `quiet`, `offline`, `blocked` and `unknown` are ineligible. A cold model may be queued. |
| `as_of`, `age_s`, `ttl_s` | Snapshot time in UTC, age of the last verified observation and maximum age. Expire a row at `age_s + elapsed_s >= ttl_s` or earlier if its signed advertisement expires. Use local monotonic elapsed time and mark uncertain ages unknown. |
| `queue`, `start_s`, `tok_s` | Waiting requests ahead, estimated seconds to first token including wait, load, prompt processing and transport, then estimated output tokens per second. Use positive decode rates. Queue depth alone cannot predict delay. |
| `quiet_in_s`, `next_open_s` | Seconds from snapshot time to Quiet Hours and to the next expected eligibility window. Zero means active Quiet Hours or currently eligible, respectively. Decrement by elapsed time. Distinguish no scheduled Quiet Hours with an explicit `"none"` value. |
| `basis`, `next` | Estimate source (`recent`, `history`, `schedule`, `unknown`) and an opaque continuation cursor. Bind cursors to Collective, filter and snapshot. Restart expired pages. |

Use JSON `null` for unknown measurements and for the end of pagination. Include a separate optional forecast only when requested. For example, a future window can carry `id`, `opens_in_s`, `duration_s`, `basis` and `samples`. Distinguish explicit schedules from historical estimates. Report missing history as unknown. A forecast never grants access or reserves a Compute Target. Keep short-lived offers separate from historical contribution records. [Popcorn state research](01-serverless-state-and-history.md)

**Measurements.** Use the Node's admission queue as the source of truth. For example, llama.cpp can expose processing and deferred request gauges plus token counters with metrics enabled. Ollama provides loaded model information and reports load, prompt evaluation and decode durations. For positive durations, estimate decode rate as `eval_count × 1e9 / eval_duration` when the duration is in nanoseconds. Keep samples by model revision, Compute Target, input-size band and load state. Estimate start time from comparable runs, including local tunnel timing. Suppress estimates when samples are sparse or stale. [llama.cpp metrics](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md#metrics) · [Ollama running models](https://docs.ollama.com/api/ps) · [Ollama chat timings](https://docs.ollama.com/api/chat)

**Context cost.** Send the compact object as MCP `structuredContent` and a minified JSON text fallback. Use one representation in the Harness context. Reuse the column legend and shared model across rows. Keep details behind an explicit lookup. The sample above occupies 406 UTF-8 bytes as minified JSON, versus 590 bytes with the same fields repeated as row objects and the legend removed. Compare token counts with each target Harness tokenizer before fixing the default. [MCP tool results](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

### Worked decision

At snapshot time, both available rows are fresh. For a 1,200-token result, estimate `start_s + output_tokens / tok_s`. Desk takes 48 seconds and mini takes 58 seconds. Mini has only 45 seconds before Quiet Hours. With a 60-second deadline and a five-second margin, desk fits. For a 100-token summary, mini takes about 12 seconds and fits a 20-second deadline with the same margin. Desk takes about 21 seconds. The margin is illustrative.

Keep the task on the frontier model if the local model lacks a required capability, the Member has restricted the data, the estimates are too uncertain or there is insufficient time. For an eligible task, compare the estimate with the Harness's own latency, quality and cost requirements. Recheck observation age and the remaining window immediately before dispatch. A fresh snapshot still permits a race with owner preemption.

## Open risks and prototype gates

| Risk | Prototype check |
|---|---|
| Version drift and missing notifications | Pin installed releases. Exercise stdio with both MCP revisions. Change tools, resource lists and one resource value independently. Capture actual list, read and subscription traffic in interactive and headless sessions. Disconnect and reconnect. Confirm a fresh availability call still works. |
| Scale and context cost | Test 10, 100 and 500 bindings with 1, 8 and 32 concurrent requests. Measure context tokens, registry rebuild time, peak memory, sockets, first-token latency and throughput. Compare OpenCode provider reloads with the fixed tool catalog. |
| Wrong destination or leaked credentials | Send simultaneous requests for the same model through different paths. Verify receiving Node, Compute Target, Collective and model revision. Test prefix preservation, stale IDs, revocation, invalid model names and cross-Collective access. Inspect logs for secrets and prompt content. |
| Admission races and forecast error | Change queue depth, residency and Quiet Hours after discovery. Compare predicted and observed first-token and completion times for warm and cold requests. Track stale offers, missed deadlines and preemptions separately. |
| Partial output and duplicate execution | Cut a stream before its terminal finish reason. Surface an incomplete result, preserve partial text separately and cancel outstanding work where possible. Test a request that times out after admission. Require a new explicit Harness decision before resubmission. [Streaming events](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events/) |
| Model and Harness compatibility | Capture actual OpenCode bodies and responses. Exercise tool calls, streaming, context limits and unsupported fields. Test Claude Code and Codex tool permissions, output limits and parallelism. Keep direct text offloading available when full coding sessions fail compatibility checks. |

**Release criterion.** Every accepted request reaches exactly the selected binding. Every rejection or interruption returns control to the Harness. A missing notification, stale catalog or failed endpoint must never cause Popcorn to choose a substitute.
