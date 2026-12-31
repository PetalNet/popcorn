# Design Phase 2 network-wide model and model-family request workflow

Type: grilling
Status: open
Blocked by: 07, 10

## Question

Design the Phase 2 peer-to-peer model request loop:
1. How does a Member request that a Collective support a specific model or a family of distillations/quantizations (e.g., 5–10 variants of a model family)?
2. How do Nodes evaluate incoming requests against their Compute Targets, remaining disk quota, and owner allowlist policies to notify only capable Members?
3. How does one-click accept & auto-download work (desktop + mobile), and how do peers avoid 10 Nodes redundantly downloading the exact same requested model when 1–2 fulfillments suffice?
