# Evaluate Rust P2P transport and NAT traversal for streaming inference and mobile admin

Type: research
Status: open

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
