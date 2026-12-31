# Evaluate Nehanth/pooled as potential prior art for Popcorn

Type: research
Status: resolved

## Question

Investigate `https://github.com/Nehanth/pooled` directly against primary sources (its GitHub repository, README, source code, package/Cargo manifests, issues/PRs, and docs) as potential prior art for Popcorn:

1. **What is `pooled`?** Its architecture, problem statement, language/runtime, target workloads, and current maturity/activity.
2. **Comparison against Popcorn's core invariants** (from [CONTEXT.md](../../CONTEXT.md) and [map.md](../map.md)):
   - Zero central control plane / no single admin vs centralized coordinator
   - Invite-only multi-Collective trust & membership model
   - P2P networking / NAT traversal / transport stack
   - Decentralized state, availability tracking, and historical forecasting
   - Local inference backend management, hardware profiling, Quiet Hours, idle/gaming preemption & VRAM eviction
   - Non-routed explicit 1:1 OpenAI endpoints + CLI/MCP Harness integration (vs router/gateway)
3. **Adopt, adapt, or avoid**: What concrete crates, protocol patterns, design ideas, or pitfalls from `pooled` should Popcorn reuse, adapt, or deliberately avoid?

## Answer

Adopt **Pooled's local resource checks, cancellation safeguards, and explicit readiness signals**, adapt its **bounded, non-relayed weight transfers** for a future Household cache (adding disk quotas + trusted digest verification), and reject its creator-authoritative roster, WebRTC activation sharding, and single shared room queue.

- **Authority**: Pooled's creator controls admission and holds the authoritative roster; keep Popcorn's signed per-Collective history and local authorization so Nodes serve Members even when the inviter is offline.
- **Transport & sharding**: Pooled passes activations between GPUs over PeerJS/WebRTC/TURN; its own latency benchmarks reinforce keeping cross-home model sharding out of Phase 1 and keeping Iroh for direct single-Node inference.
- **Preemption lesson**: A real Pooled bug (Issue #354 / PR #427) left engines loaded after a host departed — adopt this as a prototype test case for stale readiness during startup and post-reap VRAM recovery.
- **Harness surface**: Pooled exposes one room model behind a shared queue; borrow its loopback checks and stream-error handling while preserving Popcorn's strict 1:1 per-(Node, Compute Target, model) endpoint bindings.
- **Weight sharing**: Pooled bounds transfers and blocks sending weights over relays; any future Household weight cache should add strict disk quotas and content-digest verification before use.

**Full report**: [17-pooled-prior-art.md](../../../docs/research/17-pooled-prior-art.md) (branch `research/pooled-prior-art`).
