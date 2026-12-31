# Evaluate serverless P2P state, membership, and availability history

Type: research
Status: resolved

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

## Answer

Prototype **signed, per-Collective event streams with bounded SQLite retention and direct Iroh synchronization** rather than a consensus blockchain, so sleeping/offline home Nodes can record locally and reconcile missing history on reconnect without a >2/3 quorum stall.

- **Why not a BFT blockchain**: CometBFT and Substrate GRANDPA require >2/3 voting power online for finality, which fails when household machines sleep overnight.
- **Multi-Collective isolation**: Use separate keys, local storage scopes, and authenticated sessions per Collective; majority-approval membership changes can stall when Members are offline (revocation delay and key recovery move to Ticket 06).
- **Bounded history & forecasting**: Keep recent signed availability observations and request receipts, then compact into signed summary windows recording coverage and gaps (new Nodes can verify summary authorship without replaying deleted raw events).
- **Alternatives**: Benchmark `iroh-docs` vs direct Iroh sync; GossipSub/Kademlia can help live notifications/discovery, but sleeping Nodes still need explicit history repair.

**Full report**: [01-serverless-state-and-history.md](../../../docs/research/01-serverless-state-and-history.md) (branch `research/serverless-state-and-history`).
