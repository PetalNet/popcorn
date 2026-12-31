---
version: 1
slug: "prototype-popcorn-ui-prototype-html"
primary_target: "prototype/popcorn-ui-prototype.html"
related_targets: []
---

# Popcorn Desktop Local Web UI & Tray Prototype

- **Scope & mode**: Operate (`prototype/popcorn-ui-prototype.html`) — Throwaway interactive prototype for Ticket 11 validating Popcorn's desktop tray, on-demand local web UI (`127.0.0.1:0`), My-Device-First running inference + AgentsView-style activity data, and 1,500-Node-scalable Collective views.
- **Audience & job**: Hardware owners checking what their own devices are running right now, reclaiming VRAM instantly, reviewing AgentsView-style activity heatmaps and recent served runs, and browsing Collectives that scale from 4 to 1,500+ Nodes without sidebar bloat.
- **Constraints**: User-pinned **Rex / RexPocket** + **Material 3** calm hierarchy; light & dark appearance; zero gradients/glass/glow; single-file zero-build HTML/CSS/JS with a pure JS reducer; illustrative sample data clearly labeled.

## Direction contract

**THESIS**: Center Popcorn on *your own devices* first—using RexPocket's grouped-paper surfaces and Material 3's calm 3-tier hierarchy to show live running inference and AgentsView-style activity data immediately, while scaling 1,500-Node Collectives through aggregate search rather than dumping peer boxes onto the main screen.

**OWN-WORLD**: RexPocket + Material 3 material grammar—grouped paper (`#F2F2F7` light / `#0A0A0B` dark), elevated tonal cards (`#FFFFFF` / `#161618`), floating `raised` pill/circle controls (`#FFFFFF` / `#242427`), `key` (`#E9E9EF` / `#232326`) and `keyOn` (`#DCE7FB` / `#12345C`) selection states, inset hairlines on two keylines (16px / 64px), one anchor action blue (`#0A62E8` / `#0A84FF`), semantic green/amber/red status, warm 36px icon tiles (`#F2F0EB` / `#E9E7E2`), calm `Public Sans` hierarchy with `JetBrains Mono` strictly for metrics and IDs, and an **AgentsView-style Device Activity Heatmap + Live Running Inference Card** as Popcorn's signature view.

**STORY**: A Member opens Popcorn and lands on a calm 4-page Material 3 + RexPocket workspace (`Home`, `Usage`, `Endpoints`, `Models`) with ONLY their own devices (`Billy's 4090`, `M4 Mini`, `MacBook Air`) in the left rail. `Home` shows live running inference on the selected device with an unmistakable Stop Now button, summary rows for Collectives (`Family · 4 nodes`, `Close Friends · 1,482 nodes`), and Quick Controls; `Usage` shows AgentsView-inspired compute history, a 7×24 activity heatmap, daily contributed-vs-consumed bars, and recent runs; `Endpoints` scales 1,482-node Collectives via model-aggregated search that maps each row to an explicit 1:1 pinned Node binding (`/e/<id>/v1`, never a router) alongside MCP/CLI Harness previews; `Models` manages Model Storage Quota, pluggable Catalogs, incoming/outgoing Collective Model Requests, and Allow/Block policies.

**FIRST VIEWPORT**: At 1440×900, a calm two-pane Material 3 / RexPocket layout: left rail with 4 pill-indicator top-level navigation items (`Home`, `Usage`, `Endpoints`, `Models`), a grouped white `My Devices` card (`3 Nodes`), and bottom floating Settings, Tray Preview, and 146-byte QR controls; right pure-paper canvas showing the selected device header (`Pause 2h` + `Stop Now`), a tonal Live Running Inference hero card (active model, requester, tok/s, wait slot, thin VRAM reserve bar), `My Collectives` summary rows with `Invite Ticket`, and `Quick Controls` — with `<840px` collapsing cleanly into a 4-item bottom navigation bar and mobile device pills.

**FORM**: User-pinned Rex / RexPocket + Material 3 Operate master-detail system (`seed:8173d40ae4be66d8`).

**FINISH**: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
