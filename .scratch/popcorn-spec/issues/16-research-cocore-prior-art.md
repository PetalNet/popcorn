# Evaluate graze-social/cocore as potential prior art for Popcorn

Type: research
Status: resolved

## Question

Investigate `https://github.com/graze-social/cocore` directly against primary sources (its GitHub repository, README, source code, Cargo/package manifests, issues/PRs, and docs) as potential prior art for Popcorn:

1. **What is `cocore`?** Its architecture, problem statement, language/runtime, target workloads, and current maturity/activity.
2. **Comparison against Popcorn's core invariants** (from [CONTEXT.md](../../CONTEXT.md) and [map.md](../map.md)):
   - Zero central control plane / no single admin vs centralized coordinator
   - Invite-only multi-Collective trust & membership model
   - P2P networking / NAT traversal / transport stack
   - Decentralized state, availability tracking, and historical forecasting
   - Local inference backend management, hardware profiling, Quiet Hours, idle/gaming preemption & VRAM eviction
   - Non-routed explicit 1:1 OpenAI endpoints + CLI/MCP Harness integration (vs router/gateway)
3. **Adopt, adapt, or avoid**: What concrete crates, protocol patterns, design ideas, or pitfalls from `cocore` should Popcorn reuse, adapt, or deliberately avoid?

## Answer

Adopt **Cocore's signed receipts, runtime capability canary probes (testing real tool-calling / JSON schema support before advertising it), coverage/truncation indicators, bounded admission queues, and explicit child teardown**, while rejecting its centralized WebSocket advisor, open-dispatch fallback retries, one-way friends list, and zero-token free-work metering.

- **Federated records vs centralized dispatch**: Cocore stores jobs and receipts in participants' ATProto-style repos, but live inference depends on a central WebSocket advisor tracking providers and sessions — keep Popcorn's direct Node-to-Node Iroh transport.
- **Membership & reciprocity**: Cocore's friends list models one-way trust and records free work with zero tokens; Popcorn needs revocable per-Collective grants and real token/time contribution accounting for reciprocity visibility.
- **Availability history**: Adopt Cocore's coverage and truncation indicators, but forecast from observed availability time per Compute Target (keeping gaps explicit) since receipt counts alone cannot distinguish sleeping Nodes from idle capacity.
- **Member control & safety**: Adapt Cocore's bounded queue, explicit child teardown, and download reservation accounting — and ensure invalid schedule configs fail closed (preserve restrictions or pause service) rather than opening the Node.
- **Harness targeting**: Cocore's open dispatch retries elsewhere while its explicit pin gets exactly one attempt; enforce single-attempt pinned semantics on every Popcorn binding and expose canary-verified capabilities via CLI and MCP.

**Full report**: [16-cocore-prior-art.md](../../../docs/research/16-cocore-prior-art.md) (branch `research/cocore-prior-art`).
