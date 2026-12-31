---
name: Popcorn
description: Calm household-utility design language for peer-to-peer local AI inference across desktop and mobile.
colors:
  accent-blue: "#0A62E8"
  accent-blue-on-key: "#0A56CC"
  accent-blue-dark: "#4DA3FF"
  accent-blue-on-key-dark: "#8BC4FF"
  key-on-light: "#DCE7FB"
  key-on-dark: "#12345C"
  muted-on-key-light: "#274775"
  muted-on-key-dark: "#C4DCF8"
  surface-tonal-light: "#F5F7FC"
  surface-tonal-dark: "#191C24"
  bar-contrib-dark: "#0A84FF"
  bar-consume-light: "#8FB6F5"
  bar-consume-dark: "#2B5088"
  status-ok: "#137A3D"
  status-ok-soft: "#E5F4EB"
  status-ok-dark: "#30D158"
  status-ok-soft-dark: "rgba(48, 209, 88, 0.16)"
  status-amber: "#9A6300"
  status-amber-soft: "#FCF2DB"
  status-amber-dark: "#FFD60A"
  status-amber-soft-dark: "rgba(255, 214, 10, 0.16)"
  status-danger: "#C7162B"
  status-danger-soft: "#FCE8EB"
  status-danger-dark: "#FF453A"
  status-danger-soft-dark: "rgba(255, 69, 58, 0.16)"
  heat-idle-light: "#EAEAF0"
  heat-low-light: "#C5E4D0"
  heat-mid-light: "#6AC28C"
  heat-high-light: "#1B8747"
  heat-quiet-light: "#F3E4BE"
  heat-quiet-border-light: "#D9B972"
  heat-idle-dark: "#222228"
  heat-low-dark: "#16442A"
  heat-mid-dark: "#207A44"
  heat-quiet-dark: "#3A3220"
  heat-quiet-border-dark: "#6E5824"
  paper-grouped-light: "#F2F2F7"
  paper-surface-light: "#FFFFFF"
  code-surface-light: "#F6F6FA"
  key-light: "#E9E9EF"
  hairline-light: "#E2E2EA"
  ink-primary-light: "#1C1C1E"
  ink-muted-light: "#5C5C64"
  tile-warm-light: "#F2F0EB"
  paper-grouped-dark: "#0A0A0B"
  paper-canvas-dark: "#0F0F11"
  paper-surface-dark: "#161618"
  raised-dark: "#242427"
  key-dark: "#232326"
  hairline-dark: "#28282D"
  float-border-dark: "#323236"
  ink-primary-dark: "#F2F2F7"
  ink-muted-dark: "#9A9AA2"
  tile-warm-dark: "#E9E7E2"
typography:
  headline:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "22px"
    fontWeight: 700
    lineHeight: 1.45
    letterSpacing: "-0.02em"
  metric:
    fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "21px"
    fontWeight: 700
    lineHeight: 1.45
    letterSpacing: "-0.02em"
    fontFeature: "tnum"
  title-lg:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "19px"
    fontWeight: 700
    lineHeight: 1.45
    letterSpacing: "-0.015em"
  title:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "16px"
    fontWeight: 700
    lineHeight: 1.45
    letterSpacing: "-0.01em"
  body:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.45
    letterSpacing: "0em"
  body-strong:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "14.5px"
    fontWeight: 600
    lineHeight: 1.45
    letterSpacing: "0em"
  control:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "13.5px"
    fontWeight: 600
    lineHeight: 1.45
    letterSpacing: "0em"
  label:
    fontFamily: "Public Sans, -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif"
    fontSize: "12.5px"
    fontWeight: 600
    lineHeight: 1.45
    letterSpacing: "0em"
  code:
    fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.55
    letterSpacing: "0em"
    fontFeature: "tnum"
  badge:
    fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "11.5px"
    fontWeight: 500
    lineHeight: 1.45
    letterSpacing: "0em"
    fontFeature: "tnum"
rounded:
  cell: "4px"
  tile: "10px"
  control: "12px"
  card: "16px"
  hero: "20px"
  sheet: "24px"
  pill: "999px"
