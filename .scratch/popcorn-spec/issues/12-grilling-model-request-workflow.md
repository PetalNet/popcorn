# Design Phase 2 network-wide model and model-family request workflow

Type: grilling
Status: resolved
Blocked by: 07, 10

## Question

Design the Phase 2 peer-to-peer model request loop:
1. How does a Member request that a Collective support a specific model or a family of distillations/quantizations (e.g., 5–10 variants of a model family)?
2. How do Nodes evaluate incoming requests against their Compute Targets, remaining disk quota, and owner allowlist policies to notify only capable Members?
3. How does one-click accept & auto-download work (desktop + mobile), and how do peers avoid 10 Nodes redundantly downloading the exact same requested model when 1–2 fulfillments suffice?

## Answer

### 1. Signed `Model Request` Payload & Collective Scoping
- A `Model Request` is a signed (`ML-DSA-65`), Collective-scoped record containing:
  - A **ranked candidate list** of canonical `Model Descriptors` (1 exact model or 5–10 distillations/quantizations of a model family from any pluggable `Model Catalog`, each pinned by content SHA-256, size, GGUF metadata, and source URLs).
  - `desired_node_count` (default `1`, capped e.g. at `5`).
  - `ttl` (default `14 days`), auto-closing once `hosting_nodes >= desired_node_count` or explicitly cancelled by the requester.
- **Strict Collective isolation & serverless anti-spam**: Each request is signed for exactly one Collective (never auto-fanned across Collectives). Receiving Nodes enforce a local display cap of **max 5 active open requests per Member per Collective** and offer a local **Mute Member Requests** toggle.

### 2. Local Hardware/Policy Filtering & Calm Notifications
- Nodes evaluate incoming `Model Requests` purely locally against enabled Compute Targets, remaining `Model Storage Quota`, already-installed hashes, and per-Target `blocked` lists.
- **In-app inbox / badge** shows matching requests; **optional OS/mobile push notifications** fire only when at least one candidate scores **`Great Fit`** AND fits inside remaining `Model Storage Quota` AND is not already fulfilled — while respecting `Quiet Hours` and a local daily notification cap (default **max 3/day**).

### 3. Anti-Thundering-Herd `Fulfillment Claim` & 1-Click Accept (Desktop + Mobile)
- **Variant pre-selection & provenance**: When multiple variants in a family request fit a Node, 1-click **Accept & Download** pre-selects the **highest-ranked `Great Fit` variant** that fits remaining quota (with a compact picker to choose another fitting variant) and explicitly labels non-starter / custom source URLs before starting download.
- **Soft-lease `Fulfillment Claim`**: On accept, the Node reserves quota bytes upfront, broadcasts a signed short-lived `Fulfillment Claim` (e.g., 30-minute lease refreshed during transfer), and runs a ~2s jittered check before starting bulk download. Once `active_claims + already_hosting >= desired_node_count`, peer UIs flip the primary CTA to **`Already claimed (N/M)`** while keeping a secondary **`Install anyway`** override.
- **Mobile remote-accept handoff**: Tapping Accept in the Phase 2 mobile companion sends a signed remote-accept command over PQC Iroh to the Member's chosen home Node; that home Node re-validates local hardware fit and remaining quota before reserving bytes, issuing the `Fulfillment Claim`, and downloading (queuing briefly if the Node is asleep/waking).

### 4. Download Source, Household LAN Seeding & Retention
- **Upstream HTTPS/HF + opportunistic Household LAN seeding** (resolves the LAN/P2P weight distribution fog item): Downloads pull from verified upstream HTTPS/HF URLs by default (strict SHA-256 verification), with optional **Household LAN peer transfer** (direct non-relayed LAN stream, strictly bounded, never over WAN relays) when another Node on the same LAN already holds the exact SHA-256 hash. Full Collective WAN P2P seeding is deliberately excluded to protect residential upload caps.
- **Owner-controlled retention**: Accepted models are stored as **`pinned_installed`** inside `Model Storage Quota` with a lightweight provenance tag (`Requested by <Member> (<Collective>)`) and an informational **`Unused for 30d`** cleanup hint — Popcorn never silently deletes an owner-accepted model.
