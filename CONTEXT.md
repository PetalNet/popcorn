# Popcorn

A peer-to-peer home AI inference sharing system that lets invite-only groups pool idle local compute across machines without a central server, admin, or automatic router.

## Language

**Collective**:
An invite-only peer-to-peer sharing group with no central server or single administrator, within which Members share idle inference compute and historical availability state. A single Node may belong to multiple Collectives simultaneously.
_Avoid_: Sharing network, sharing group, cluster, mesh

**Member**:
A human participant with a cryptographic identity who owns one or more Nodes and belongs to one or more Collectives.
_Avoid_: User, account

**Household**:
An optional grouping tag for Members and Nodes sharing a physical location or LAN.
_Avoid_: Home, site, LAN group

**Node**:
The lightweight local software daemon installed on a single machine that profiles its hardware, manages local model storage and runtimes, enforces owner availability rules, and serves inference to Collectives.
_Avoid_: Agent, instance, device, worker

**Compute Target**:
An individual execution path on a Node capable of running inference workloads, such as a discrete GPU, unified-memory GPU, NPU, or CPU. A single Node may expose multiple Compute Targets.
_Avoid_: Compute path, hardware slot, device

**Harness**:
An external AI client or agent workflow (such as Claude Code or OpenCode) that inspects Collective availability via Popcorn's CLI or MCP surface and explicitly chooses which direct Node endpoints to call.
_Avoid_: Orchestrator, LLM agent, AI client