spacing:
  2xs: "4px"
  xs: "8px"
  sm: "12px"
  md: "16px"
  lg: "20px"
  xl: "24px"
  2xl: "28px"
components:
  nav-item:
    textColor: "{colors.ink-muted-light}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.pill}"
    padding: "0 16px"
    height: "48px"
  nav-item-active:
    backgroundColor: "{colors.key-on-light}"
    textColor: "{colors.accent-blue-on-key}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.pill}"
    padding: "0 16px"
    height: "48px"
  button-primary:
    backgroundColor: "{colors.accent-blue}"
    textColor: "{colors.paper-surface-light}"
    typography: "{typography.control}"
    rounded: "{rounded.pill}"
    padding: "7px 15px"
    height: "38px"
  button-secondary:
    backgroundColor: "{colors.key-light}"
    textColor: "{colors.ink-primary-light}"
    typography: "{typography.control}"
    rounded: "{rounded.pill}"
    padding: "7px 15px"
    height: "38px"
  button-danger:
    backgroundColor: "{colors.status-danger}"
    textColor: "{colors.paper-surface-light}"
    typography: "{typography.control}"
    rounded: "{rounded.pill}"
    padding: "7px 15px"
    height: "38px"
  float-circle:
    backgroundColor: "{colors.paper-surface-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.pill}"
    width: "46px"
    height: "46px"
  float-circle-armed:
    backgroundColor: "{colors.key-on-light}"
    textColor: "{colors.accent-blue}"
    rounded: "{rounded.pill}"
    width: "46px"
    height: "46px"
  tonal-hero:
    backgroundColor: "{colors.surface-tonal-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.hero}"
    padding: "22px 24px"
  group-card:
    backgroundColor: "{colors.paper-surface-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.card}"
  panel-card:
    backgroundColor: "{colors.paper-grouped-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.card}"
  tag-ok:
    backgroundColor: "{colors.status-ok-soft}"
    textColor: "{colors.status-ok}"
    rounded: "{rounded.pill}"
    padding: "3px 10px"
  tag-amber:
    backgroundColor: "{colors.status-amber-soft}"
    textColor: "{colors.status-amber}"
    rounded: "{rounded.pill}"
    padding: "3px 10px"
  tag-danger:
    backgroundColor: "{colors.status-danger-soft}"
    textColor: "{colors.status-danger}"
    rounded: "{rounded.pill}"
    padding: "3px 10px"
  tag-neutral:
    backgroundColor: "{colors.key-light}"
    textColor: "{colors.ink-muted-light}"
    rounded: "{rounded.pill}"
    padding: "3px 10px"
  tag-accent:
    backgroundColor: "{colors.key-on-light}"
    textColor: "{colors.accent-blue-on-key}"
    rounded: "{rounded.pill}"
    padding: "3px 10px"
  search-pill:
    backgroundColor: "{colors.paper-grouped-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.pill}"
    padding: "0 14px"
    height: "46px"
  field-input:
    backgroundColor: "{colors.paper-surface-light}"
    textColor: "{colors.ink-primary-light}"
    rounded: "{rounded.control}"
    padding: "0 14px"
    height: "44px"
  code-panel:
    backgroundColor: "{colors.code-surface-light}"
    textColor: "{colors.ink-primary-light}"
    typography: "{typography.code}"
    rounded: "{rounded.card}"
    padding: "14px 16px"
---

# Design System: Popcorn

## Overview

**Creative North Star: "Quiet Household Utility"**

Popcorn pairs RexPocket's grouped-paper restraint with Material 3's calm three-tier hierarchy so a peer-to-peer compute daemon feels as approachable and trustworthy as a native system preference pane. The workspace puts the hardware owner's own machines first: live running inference, immediate VRAM eviction, and plain-English hardware fit sit cleanly on flat paper surfaces while cryptographic identity, Post-Quantum handshakes, and 1,500-node Collective indexing stay tucked behind scannable tables and 146-byte QR sheets.

