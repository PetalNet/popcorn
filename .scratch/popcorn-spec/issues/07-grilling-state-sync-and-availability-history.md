# Design decentralized availability state, historical metrics, and forecasting model

Type: grilling
Status: resolved
Blocked by: 01, 06

## Question

Building on the serverless state architecture from [Evaluate serverless P2P state, membership, and availability history](./01-research-serverless-state-and-history.md) and identity/Collective rules from [Define Member identity, multi-Collective membership, invitations, and key lifecycle](./06-grilling-identity-collectives-and-trust.md):
1. What exact state is replicated per Collective (live Node status, Compute Targets, loaded vs installed models, queue depth, Quiet Hours window, historical uptime & contribute-vs-consume reciprocity metrics)?
2. How is historical state compacted/retained so storage stays bounded on home machines while still supporting availability forecasting and reciprocity visibility?
3. How does each Node locally compute future availability forecasts from historical Collective logs without a central server?

## Answer

1. **Ephemeral Availability Offers vs. Durable Privacy-Preserving Availability History**
   - **Availability Offers (ephemeral)**: Delivered over PQC-authenticated sessions with 30s renewal and 90s expiry (never persisted into SQLite history). Carry Collective-local Node alias, Compute Target, installed vs resident (`loaded`/`cold`) models, runtime capability canary flags (tools / JSON schema), current state, queue depth, `start_s`/`tok_s` + `basis`, `quiet_in_s`, and `next_open_s`.
   - **Durable Availability History (5-state coarse model)**: Record 5-minute coverage samples + state transitions across five privacy-preserving states: `offered`, `busy` (serving *this* Collective), `quiet` (scheduled Quiet Hours), `paused` (owner active / gaming / manual pause — never disclosing which app or game), and `unknown` (offline / sleeping / lost coverage).
   - **Cross-Collective Isolation**: When a Node serving multiple Collectives is actively executing a request for Collective A, Collective B sees `paused` (never `busy`) in both live offers and durable history so cross-Collective existence and timing are never leaked.

2. **Reciprocity Accounting & Paired Usage Receipts**
   - **Metrics per Receipt**: Each sealed **Usage Receipt** captures `request_id`, provider/consumer Collective aliases, Compute Target, model revision, start/end timestamps, **compute-seconds** (Target wall time — generalizing cleanly to Phase 3 non-LLM workloads), **input/output tokens** (explicitly tagged `measured`, `estimated`, or `missing`), request count, and outcome (`completed`, `preempted`, `failed`). Pre-generation busy rejections produce zero receipts; prompts and outputs never enter Collective history.
   - **Dual-Status Pairing**: Provider and consumer Nodes independently seal canonical receipt leaves sharing `request_id`. Dashboards show **Confirmed** paired totals as the headline metric (allowing a small ±5% RTT/token tolerance), display unilateral receipts as **Pending** until the sleeping peer reconnects and syncs, and surface material disagreements transparently as **Disputed** without hard credit lockouts.
   - **Own-to-Own Traffic Excluded**: Requests from a Member's own Harness to their own Node are tracked privately in personal Node metrics only and are never published as Collective Usage Receipts.

3. **Retention, Compaction, Budgets & Anti-Entropy Sync**
   - **Default Per-Collective Retention (128 MiB SQLite WAL budget)**:
     - **30 days** raw 5-minute availability samples + Usage Receipts sealed into **hourly RFC 9162 §2.1 SHA-384 Merkle batches signed with `ML-DSA-65`** (~44.90 MiB/replica baseline).
     - **90 days** daily-bundled hourly availability summaries (~8.78 MiB/replica).
     - **13 months** daily totals (~1–2 MiB).
     - Budget split: 16 MiB reserved for governance, 24 MiB WAL/temp/compaction, 88 MiB history/indexes. Individual Nodes may configure a lower local disk cap and explicitly report reduced local coverage.
   - **Opportunistic Full-Collective Peer Sync**: Every online Node retains a bounded Collective replica and exchanges per-writer head vectors on wake/reconnect/jittered sync, pulling missing sealed hourly batches from any authorized peer holding them (so sleeping Nodes' history still propagates). Deduplicate strictly by `(writer, epoch, seq)` (preventing `A -> B -> A` replay regressions), quarantine competing signed forks, and surface coverage/truncation indicators + confirmed replica counts.

4. **Local Forecasting & Performance Telemetry (Resolves Benchmarking Fog Item)**
   - **Availability Forecasts**: Computed locally per Node by combining declared **Quiet Hours** (hard `0%` availability) with a **recency-weighted hour-of-week empirical probability** (`offered`/`busy` over the last 4–8 weeks in UTC + Node local offset with DST-safe repeated-hour bins). Always attach coverage confidence and suppress predictions with `<3 observed weeks` for a slot (reporting `unknown`).
   - **UI vs. Harness Exposure**: Render rich heatmaps in Desktop/Mobile UIs; keep default `popcorn_availability` compact (live state + `quiet_in_s` + `next_open_s`) and return predicted future windows only when a Harness explicitly passes `horizon_s`.
   - **Speed Telemetry (`start_s` & `tok_s`)**: Primarily populated by an observed real-request EWMA per `(Compute Target, model revision, input-size band)` (`basis: "recent"`), supplemented by an **optional idle ~2-second local micro-benchmark** on model install (`basis: "bench"` when permitted by the Member); otherwise report `null`/`unknown` — never fabricate tok/s from static hardware specs.
