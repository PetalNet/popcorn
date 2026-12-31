# Design the non-routed 1:1 OpenAI endpoint model, CLI, and MCP contract

Type: grilling
Status: open
Blocked by: 02, 05

## Question

Locking Popcorn's "never a router" invariant:
1. How are explicit 1:1 OpenAI Chat Completions endpoints addressed and exposed on the client machine so arbitrary concurrent clients/Harnesses (dozens to thousands) can target specific peer Nodes and models directly over P2P tunnels without any opaque router?
2. What exact CLI commands and MCP tools/resources expose live Collective availability, installed/loaded models, Quiet Hours countdowns, and historical forecasts to Harnesses (Claude Code, OpenCode, manual users)?
3. What happens when a Member targets an installed-but-unloaded ("cold") model on a remote Node — explicit load semantics, cold-start timeout, and streaming status?