Both shipping targets share this exact design language: the primary desktop application ships as a pure-Rust GPU-accelerated native window and system tray built with **GPUI (`zed-industries/gpui`) + `gpui-kit` (`longbridge/gpui-kit`)** (zero WebView, never opening an external browser) directly hosting the local Rust Node daemon, and the Phase 2 mobile companion ships in **Flutter + `flutter_rust_bridge`**. Across both platforms, the interface rejects neon cybernetics, gradients, glassmorphism, backdrop blur, and decorative glow in favor of crisp neutral surfaces, one disciplined action blue, and honest numeric telemetry.

**Key Characteristics:**
- Grouped paper chrome paired with flat pure-paper detail canvases and Material 3 tonal hero containers.
- Zero gradients, zero glassmorphism, zero ambient glow; hierarchy comes from surface stepping and inset hairlines.
- Single anchor action blue alongside strict semantic green, amber, and red status badges always backed by plain text.
- Calm `Public Sans` UI copy paired with tabular `JetBrains Mono` strictly for metrics, endpoint bindings, and Harness payloads.
- Full Light and Dark appearance parity engineered for both GPUI + `gpui-kit` native desktop windows and Flutter mobile screens.

## Colors

The palette is built on cool-neutral grouped paper and crisp card surfaces anchored by one vivid action blue, semantic traffic-light statuses, warm neutral device tiles, and a five-step activity heatmap scale.

### Primary
- **Action Blue** (`#0A62E8` light / `#4DA3FF` dark text & focus; `#0A62E8` filled button background in both appearances): Primary pill buttons, active focus rings, VRAM weight segments, quota fill bars, and direct `/e/<id>/v1` binding links. Dark mode lifts foreground blue to `#4DA3FF` for WCAG AA legibility on `#0F0F11` and `#161618` while preserving `#0A62E8` behind white button labels.
- **Selected Key Wash** (`#DCE7FB` light / `#12345C` dark, paired with **Action Blue On-Key** `#0A56CC` / `#8BC4FF` and **Muted On-Key** `#274775` / `#C4DCF8`): Active navigation pills, selected device rows in the left rail, armed floating controls, and the quota cap track.
- **Tonal Hero Wash** (`#F5F7FC` light / `#191C24` dark): Material 3 primary-container tint reserved for top-of-page hero summaries (Live Running Inference, Confirmed Reciprocity, Model Storage Quota).
- **Compute Series Blues** (`#0A62E8` light / `#0A84FF` dark for contributed GPU-hours; `#8FB6F5` light / `#2B5088` dark for consumed GPU-hours): Two-tone bar comparisons on the Usage page.

### Secondary
- **Active Green** (`#137A3D` on `#E5F4EB` light; `#30D158` on `rgba(48, 209, 88, 0.16)` dark): Live serving dots, KV-cache VRAM segments, `Great Fit` and `Completed` badges, PQC status tags, and high-activity heatmap cells.
- **Quiet Amber** (`#9A6300` on `#FCF2DB` light; `#FFD60A` on `rgba(255, 214, 10, 0.16)` dark): `Tight Fit` warnings, VRAM reserve segments, `Preempted (Wake)` outcomes, and pending outgoing model requests.
- **Preempt Red** (`#C7162B` on `#FCE8EB` light; `#FF453A` text / `#C7162B` filled button on `rgba(255, 69, 58, 0.16)` dark): Immediate 0-second `Stop Now` VRAM eviction buttons, over-quota bars, and blocked model policies.
- **Activity Heatmap Ramp** (Light: Idle `#EAEAF0`, Low `#C5E4D0`, Medium `#6AC28C`, High `#1B8747`, Quiet Hours `#F3E4BE` with `#D9B972` inset border; Dark: Idle `#222228`, Low `#16442A`, Medium `#207A44`, High `#30D158`, Quiet Hours `#3A3220` with `#6E5824` inset border): Seven-day hourly compute grid separating fail-closed Quiet Hours from idle and active serving.

