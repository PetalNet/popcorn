# Working on Popcorn

Open a pull request against `main`. CI runs Rust formatting, Clippy, workspace
tests, packaging validation and the Flutter analyzer and tests. Run the checks
below locally before opening a PR.

## House rules

- **Never turn Popcorn into a router.** Every Endpoint Binding maps 1:1 to a
  single Collective, Node, Compute Target and model revision. Harnesses choose
  endpoints explicitly.
- **The owner's computer always wins.** Idle detection, fullscreen game
  detection, Quiet Hours and Stop Now must enforce locally on the serving Node
  regardless of what any peer or Harness asks for.
- **Prompts and outputs stay off Collective history.** Only signed usage counts,
  availability state and governance records replicate across Collectives.
- **Made-up names only.** Use fictional names, aliases and keys in tests,
  fixtures, examples and docs. Never copy real machine names, accounts or
  secrets.
- **Keep terminology consistent.** Use the canonical vocabulary in
  [`docs/CONTEXT.md`](docs/CONTEXT.md) (`Collective`, `Member`, `Node`,
  `Compute Target`, `Endpoint Binding`, `Quiet Hours`, etc.).

## Repository layout

| Path | Contents |
|---|---|
| [`crates/popcorn-core`](crates/popcorn-core) | Pure domain types, Collective scheduling, priority tiers, model requests and canonical CBOR codecs. |
| [`crates/popcorn-pqc`](crates/popcorn-pqc) | Post-quantum `ML-DSA-65` identities, BIP-39 recovery, 146-byte QR payloads, Merkle history and signed release manifests. |
| [`crates/popcorn-net`](crates/popcorn-net) | `iroh` QUIC transport with `X25519MLKEM768` key exchange, mutual auth, LAN discovery and bootstrap admission. |
| [`crates/popcorn-store`](crates/popcorn-store) | SQLite WAL storage for Collective history, governance, forecasts, model requests and Node state. |
| [`crates/popcorn-runtime`](crates/popcorn-runtime) | Hardware profiler, OS idle/fullscreen detection, model storage quotas, `llama-server` process supervisor and capability canaries. |
| [`crates/popcorn-node`](crates/popcorn-node) | Background Node daemon, peer networking, 1:1 loopback OpenAI HTTP API and signed update verifier. |
| [`crates/popcorn-cli`](crates/popcorn-cli) | `popcorn` CLI, interactive/non-interactive onboarding, OpenCode export and 3-tool stdio MCP server. See [`crates/popcorn-cli/README.md`](crates/popcorn-cli/README.md). |
| [`crates/popcorn-desktop`](crates/popcorn-desktop) | Native `gpui-kit` desktop app, system tray, harness connectors and in-app updater. |
| [`crates/popcorn-mobile-ffi`](crates/popcorn-mobile-ffi) | `flutter_rust_bridge` v2 Rust bindings for the mobile companion. |
| [`mobile/`](mobile/) | Flutter companion app for Android and iOS. See [`mobile/README.md`](mobile/README.md). |
| [`packaging/`](packaging/) | Native macOS `.dmg`, Windows `.zip`/`.msi`, Linux `.AppImage`/`.deb` builders, `fetch-llama.sh` and release validation. See [`packaging/README.md`](packaging/README.md). |
| [`docs/`](docs/) | Domain glossary ([`CONTEXT.md`](docs/CONTEXT.md)), UI design spec ([`DESIGN.md`](docs/DESIGN.md)), ADRs ([`docs/adr/`](docs/adr/)) and feasibility research ([`docs/research/`](docs/research/)). |

## Building from source

### Requirements

- Rust `1.100.1` via [rustup](https://rustup.rs/) (selected automatically from
  [`rust-toolchain.toml`](rust-toolchain.toml))
- On Linux (for `popcorn-desktop`): `pkg-config`, `cmake`, `libfontconfig1-dev`,
  `libfreetype6-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libxcb1-dev`,
  `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libxcb-render0-dev`,
  `libwayland-dev`, `libvulkan-dev`, `libssl-dev`
- For Windows installers: MSVC C++ build tools, Windows SDK and WiX Toolset v4+
  (`dotnet tool install --global wix`)
- For the mobile companion: Flutter `3.50.1`, JDK 21, `cargo-ndk` and Android NDK
- `flutter_rust_bridge_codegen` `2.13.0` and `cargo-expand`, only if you change
  the mobile FFI API:

  ```bash
  cargo install --locked flutter_rust_bridge_codegen --version 2.13.0
  ```

### Setup and checks

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
bash packaging/release/validate-packaging.sh
```

For the mobile app:

```bash
cd mobile
flutter pub get
flutter analyze
flutter test
```

To also exercise the native Rust FFI integration test from `mobile/`, build the
host shared library first:

```bash
cargo build -p popcorn-mobile-ffi
cd mobile && flutter test test/native_test.dart
```

### Running locally

Start the Node daemon and desktop app in separate terminals, or run
`popcorn-desktop` from a directory that also contains `popcorn-node` (it starts
a sibling `popcorn-node` automatically if port `7410` is closed):

```bash
cargo run --bin popcorn-node
cargo run --bin popcorn-desktop
```

For local inference, place `llama-server` (and its shared libraries) beside the
Popcorn binaries, install `llama.cpp` on `PATH`, or point `POPCORN_LLAMA_SERVER`
at the binary. You can fetch the pinned release runtime with:

```bash
packaging/fetch-llama.sh linux-x64 /tmp/llama-runtime
```

### Changing the mobile bridge API

After editing `crates/popcorn-mobile-ffi/src/api.rs`, regenerate the Dart and
Rust bindings from `mobile/` and commit the generated files:

```bash
cd mobile && flutter_rust_bridge_codegen generate
```

### Packaging and releases

Each platform builder lives under [`packaging/`](packaging/) and writes into
`packaging/dist/`. Set `LLAMA_DIR` to bundle the pinned `llama-server` runtime
from `packaging/fetch-llama.sh`. See [`packaging/README.md`](packaging/README.md)
for native installer commands and offline ML-DSA-65 manifest signing.

After CI passes on main, an untagged workspace version automatically triggers
[`.github/workflows/release.yml`](.github/workflows/release.yml), which builds
every desktop installer and the release-signed Android APK, generates
`SHA256SUMS.txt`, attaches build provenance attestations and publishes the
GitHub Release. Before tagging a release, bump `[workspace.package].version` in
`Cargo.toml` and `version:` in `mobile/pubspec.yaml` together so every artifact
shares one version.

## Architecture

- **Core & crypto (`popcorn-core`, `popcorn-pqc`):** Collective state is
  represented as canonical CBOR records signed with Collective-scoped `ML-DSA-65`
  keys derived from a single 24-word recovery secret.
- **Transport (`popcorn-net`):** Peers connect over `iroh` QUIC using
  `X25519MLKEM768` (`rustls` + `aws-lc-rs`) and mutually verify their Node
  Delegations and active Roster Leases on connect.
- **Node & runtime (`popcorn-runtime`, `popcorn-node`, `popcorn-store`):** The
  Node runs in the owner's graphical session so OS idle and fullscreen signals
  reflect real user activity. It manages GGUF weights under an upfront disk
  quota, supervises `llama-server` workers, runs capability canaries and serves
  1:1 loopback OpenAI endpoints on `127.0.0.1:7410`.
- **Clients (`popcorn-desktop`, `popcorn-cli`, `mobile/`):** Thin native clients
  over the local loopback API (desktop and CLI) or authenticated peer admin
  streams (mobile).
