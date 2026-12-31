# Evaluate Rust P2P transport and NAT traversal for streaming inference and mobile admin

Type: research
Status: resolved

## Question

What Rust-native P2P networking stacks best support Popcorn's data plane (streaming HTTP/SSE OpenAI Chat Completions) and control/admin plane (including iOS & Android mobile admin over cellular) with zero central control plane and optional stateless NAT hole-punching relays?

Compare against primary sources:
1. `iroh` (QUIC + direct hole-punching + stateless self-hostable relays + `iroh-h3` / custom ALPN streams)
2. `rust-libp2p` (QUIC/TCP + AutoNAT + DCUtR + Circuit Relay v2 + stream multiplexing)
3. WireGuard-based userspace meshes (`boringtun` / Tailscale-style DERP concepts) and WebRTC (`webrtc-rs` / `str0m`)

Evaluate each on:
- Residential NAT / CGNAT traversal success rates and stateless relay fallback (including self-/community-hostability)
- Automatic same-Household LAN direct pathing (mDNS / local discovery) with zero WAN hair-pinning
- Multiplexing arbitrary concurrent 1:1 non-routed per-peer HTTP/SSE streams ("15 to thousands of concurrent endpoints")
- Mobile (iOS & Android) Rust FFI support, background/foreground reconnect latency on cellular-to-Wi-Fi handoffs, and battery impact

## Answer

Prototype **`iroh 1.7.0`** with one bidirectional QUIC stream per explicitly selected Node+model, a relay-disabled Household LAN endpoint for zero WAN hair-pinning, and optional self-/community-hosted stateless WAN relays.

- **Non-routed 1:1 surface**: Expose a loopback OpenAI-compatible URL per Collective, Node, and model; path migration preserves the connection to the chosen Node, while any interrupted response surfaces directly to the Harness.
- **NAT traversal reality**: Field measurements (ProbeLab DCUtR) show ~82.9% direct traversal on port-restricted cone NATs and ~39.7% on symmetric NATs — stateless relay fallback is mandatory for residential/CGNAT reliability.
- **Household isolation**: Use local discovery on a dedicated endpoint with relays, public lookup, and port mapping disabled (verify zero WAN traffic via packet capture).
- **Fallback & concurrency**: Keep `rust-libp2p` as the TCP fallback (noting its default 120s / 128 KiB relay limits must be overridden for long SSE streams); test addressable URL count independently of active concurrent streams.
- **Phase 2 mobile admin**: Foreground-first via `iroh-ffi` (Swift/Kotlin bindings), notifying Rust on network handoffs and reconciling pending admin commands on resume.

**Full report**: [02-p2p-nat-and-inference-transport.md](../../../docs/research/02-p2p-nat-and-inference-transport.md) (branch `research/p2p-nat-and-inference-transport`).
