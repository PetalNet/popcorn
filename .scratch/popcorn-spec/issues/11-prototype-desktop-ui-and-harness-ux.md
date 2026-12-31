# Prototype desktop tray/UI flows and Harness MCP/CLI availability view

Type: prototype
Status: resolved
Blocked by: 08, 09, 10

## Question

Before locking the Phase 1 specification, build rough, concrete artifacts to react to:
1. Low-fidelity wireframes / screen flow for the non-CLI desktop tray & UI: onboarding hardware scan, disk budget & model allowlist, Quiet Hours & instant "I'm using my PC" pause toggle, and live + historical Collective availability/reciprocity dashboard.
2. Concrete CLI output + MCP tool/resource JSON transcripts showing a frontier Harness inspecting Collective availability and calling direct 1:1 peer OpenAI endpoints without a router.

## Answer

Validated interactively with the user and passed independent Impeccable Finish Review (`disposition: ship`, 0 detector findings across desktop Light/Dark and `390×844` mobile). Throwaway interactive prototype parked on branch **`prototype/desktop-ui-and-harness-ux`** (`prototype/popcorn-ui-prototype.html`, `.impeccable/mocks/`, `.impeccable/review/`); durable product & design-system artifacts committed on `main` ([PRODUCT.md](../../../PRODUCT.md), [DESIGN.md](../../../DESIGN.md), `.impeccable/design.json`).

### Validated Decisions
1. **Native Desktop Packaging (Pure Rust GPUI + `gpui-kit`, Zero Browser / Zero WebView)**: Phase 1 desktop UI ships as a standalone **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) pure-Rust GPU-accelerated native desktop window + system tray backed directly by the Rust Node daemon (never launching an external web browser, zero WebView RAM). Closing the window tears down the GPUI window while keeping the Rust Node and tray resident.
2. **4-Page Information Architecture (My-Device-First, 1,500-Node Scalable)**:
   - **Left rail (desktop) / 4-tab bottom bar (mobile)**: Top-level pill navigation (`Home`, `Usage`, `Endpoints`, `Models`) + ONLY the Member's own Nodes in a grouped `My Devices` list (never dumping hundreds of Collective peer boxes onto the main screen) + bottom floating Settings, Tray, and 146-byte QR controls.
   - **Home**: Selected Node header with unmistakable **Pause 2h** & **Stop Now** (0s VRAM reap), tonal Live Running Inference hero card (active model, requester, Harness, direct `/e/<id>/v1` tag, `tok/s`, tokens out, elapsed, wait slot, physical memory pool bar), compact `My Collectives` summary rows (`Family · 4 nodes`, `Close Friends · 1,482 nodes`) with 146-byte QR Invite Ticket, and Quick Controls.
   - **Usage**: AgentsView-inspired compute history with `TODAY / 7D / 30D / 90D` range selector, confirmed paired `ML-DSA-65` reciprocity metrics, 7×24 served-compute heatmap (distinct Quiet Hours cells, hour-axis ticks, 2-hour mobile bucket aggregation), daily Contributed vs. Consumed GPU-hour bars, and Recent Inference Runs (zero prompt/output storage).
   - **Endpoints**: Scales 1,482-node Collectives via model-aggregated search while preserving the strict **"never a router"** invariant — every clickable Endpoint Binding maps 1:1 to a single `(Node, Compute Target, Model)` (`http://127.0.0.1:7410/e/<id>/v1`), paired with live `popcorn_availability`, `popcorn opencode export`, and typed `Preemption Contract` inspection tabs.
   - **Models**: Per-device `Model Storage Quota` on a unified `0–120 GB` scale showing pinned footprint + lower-bound clamping, **Collective Requests** (incoming hardware-matched requests with 1-click **Accept & Download** / **Ignore**, outgoing family requests, and **+ Request Model from Collective** composer), pluggable `Model Catalogs`, and the Phase 3 **Allow / Block Policy** seam.
3. **Design System Locked (`DESIGN.md`)**: User-pinned **Rex / RexPocket** grouped-paper material grammar + calm **Material 3** hierarchy (`Public Sans` + `JetBrains Mono`, Light `#F2F2F7`/`#FFFFFF` and Dark `#0A0A0B`/`#161618`, zero gradients/glass/glow, WCAG AA contrast across all states), shared across desktop (GPUI) and Phase 2 mobile (Flutter).