### Neutral
- **Grouped Paper** (`#F2F2F7` light / `#0A0A0B` dark): Left rail background, modal sheet interior, and light-mode grouped panels on the detail canvas.
- **Pure Paper Canvas & Elevated Surface** (`#FFFFFF` light; `#0F0F11` main canvas and `#161618` card/panel/code surface in dark): Detail reading plane and crisp grouped cards sitting on the rail.
- **Raised Floating Chrome** (`#FFFFFF` light / `#242427` dark, with `#323236` dark structural stroke): Circular floating rail actions and the native tray preview popover.
- **Control Key & Code Surface** (`#E9E9EF` light / `#232326` dark for pills, segmented tracks, and progress tracks; `#F6F6FA` light / `#161618` dark for code/MCP panels).
- **Hairline Divider** (`#E2E2EA` light / `#28282D` dark): All `1px` pane borders, table rules, search borders, and inset list separators.
- **Primary & Muted Ink** (`#1C1C1E` / `#5C5C64` light; `#F2F2F7` / `#9A9AA2` dark): Primary labels, body copy, secondary metadata, and inactive icons.
- **Warm Device Tile** (`#F2F0EB` light / `#E9E7E2` dark, always paired with `#1C1C1E` ink): Neutral-warm square tiles framing hardware icons (`RTX 4090`, `M4 Mini`, `MacBook Air`).

### Named Rules
**The One Action Blue Rule.** Reserve `#0A62E8` (light) / `#4DA3FF` (dark) exclusively for primary actions, active selection fills, focus rings, and contributed-compute series; never tint chrome, headings, or decorative dividers with accent blue.

**The Paired Status Rule.** Semantic green, amber, and red carry real hardware or reciprocity state only—and must always pair with plain-English text or an icon so state never relies on color alone.

**The Warm Tile Invariant.** Device icon tiles remain warm neutral paper (`#F2F0EB` light / `#E9E7E2` dark) with dark ink (`#1C1C1E`) in both appearances so hardware glyphs stay immediately scannable against dark rail cards.

## Typography

**Display / UI Font:** `Public Sans` (fallback: `-apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif`)
**Label / Telemetry Mono Font:** `JetBrains Mono` (fallback: `ui-monospace, SFMono-Regular, Menlo, monospace`)

**Character:** Calm, civic clarity for household controls paired with razor-sharp monospace alignment for live inference speeds, storage quotas, and direct OpenAI endpoint paths.

### Hierarchy
- **Headline** (Bold `700`, `22px`, line-height `1.45`, tracking `-0.02em`): Top bar page and selected-device titles. Never oversized beyond `22px`.
- **Metric** (`JetBrains Mono`, Bold `700`, `21px`, line-height `1.45`, tracking `-0.02em`, `tabular-nums`): Primary numeric readouts inside tonal hero containers (`44 tok/s`, `35.2 GPU-h`, `1.84M`).
- **Large Title** (Bold `700`, `19px`, line-height `1.45`, tracking `-0.015em`): Brand wordmark (`19px`, `-0.02em`), tonal hero titles, and modal sheet titles (`18px`).
- **Section Title** (Bold `700`, `16px`, line-height `1.45`, tracking `-0.01em`): Content section headings (`My Collectives`, `Quick Controls`, `Served Compute by Day & Hour`).
- **Body & Strong Body** (Regular `400`, `15px`, line-height `1.45` for base text; SemiBold `600`, `14.5px` for navigation items and list row titles): Everyday prose, device names, and search inputs.
- **Control & Table Text** (SemiBold `600` or Regular `400`, `13.5px`, line-height `1.45`): Pill buttons, subtitles, notice banners, and data table cells.
- **Label & Micro-Telemetry** (SemiBold `600`, `12px`–`12.5px` for rail headers, tags, table headers, and row subtitles; `JetBrains Mono` `12.5px` line-height `1.55` for MCP/CLI code blocks; `11.5px` for nav badges and chart axes).

### Named Rules
**The Calm Ceiling Rule.** Page headers cap at `22px` bold with zero display-scale hero banners, keeping the workspace at native utility density rather than marketing-page scale.

**The Tabular Telemetry Rule.** Every live metric, token count, GPU-hour total, VRAM figure, endpoint binding (`/e/<id>/v1`), and JSON payload uses `JetBrains Mono` with `tabular-nums`, while human labels and prose stay in `Public Sans`.

