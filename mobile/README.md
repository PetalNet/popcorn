# Popcorn mobile

This Flutter companion administers Nodes. It never serves inference. Startup loads flutter_rust_bridge 2.13.0 and opens the native session. Device startup fails closed if either native loading or hardware protection is unavailable. The headless Flutter test runner can display **Preview Mode** when the library is absent. Preview tickets work once within their issuing preview instance.

## Development

From the workspace root, run these commands.

```sh
cargo build -p popcorn-mobile-ffi
cargo test -p popcorn-mobile-ffi
cargo clippy -p popcorn-mobile-ffi --all-targets -- -D warnings
cd mobile
flutter pub get
flutter test
flutter analyze
```

The debug host library enables the native integration test on macOS and Linux. To regenerate bindings after API changes, use flutter_rust_bridge_codegen 2.13.0 and cargo-expand, then run `flutter_rust_bridge_codegen generate` from this directory.

Android builds use cargo-ndk and the Rust targets corresponding to Flutter's target ABIs. Install the NDK selected by Flutter. The Gradle JNI merge builds the shared library. A physical Android device with StrongBox and enrolled strong biometrics is required for protected operations. iOS builds run `tool/build-ios.sh` from the Runner build phase and force-load the static archive. Install the aarch64-apple-ios Rust target and use a Secure Enclave device. Simulator builds need the appropriate simulator Rust target.

## Key handling and sync

StrongBox HMAC or Secure Enclave ECIES protects the device secret. The private hardware key stays on the device. Derived secrets pass through platform channels to Rust, which performs ML-DSA signing in software. Promotion checks the recovery phrase against the delegated Member and seals it in an encrypted keyfile. A separate biometric-protected secret unlocks that file for each privileged operation. Never put recovery phrases, QR contents, secrets or webhook URLs into logs.

Invite Ticket redemption performs the bootstrap claim and then verifies a separate admission transition and lease. It grants no phone delegation. A promoted device derives its Collective identity from the recovery secret. Otherwise the new identity is tied to the biometric key on that device. Losing that key can lose access to the membership. Admission evidence is stored separately from the current administration session.

Foreground refresh polls on a five-second timer. Android JobScheduler requests unmetered background refresh while the Flutter engine is alive. iOS uses BGAppRefreshTask on inexpensive networks when protected data is available. Network callbacks notify Iroh on handoff. The LRU budget covers cached response payloads across Nodes and periods. The authenticated session file stores authority records, the encrypted keyfile and signed pending intents separately.

## Peer interoperability

The current Node accepts canonical CBOR packets with a big-endian four-byte length prefix after mutual authentication. The companion uses the Node's Admin and Intent variants, expects JSON string replies and only marks mutations applied on a positive acknowledgement. The receiver must verify each signed intent and consume its nonce once. The local sender also expires it after 900 seconds.

The following extensions still require matching desktop or Node support.

- After verified MobileAdminRemote bootstrap, the issuer must send the canonical CBOR Grant from `../crates/popcorn-mobile-ffi/src/transport.rs` on a new bidirectional stream and finish its sending side. The phone checks the root signature, endpoint, joining public key, Member, scope, validity, revocations and roster lease. The existing bootstrap receipt alone cannot authorize a phone.
- The current Node serves seven days of usage. A peer can provide period-specific usage objects keyed by `7d`, `30d` and `90d`. Missing periods appear unavailable. The companion requests Collective visibility only when every home Node is unreachable. Shared AdminRemote authentication currently restricts peers to the same Member.
- Webhook, profile, quota, outgoing model requests and signed governance submissions need corresponding Node handlers. These extensions expect an affirmative CBOR boolean. The stock Node rejects unsupported operations. Issuing a usable ticket also requires an active bootstrap issuer to register and serve it.

Localhost tests exercise the protocol with a test issuer and worker. Physical-device provisioning, biometric enrollment changes, background scheduling and deployment against a complete desktop issuer require separate device tests.

The Public Sans and JetBrains Mono licenses are included next to their font files in `assets/`.
