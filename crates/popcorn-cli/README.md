# popcorn

Build with `cargo build -p popcorn-cli`. The binary is `popcorn`. Use
`popcorn <command> --help` for the command-specific flags.

## First launch

```sh
popcorn init --non-interactive --name Ana --node-alias desk \
  --sharing-profile auto --quota-gb 20 --collective-name Home
```

For a new Member, **stdout contains the 24 recovery words once**. Keep that
output private and out of CI logs. Hardware and fit summaries go to stderr.
The default data directory is the platform's local data directory under
`popcorn`. Override it with `--data-dir` or `POPCORN_DATA_DIR`.

Set `POPCORN_KEYFILE_PASSWORD` for both the CLI and daemon to use a separate
password. Otherwise onboarding generates a random password in `keystore.key`
beside `identity.enc`. Both files use mode 0600 on Unix. Anyone with access
to both can decrypt the identity. Keep backups of the recovery words separate.

Offline creation pins the signed genesis and profile in the Collective store.
`onboarding.json` records the alias, backend, profile, quota and recommendations.
The CLI does not start the daemon. A running Node with an existing identity
handles Collective creation over HTTP. QR enrollment requires a running Node.
The current Node accepts Invite Tickets only. Worker pairing also needs
support for Worker Pairing QR codes on the Node's join endpoint.
Pass 146 binary bytes or an unpadded base64url token through stdin or a file.

```sh
popcorn init --non-interactive --pair-file worker.qr --node-alias laptop
popcorn init --non-interactive --join-qr-stdin --name Ana < invite.qr
popcorn collective join --file invite.qr
```

Use `--quiet-hours` with a JSON schedule. Days start at Monday (0) and
times use minutes after midnight. For example, the following window runs
from Monday at 22:00 through Tuesday at 07:00.

```sh
popcorn control quiet-hours --schedule '{"windows":[{"day_of_week":0,"start_minute":1320,"end_minute":420}]}'
```

## Harnesses and SDKs

Online commands use `http://127.0.0.1:7410` by default. Set `--node-url` to
change the port. The CLI reads `POPCORN_LOCAL_TOKEN` first and falls back
to `local_token` in the data directory. OpenCode exports reference that file
so the desktop app can read the token directly. To register MCP during setup, pass
`--link-harnesses` or opt in at the interactive prompt.

```sh
popcorn availability --horizon-s 900 --json
popcorn endpoint --id a7 --json
popcorn chat --endpoint a7 --stdin --stream --max-tokens 128 --json < question.txt
popcorn opencode export --merge-config "$HOME/.config/opencode/opencode.json"
popcorn mcp
```

Each OpenCode provider maps to one binding. If aliases collide, each
provider ID includes its binding ID. Merging refreshes providers pointing to Popcorn
endpoints on the configured or default port, refuses other key collisions,
and backs up the original JSON before replacement. SDK consumers should
set `max_retries=0`. Treat `status=interrupted` as incomplete and make a
new explicit decision before submitting another request.

## Release signing

Use a dedicated release seed file containing 32 raw bytes or 64 hex digits.
The unsigned input uses the positional JSON encoding from `popcorn-pqc`.

```json
["1.0.0", [["linux", "x86_64", "https://example.org/popcorn",
"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", 12345]]]
```

```sh
popcorn manifest sign --in unsigned.json --key release.seed --out signed.json
popcorn manifest verify --in signed.json --pubkey "$PINNED_RELEASE_PUBLIC_KEY"
```

Signing prints the public key in hex. Verify with an independently trusted
public key.