## Layout

Desktop (`>=840px`, GPUI + `gpui-kit` native desktop window) uses a fixed-height two-pane master-detail grid: a persistent left rail (`minmax(292px, 336px)`) separated by a `1px` hairline from a scrollable detail canvas (`minmax(0, 1fr)`). Inside the detail canvas, both the sticky top bar (`min-height: 68px`) and main body are capped at `960px` max-width (`28px` horizontal padding, `24px` top / `64px` bottom padding, `28px` vertical section rhythm) so dense tables and heatmaps stay comfortable on wide monitors without stretching edge to edge.

Below `840px` (compact desktop windows and Phase 2 Flutter mobile screens), the left rail collapses into a 4-column bottom navigation bar (`Home`, `Usage`, `Endpoints`, `Models`), the selected device switcher moves into a horizontally scrollable pill strip at the top of `Home`, rail utilities (`QR` and `Settings`) surface as `36px` icon circles in the top bar, hero metrics reflow into a 2-column grid, and the 24-hour heatmap folds cleanly into 12 two-hour buckets (`28px` day column + `12` equal columns).

Spacing follows a tight `4px` base cadence: `4px` (nav item & heatmap gaps), `8px` (floating button & legend clusters), `12px` (section header & analytics padding gaps), `16px` (row & sheet padding), `20px` (rail section rhythm & mobile content gap), `24px` (tonal hero padding), and `28px` (desktop content rhythm & metric columns).

### Named Rules
**The My-Devices-First Rule.** The persistent left rail holds only the four top-level pages and the Member's own Nodes; multi-hundred-node Collectives stay inside model-aggregated search and summary rows rather than expanding into the rail.

**The Two-Keyline Hairline Rule.** Dividers inside grouped cards never span edge to edge: inset list rows align hairlines to the start of the text column (`60px` on device rows, `52px` on icon setting rows, `16px` on text-only panel rows).

## Elevation & Depth

Popcorn is flat by default and communicates layer order through three subtle neutral paper steps rather than heavy drop shadows. In Light mode, white grouped cards (`#FFFFFF`) sit on cool grouped paper (`#F2F2F7`) inside the rail, while tonal hero containers (`#F5F7FC`) and cool-gray panel cards (`#F2F2F7`) rest cleanly on the pure white detail canvas (`#FFFFFF`). In Dark mode, the rail (`#0A0A0B`), detail canvas (`#0F0F11`), neutral cards (`#161618`), tonal hero (`#191C24`), and raised chrome (`#242427`) step upward cleanly without blur or glow.

### Shadow Vocabulary
- **Floating Chrome Shadow (Light only)** (`box-shadow: 0 6px 20px rgba(0, 0, 0, 0.12), 0 1px 3px rgba(0, 0, 0, 0.06)`): Used exclusively on the bottom floating rail action circles and the native tray preview popover in Light appearance. In Dark appearance this shadow is removed (`none`) and replaced by a `1px` `#323236` border.
- **Active Segment Lift** (`box-shadow: 0 1px 3px rgba(0, 0, 0, 0.08)`): Subtle physical separation for the selected pill inside a segmented control track.
- **Modal Sheet Backdrop & Shadow** (`rgba(0, 0, 0, 0.36)` scrim with `box-shadow: 0 20px 60px rgba(0, 0, 0, 0.25)`): Reserved solely for bottom-anchored modal sheets (`Settings`, `146-Byte QR`, `Request Model`).

### Named Rules
**The Paper-Over-Shadow Rule.** Resting cards and tonal containers convey hierarchy strictly through surface-step contrast (`#F2F2F7` vs `#FFFFFF` vs `#F5F7FC` in light; `#0A0A0B` vs `#0F0F11` vs `#161618` vs `#191C24` in dark) with zero drop shadows, zero gradients, and zero backdrop blur.

**The Dark Hairline Swap Rule.** In Dark appearance, floating chrome replaces light-mode drop shadows (`--shadow-float: none`) with a crisp `1px` structural stroke (`#323236`).

