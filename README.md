# Popcorn

Peer-to-peer local AI inference sharing for invite-only groups. Pool idle GPUs
with friends or across your own machines, with no cloud, no central server and
no automatic router.

**Popcorn is a work in progress.** Expect bugs, rough edges and storage formats
that change without warning. Desktop releases are not yet Apple-notarized or
Authenticode-signed.

## Download

Pick the latest build for your platform from
[GitHub Releases](https://github.com/PetalNet/popcorn/releases/latest). Every
desktop bundle includes the Popcorn app (`popcorn-desktop`), the background
Node daemon (`popcorn-node`) and the CLI (`popcorn`).

| Platform | Download | Notes |
|---|---|---|
| macOS (Apple Silicon) | [Popcorn-macos-arm64.dmg](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-macos-arm64.dmg) | Includes Metal-accelerated `llama-server` |
| macOS (Intel) | [Popcorn-macos-x86_64.dmg](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-macos-x86_64.dmg) | Install `llama.cpp` via Homebrew for local serving |
| Windows (x64, portable) | [Popcorn-windows-x64.zip](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-windows-x64.zip) | Unzip and run `popcorn-desktop.exe`; includes Vulkan/CPU `llama-server` |
| Windows (x64, installer) | [Popcorn-windows-x64.msi](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-windows-x64.msi) | Per-user installer with Start Menu shortcut and `llama-server` |
| Linux (x64, AppImage) | [Popcorn-linux-x86_64.AppImage](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-linux-x86_64.AppImage) | `chmod +x` and run; includes Vulkan/CPU `llama-server` |
| Linux (x64, Debian/Ubuntu) | [popcorn-linux-amd64.deb](https://github.com/PetalNet/popcorn/releases/latest/download/popcorn-linux-amd64.deb) | `sudo apt install ./popcorn-linux-amd64.deb`; includes `llama-server` and user service |
| Linux (arm64, Debian/Ubuntu) | [popcorn-linux-arm64.deb](https://github.com/PetalNet/popcorn/releases/latest/download/popcorn-linux-arm64.deb) | `sudo apt install ./popcorn-linux-arm64.deb`; includes `llama-server` and user service |
| Android (arm64) | [F-Droid](#android) or [Popcorn-android-arm64.apk](https://github.com/PetalNet/popcorn/releases/latest/download/Popcorn-android-arm64.apk) | Companion admin app only; never serves inference |

Checksums for every file are published in
[SHA256SUMS.txt](https://github.com/PetalNet/popcorn/releases/latest/download/SHA256SUMS.txt),
with GitHub build provenance attestations attached to each release.

**Unsigned desktop builds:** On macOS, drag `Popcorn.app` into `/Applications`
and clear quarantine before first launch (`xattr -dr com.apple.quarantine
/Applications/Popcorn.app`, or Right-click -> Open). On Windows, click **More
info -> Run anyway** if SmartScreen prompts.

### Android

Add the [F-Droid repo](https://fdroid.link/#https://fdroid.petalcat.dev/repo?fingerprint=F87F8ABA330DB2A495A524B217A5CDDB1EF7F37B7CE2032C599CD731D0D23872)
([QR code](https://fdroid.petalcat.dev/repo/index.png)) and install Popcorn from
it for automatic updates, or download `Popcorn-android-arm64.apk` directly from
GitHub Releases. arm64 only. Updates track tagged GitHub Releases.

Repo fingerprint:

```
F87F8ABA330DB2A495A524B217A5CDDB1EF7F37B7CE2032C599CD731D0D23872
```

## Features

- **Your computer always comes first.** Per-GPU `Auto`, `Dedicated` and
  `Manual` sharing profiles, weekly Quiet Hours, fullscreen game detection,
  15-second graceful drain on wake and instant **Stop Now** VRAM eviction
- **Serverless peer-to-peer Collectives.** Direct QUIC connections over
  [iroh](https://github.com/n0-computer/iroh) with LAN discovery and relay
  fallback, authenticated with post-quantum `ML-DSA-65` identities and
  `X25519MLKEM768` transport key exchange
- **Explicit 1:1 OpenAI endpoints, never a router.** Every peer, Compute Target
  and model gets an immutable loopback URL (`http://127.0.0.1:7410/e/<id>/v1`)
  verified by capability canaries (chat, streaming, tools, JSON schema)
- **Built-in AI harness integration.** One-click OpenCode provider sync,
  Claude Code and Codex MCP setup (`popcorn_availability`,
  `popcorn_endpoint_info`, `popcorn_chat`), and a full `popcorn` CLI
- **Model management with hard disk quotas.** Browse the starter catalog or
  search Hugging Face GGUFs with live VRAM fit badges, per-model context sizes
  (16K–200K) with Flash Attention and Q8_0 KV cache, and Collective model
  requests
- **Native GPUI desktop app and Android companion.** Pure-Rust GPU-accelerated
  desktop window and system tray (`gpui-kit`) with in-app updates, plus a
  Flutter Android companion for remote pause, Stop Now, Quiet Hours and
  Collective visibility

Not implemented yet:

- Apple Developer ID signing/notarization and Windows Authenticode signing
- iOS App Store or TestFlight distribution (iOS source builds locally)
- Automatic in-app update installation on Linux (the app notifies you and links
  to the release)
- Bundled `sd-server` and `whisper-server` runtimes (chat and embeddings via
  `llama-server` work out of the box; image and audio runtimes must be on
  `PATH`)
- Mobile remote webhook, quota, profile, governance vote and 30d/90d rollup
  handlers on the desktop Node (see [mobile/README.md](mobile/README.md))
- Cross-machine model sharding

## Quickstart

### Desktop

1. Download and launch Popcorn for your platform.
2. Walk through onboarding to pick a display name, set your GPU sharing profile
   and disk quota, and either create a Collective or join one with a 146-byte
   Invite Ticket QR.
3. Install a model from **Models**, then open **Endpoints** to copy an
   OpenAI-compatible URL or connect **OpenCode**, **Claude Code** or **Codex**
   in one click.

### CLI and harnesses

`popcorn` talks to your local Node at `http://127.0.0.1:7410` using
`local_token` from your Popcorn data directory (or `POPCORN_LOCAL_TOKEN`).

```bash
popcorn status
popcorn availability --horizon-s 900 --json
popcorn endpoint --id <binding-id> --json
popcorn opencode export --merge-config "$HOME/.config/opencode/opencode.json"
popcorn mcp
```

See [crates/popcorn-cli/README.md](crates/popcorn-cli/README.md) for
non-interactive setup, QR enrollment, Quiet Hours and offline release manifest
signing.

## Building

Needs Rust `1.100.1` via [rustup](https://rustup.rs/) (pinned in
[rust-toolchain.toml](rust-toolchain.toml)). For the mobile companion, also
install Flutter `3.50.1`, JDK 21, `cargo-ndk` and the Android NDK selected by
Flutter.

```bash
cargo build --locked --release --bin popcorn-desktop --bin popcorn-node --bin popcorn
cargo test --locked --workspace
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for Linux system libraries, packaging
scripts, mobile builds and the repository layout.

## AI use

Most of the code and design documents in this repository were written by AI
agents (mainly Claude, Codex and Antigravity). Keep that in mind before
trusting Popcorn with sensitive prompts or untrusted peers.

## Credits

Popcorn builds on [iroh](https://github.com/n0-computer/iroh) (Apache-2.0 /
MIT), [gpui-kit](https://github.com/longbridge/gpui-kit) and GPUI (Apache-2.0),
[llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT),
[fips204](https://github.com/integritychain/fips204) (MIT / Apache-2.0),
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge) (MIT),
[Public Sans](https://public-sans.digital.gov/) (OFL) and
[JetBrains Mono](https://www.jetbrains.com/lp/mono/) (OFL).

## License

[Apache-2.0](LICENSE)
