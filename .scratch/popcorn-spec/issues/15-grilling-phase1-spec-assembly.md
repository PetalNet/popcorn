# Assemble and ratify the phased Popcorn architecture and product specification

Type: grilling
Status: resolved
Blocked by: 07, 08, 09, 10, 11, 12, 13, 14

## Question

Synthesize all resolved research and decision tickets into the canonical phased specification at `.scratch/popcorn-spec/spec.md`:
1. Verify all domain terms match [CONTEXT.md](../../CONTEXT.md) with zero contradictions.
2. Confirm clean separation between **Phase 1 (buildable MVP core)**, **Phase 2 (model requests + mobile admin)**, and **Phase 3 (non-LLM workloads + security policies)**, including explicit architectural seams.
3. Ratify any remaining fog items (either resolved or explicitly deferred out of scope) and confirm readiness to hand off to `/to-tickets`.

## Answer

Assembled and ratified the complete phased specification at [spec.md](../spec.md), cross-checked against [CONTEXT.md](../../../CONTEXT.md), [ADR-0002](../../../docs/adr/0002-pqc-mldsa65-identity-x25519mlkem768-transport-and-batched-history.md), [PRODUCT.md](../../../PRODUCT.md), [DESIGN.md](../../../DESIGN.md), and all 17 child tickets (`01`–`14`, `16`–`18`).

### Final Ratifications
1. **Desktop UI Packaging Lock**: Phase 1 ships as a standalone **GPUI** (`zed-industries/gpui`) + **`gpui-kit`** (`longbridge/gpui-kit`) pure-Rust GPU-accelerated native desktop application window + system tray (zero WebView, never launching an external web browser); closing the window tears down the GPUI window surface while the Rust Node daemon and tray remain resident.
2. **Fog Item — Cross-home distributed model sharding**: Explicitly moved to **Out of Scope** for Phases 1–3; every model runs whole on a single Compute Target.
3. **Fog Item — Cross-platform packaging & serverless auto-updates**: Specified directly in Phase 1 (`spec.md` §3.5): macOS notarized `.dmg` + `LaunchAgent`, Windows `.msi` (WiX) + user-session autostart, Linux `.deb`/AppImage + `systemd --user`, plus opt-in `ML-DSA-65`-signed static release manifest updates with zero central runtime dependency.
4. **Fog of War Cleared**: Zero unresolved items remain in `Not yet specified`; Popcorn is ready to hand off to `/to-tickets` and Phase 1 implementation.
