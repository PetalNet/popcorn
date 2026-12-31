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

## Identity & Membership

**Node Delegation**:
A narrowly scoped, revocable cryptographic grant issued by a Member's root identity authorizing a specific Node or mobile device to act on the Member's behalf within a Collective.
_Avoid_: Machine key, session token, sub-account

**Admin Device**:
A Member's first or explicitly promoted device (desktop or mobile) that stores the Member's encrypted root identity key to sign new Node Delegations, revocations, and Collective governance votes.
_Avoid_: Master node, primary computer, controller

**Roster**:
The collectively governed list of active Members and admission/removal rules for a single Collective.
_Avoid_: Member table, ACL, directory

**Roster Lease**:
A time-bounded, periodically renewed collective endorsement of a Roster that caps how long a partitioned Node continues trusting cached Collective membership.
_Avoid_: Cache TTL, heartbeat timeout, auth expiry

**Priority Tier**:
A local ranking configured by a Node's owner that orders their own workloads and joined Collectives during compute contention.
_Avoid_: Quality of service, weight class, quota tier

**Member Profile**:
A signed, Collective-scoped display metadata record (display name, optional avatar, and extensible external identity links) so Members interact with human-friendly names rather than raw cryptographic keys.
_Avoid_: User profile, handle, account card

**Invite Ticket**:
A single-use, expiring out-of-band admission artifact carrying a Collective's genesis hash, bootstrap peer hints, inviter signature, and one-time nonce.
_Avoid_: Invite link, join token, room code

## Availability & Reciprocity

**Availability Offer**:
A short-lived, ephemeral readiness advertisement declaring a Node's current Compute Target state, resident or loadable models, queue depth, and Quiet Hours countdown.
_Avoid_: Heartbeat, status ping, lease

**Usage Receipt**:
A signed, Collective-scoped accounting record of compute-seconds, token counts, and completion or preemption outcome sealed independently by provider and consumer Nodes without prompt or output content.
_Avoid_: Invoice, billing record, log entry

**Availability Forecast**:
A locally computed projection of future Compute Target availability combining declared Quiet Hours with recency-weighted hour-of-week historical observations and explicit coverage confidence.
_Avoid_: Prediction model, schedule estimate, uptime score

## Scheduling & Resource Control

**Quiet Hours**:
Member-configured recurring time windows during which a Node is off-limits to Collectives, stopping long admissions ahead of the boundary and evicting resident models when the window begins.
_Avoid_: Blackout window, do-not-disturb, sleep schedule

**Sharing Profile**:
A per-Compute-Target operating mode (`Auto`, `Dedicated`, or `Manual`) determining whether OS idle, gaming, and power signals gate lending alongside Quiet Hours.
_Avoid_: Operating mode, power profile, worker preset

**Model Storage Quota**:
A hard Member-defined disk ceiling enforced via upfront byte reservations across downloaded model weights, partial downloads, and auto-fetched runtime binaries, independent of Collective history storage.
_Avoid_: Cache limit, disk cap, model budget

## Harness & Endpoints

**Endpoint Binding**:
An immutable local 1:1 loopback mapping to exactly one Collective, Node, Compute Target, and model revision, enforcing explicit targeting with zero automatic routing or silent substitution.
_Avoid_: Route, proxy endpoint, model alias

**Capability Canary**:
A lightweight runtime verification probe executed per model revision and backend configuration to confirm actual support for features such as tool calling or JSON schema before advertising them to Harnesses.
_Avoid_: Health check, smoke test, model tag

## Model Catalogs

**Model Catalog**:
A pluggable source of discoverable models—such as the bundled starter catalog, live Hugging Face GGUF search, or a Member- or Collective-subscribed custom manifest—from which Members can install or request models.
_Avoid_: Model store, registry, hub

**Model Descriptor**:
The canonical, catalog-agnostic identity of a model revision (pinned content SHA-256, GGUF metadata, size, context limits, and source URLs) used to evaluate Compute Target fit, verify downloads, and broadcast Collective model requests.
_Avoid_: Model card, model spec, manifest entry

**Model Request**:
A signed, Collective-scoped proposal listing a ranked set of canonical Model Descriptors (one model or a distillation/quantization family), a desired hosting Node count, and an expiration window so capable peers can opt in to host it.
_Avoid_: Model wish, pull request, broadcast order

**Fulfillment Claim**:
A short-lived, signed soft lease broadcast by a Node upon accepting a Model Request, signaling to the Collective that a download is underway so other Nodes avoid redundant downloads unless their owners explicitly choose to install anyway.
_Avoid_: Download lock, reservation token, bid
