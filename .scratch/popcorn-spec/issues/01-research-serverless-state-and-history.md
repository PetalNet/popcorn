# Evaluate serverless P2P state, membership, and availability history

Type: research
Status: open

## Question

Given Popcorn's invariants — zero central control plane, no single admin, invite-only multi-Collective membership, verifiable historical hardware availability & contribute/consume metrics for forecasting, and ultra-low memory/CPU overhead on Rust home Nodes — how do concrete Rust-native decentralized state approaches compare against primary sources?

Specifically investigate and compare:
1. Lightweight private/permissioned blockchains or DAG ledgers (e.g., Tendermint/CometBFT, Substrate, Holochain, custom hash-chained logs)
2. Signed append-only event logs + CRDT/set-reconciliation sync (e.g., `iroh-docs` / Willow protocol, Automerge, Loro, Hypercore-style Merkle logs)
3. `rust-libp2p` GossipSub + Kademlia DHT + signed state CRDTs

Evaluate each on:
- Handling intermittently offline / sleeping home Nodes rejoining cleanly (partition tolerance)
- Supporting multi-Collective scoping on a single Node without leaking state across Collectives
- Bounded storage growth & history compaction while preserving historical availability forecasting
- Memory/CPU footprint in Rust and real-world maintenance maturity