## Shapes

Form language pairs full-pill interactive controls with generously rounded architectural containers, softening dense hardware telemetry without turning playful.

- **Full Pill (`999px`)**: All primary/secondary/danger buttons, navigation drawer active indicators, segmented control tracks and tabs, status tags, search inputs, floating rail circles (`46px`), VRAM and quota progress bars, and scrollbar thumbs.
- **Hero Container (`20px`)**: Top-of-page tonal summary surfaces (`Live Running Inference`, `Confirmed Reciprocity`, `Model Storage Quota`).
- **Standard Card (`16px`)**: Grouped device cards, panel cards, analytics boxes, code/MCP payload panels, and the tray preview popover.
- **Bottom Sheet (`24px` top, `18px` bottom)**: Modal drawers anchored near the bottom viewport edge with a centered `38px × 4px` pill drag handle.
- **Sub-Controls (`12px`) & Tiles (`10px`)**: Form inputs, notice bars, and mobile nav pills use `12px`; `34px` warm device tiles, tray menu rows, and clickable 1:1 endpoint binding buttons use `10px`.
- **Data Cells (`4px`)**: Heatmap squares (`16px` tall, `4px` radius) and bar-chart columns (`4px 4px 2px 2px` top-rounded).

## Components

Interactive controls feel crisp, immediate, and unmistakable—every button communicates reversible control, and every status surface makes preemption state legible at a glance.

### Buttons
- **Shape:** Full pill (`999px`), minimum `38px` height, `7px 15px` padding (`13.5px` SemiBold, `7px` icon-to-label gap).
- **Primary:** Filled Action Blue (`#0A62E8`) with pure white text (`#FFFFFF`) for affirmative actions (`Resume Auto`, `Accept & Download`, `Request Model from Collective`).
- **Secondary / Neutral:** Control Key (`#E9E9EF` light / `#232326` dark) with primary ink for calm utility controls (`Pause 2h`, `Invite Ticket`, `Ignore`). Armed state shifts to Selected Key Wash (`#DCE7FB` / `#12345C`) with Action Blue On-Key text.
- **Danger:** Filled Preempt Red (`#C7162B`) with white text reserved for immediate 0-second VRAM reclamation (`Stop Now`), dropping to `0.45` opacity when VRAM is already free.
- **Floating Action Circles:** `46px × 46px` full circles anchored at the rail bottom (`Settings`, `Tray Preview`, `146-byte QR`), using Raised surface + floating shadow (light) or `#323236` border (dark).
- **Focus & Motion:** `150ms ease-out` color/background transitions and a crisp `2px solid` Action Blue focus-visible outline offset by `2px`.

### Chips & Status Tags
- **Style:** Full pill (`999px`), `3px 10px` padding, `12px` SemiBold, `whitespace: nowrap`.
- **Variants:** Soft semantic washes for `ok` (`Running now`, `Great Fit`, `PQC`), `amber` (`Tight Fit`, `Preempted (Wake)`, `Waiting`), `danger` (`Blocked`), `accent` (`Tier 1`, `2 new`), and `neutral` (`Sample data`, `Paused`).

### Cards / Containers
- **Tonal Hero Container:** `20px` radius, `22px 24px` padding, Tonal Hero Wash (`#F5F7FC` / `#191C24`), zero borders or shadows. Holds title/subtitle, status tag, 4-metric tabular readout row, and a `10px`-tall segmented VRAM reserve bar (`Weights` blue, `KV` green, `Free` track, `Reserve` amber) or shared-scale storage quota bar (`160ms–200ms ease-out` width transitions).
- **Grouped & Panel Cards:** `16px` radius, zero border, clipped overflow, `min-height: 60px–62px` interactive rows separated by inset `1px` hairlines (`60px` left inset on device rows, `16px` on panel rows). Selected rows flood with Selected Key Wash and hide adjacent hairlines.
- **Analytics & Code Containers:** `16px` radius (`18px 20px` padding for heatmap/bar boxes on grouped neutral paper; `14px 16px` padding with `1px` hairline border on Code Surface for `JetBrains Mono` Harness payloads).

