# Design Phase 3 non-LLM workloads and model/inference security policies

Type: grilling
Status: open
Blocked by: 03, 08, 09

## Question

Design clean architectural seams in Phase 1 so Phase 3 capabilities drop in without rewrites:
1. **Non-LLM workloads (e.g., image generation)**: How should the Node's backend abstraction, endpoint surface, and preemption policy (e.g., letting an active image generation finish while blocking new requests when the owner wakes up) generalize beyond OpenAI Chat Completions?
2. **Model & inference security policies**: What opt-in controls should a Node owner have to block specific models/categories or apply optional per-Collective / inference-level policy checks without violating privacy expectations inside trusted Collectives?