### Inputs / Fields
- **Inline Search Pill:** `46px` height, `999px` radius, `0 14px` padding, grouped paper background with `1px` hairline border and leading `18px` search icon.
- **Sheet Text & Select Fields:** `44px` height, `12px` radius, `0 14px` padding, surface background with `1px` hairline border, paired with `13px` SemiBold muted field labels.
- **Segmented Controls:** Full-pill Key track (`3px` padding) containing `32px`-tall pill buttons; active option lifts onto Surface background with a `1px` subtle drop shadow.
- **Range Slider:** Full-width native range input accented with Action Blue (`accent-color`), paired above a shared `0–120 GB` dual-layer quota cap bar that shifts fill to Preempt Red when pinned storage meets or exceeds quota.

### Navigation
- **Desktop Left Rail:** Four `48px`-tall full-pill items (`Home`, `Usage`, `Endpoints`, `Models`) with `20px` `1.8px`-stroke outline SVG icons, `14.5px` SemiBold labels, and trailing mono pill badges (`7`, `2 req`). Active item uses Selected Key Wash with Action Blue On-Key ink and solid blue badge. Below the nav sits the grouped `My Devices` card with warm `34px` device tiles and live blue activity dots (`10px` circle ringed by surface color).
- **Mobile Bottom Bar (`<840px`):** Four equal-width `12px`-radius stacked icon+label tabs (`11.5px` SemiBold) over a `1px` top border on Surface background.

### Signature Component: Live Running Inference Hero & Activity Heatmap
- **Live Running Inference Hero:** Combines immediate owner awareness (active model, requester, Collective, Harness, direct `/e/<id>/v1` binding badge) with four tabular mono telemetry columns (`Decode speed`, `Tokens out`, `Elapsed`, `Wait slot`) and a physical VRAM pool bar showing exact active vs. reserved GiB directly below the `Pause 2h` and `Stop Now` controls.
- **AgentsView-Inspired Activity Heatmap:** A 7×24 hourly grid (`16px`-tall `4px`-radius cells on desktop, merged into 7×12 two-hour buckets on mobile) distinguishing fail-closed Quiet Hours (`#F3E4BE` / `#3A3220` with inset border) from idle and three green intensity tiers, paired with a 7-day contributed-vs-consumed GPU-hour dual bar chart.

## Do's and Don'ts

### Do:
- **Do** put the hardware owner's own Nodes and immediate `Pause` / `Stop Now` controls at the top of the workspace before any Collective or peer view.
- **Do** keep resting cards flat on grouped paper and reserve drop shadows strictly for Light-mode floating chrome, active segments, and modal sheets.
- **Do** pair every semantic color dot or tint with explicit text (`Great Fit`, `Paused`, `Quiet Hours`, `Preempted (Wake)`) and keep illustrative sample views clearly labeled (`Sample data`).
- **Do** format every live metric, token count, GPU-hour figure, VRAM value, and `/e/<id>/v1` endpoint binding in `JetBrains Mono` with `tabular-nums`.
- **Do** aggregate large Collectives by model with explicit 1:1 Node bindings rather than listing hundreds of individual peers in the left rail.
- **Do** use clean `1.8px`-stroke inline SVGs for all icons and `2px` offset Action Blue `:focus-visible` outlines on every interactive element.

### Don't:
- **Don't** introduce gradients, glassmorphism, backdrop blur, or neon ambient glows anywhere in Light or Dark appearance.
- **Don't** use oversized marketing display headings (`>22px`), uppercase micro-kickers, or decorative eyebrow labels above section titles.
- **Don't** expose raw cryptographic public keys, router abstractions, or fake extrapolated speeds where hardware or receipt coverage is uncertain.
- **Don't** tint neutral chrome, borders, or secondary text with Action Blue—keep blue rare so active selections and primary buttons read instantaneously.
- **Don't** invert warm device tiles (`#F2F0EB` / `#E9E7E2`) to dark gray in Dark appearance; keep their warm paper contrast consistent across themes.
