# Popcorn desktop releases

Run the examples from the repository root. Build each installer on its native OS.
Outputs land in `packaging/dist/`. Use a clean checkout at the release tag, pin
Rust and the native packaging tools in CI, and use the same numeric version
throughout. Run the checks before distributing any files.

```sh
bash packaging/release/validate-packaging.sh
```

The validator needs Bash and Python 3.9+. It parses the shell scripts, embedded
maintainer scripts and AppRun, checks both plists, WiX XML, the icon, unit and
desktop entry, and exercises the manifest generator. It also runs macOS
`plutil`, PowerShell's parser when `pwsh` is available, and
`desktop-file-validate` when installed. Run it on each build host. Follow up
with an actual install, log out and back in, check idle and fullscreen behavior,
then test upgrade and removal with a disposable account.

## Inputs and reproducibility

By default builders run `cargo build --locked --release` for the three binary
targets `popcorn-desktop`, `popcorn-node` and `popcorn`. Set `LLAMA_DIR` to a
directory prepared by `packaging/fetch-llama.sh` to bundle the pinned
`llama-server` binary and its shared libraries alongside the app. The workspace must
expose all three to Cargo. For separately built releases, set `BIN_DIR` to the
directory containing those exact filenames (with `.exe` on Windows). This skips
Cargo entirely. Use binaries built for the selected architecture and version.
The version argument labels packages and leaves Rust sources unchanged.

The Bash builders use private staging directories, fixed locale and timezone,
and a default `SOURCE_DATE_EPOCH` of 1704067200. Set it to the release commit
time for Linux builds. The Linux scripts normalize staged timestamps and the
Debian archive uses root ownership. Keep compiler flags, SDKs, linked libraries,
AppImage runtime and tooling fixed. Native filesystem IDs, MSI package codes,
signatures and notarization can vary between builds. Hash the exact files to be
published. The manifest is byte-stable for identical names, inputs and base URL.

## Why start the Node at graphical login?

The Node needs the signed-in desktop's input and window state to decide when
sharing would interrupt the owner. A system account can see different or
unavailable signals. Window closure should leave the Node running. Check that
only one autostart mechanism is active per account. Linux desktops need to
activate `graphical-session.target` and import their display and session bus
environment into the user manager. Wayland compositor support varies.

## macOS

Install Xcode command line tools and the Rust targets you plan to use. The
default is Apple Silicon. The universal build combines both slices with
`lipo`. For a prebuilt universal release each input must already have both
slices. The bundle declares macOS 12 and the iroh Household Bonjour service.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
packaging/macos/build-dmg.sh 0.1.0 arm64
packaging/macos/build-dmg.sh 0.1.0 x86_64
APPLE_SIGNING_IDENTITY='Developer ID Application: YOUR NAME (TEAMID)' \
NOTARY_PROFILE=popcorn-release packaging/macos/build-dmg.sh 0.1.0 universal
```

Local builds use ad hoc signatures. For distribution, install a Developer ID
Application certificate with its private key and configure a Keychain profile
with `xcrun notarytool store-credentials popcorn-release`. The script signs the
helpers and app with hardened runtime, creates and signs the DMG, waits for
notarization when a profile is supplied, staples the ticket and checks the image.
Verify the downloaded release with Gatekeeper on a second Mac.

Open `Popcorn-0.1.0-universal.dmg`, drag Popcorn into Applications, then launch
it there. Copying an app from a disk image does not register a LaunchAgent.
To enable the bundled Aqua agent for the current account, run once as that user.

```sh
mkdir -p "$HOME/Library/LaunchAgents"
agent="$HOME/Library/LaunchAgents/ai.popcorn.node.plist"
install -m 644 /Applications/Popcorn.app/Contents/Resources/ai.popcorn.node.plist "$agent"
launchctl bootstrap "gui/$(id -u)" "$agent"
launchctl print "gui/$(id -u)/ai.popcorn.node"
```

Before replacing or removing the app, run
`launchctl bootout "gui/$(id -u)/ai.popcorn.node"` and remove that account's
copied plist. Repeat registration after an upgrade. Keep the app at the exact
path in the plist. Allow local network discovery when prompted.

## Windows x64

Use PowerShell, the MSVC C++ build tools and Windows SDK, Rust's
`x86_64-pc-windows-msvc` target and WiX Toolset **v5** (`wix.exe` on PATH).

```powershell
rustup target add x86_64-pc-windows-msvc
dotnet tool install --global wix --version 5.0.2
wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2
./packaging/windows/build-zip.ps1 -Version 0.1.11
./packaging/windows/build-msi.ps1 -Version 0.1.11
msiexec.exe /i "packaging\dist\Popcorn-0.1.11-x64.msi"
```

The per-user MSI installs under `%LOCALAPPDATA%\Programs\Popcorn` and creates a
Start Menu shortcut. The quoted `PopcornNode` value in
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` launches the Node at the
next interactive logon. Session 0 services cannot observe the owner's desktop
through `GetLastInputInfo` and `SHQueryUserNotificationState`. Inspect the Run
value and the Node's session ID after login. The wizard offers a desktop shortcut and user PATH integration.
Open a new terminal to pick up PATH changes. Finish launches Popcorn unless
unchecked. Passive updates relaunch through the updater. Restart Manager
coordinates file use on upgrade and removal. Keep the UpgradeCode stable and increase the
three-part MSI version. Apply any Authenticode signing before generating digests.

## Debian and AppImage

Build on native x86_64 or aarch64 Linux with GNU coreutils. Use the oldest
supported distribution and test the result on a clean target. Set `DEBEMAIL`
to the real maintainer address for distribution. The default address is a
placeholder for test builds. Debian needs `dpkg-dev`, `dpkg-deb` with
`--root-owner-group`, and dependency metadata for the linked libraries.

```sh
export SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
packaging/linux/build-deb.sh 0.1.0
sudo apt install ./packaging/dist/popcorn_0.1.0_amd64.deb
systemctl --user daemon-reload
systemctl --user start popcorn-node.service
systemctl --user status popcorn-node.service
```

Use `arm64` for Debian on aarch64. The first install enables the unit globally
for graphical logins. Existing sessions can start it as shown. The package
scripts leave running sessions alone. Stop the unit in active sessions before
uninstalling with `sudo apt remove popcorn`. Removal disables global autostart.
To opt out for one account use `systemctl --user mask --now popcorn-node.service`.

For AppImage install `appimagetool` on PATH and provide FUSE support for
running the image. The image includes the three programs, desktop metadata,
icon and unit. Host graphics drivers and dynamically linked libraries must be
available. Check `ldd` on all three binaries on the target distribution.

```sh
packaging/linux/build-appimage.sh 0.1.0
mkdir -p "$HOME/Applications" "$HOME/.config/systemd/user"
install -m 755 packaging/dist/Popcorn-0.1.0-x86_64.AppImage "$HOME/Applications/Popcorn.AppImage"
# Extract the unit in a fresh directory. Its ExecStart uses the stable path above.
(
  cd "$(mktemp -d)" || exit 1
  "$HOME/Applications/Popcorn.AppImage" --appimage-extract usr/lib/systemd/user/popcorn-node.service &&
  install -m 644 squashfs-root/usr/lib/systemd/user/popcorn-node.service "$HOME/.config/systemd/user/"
)
systemctl --user daemon-reload
systemctl --user enable --now popcorn-node.service
"$HOME/Applications/Popcorn.AppImage"
```

Use `aarch64` for ARM. AppRun opens the desktop by default. Pass `--cli` for
the CLI or `--node` for the foreground Node. Keep the installed filename stable
across upgrades. Before removal run `systemctl --user disable --now popcorn-node.service`,
delete the copied user unit and image, then run `systemctl --user daemon-reload`.
Remove the user unit before switching to Debian so it cannot shadow the packaged one.

## Offline signing and static mirrors

1. Collect final signed and stapled installers under their generated names. Copy
   them to the isolated signing machine with a trusted generator and CLI. Use
   the immutable HTTPS directory from which clients will download these bytes.

   ```sh
   cd packaging/dist
   ../release/generate-manifest.sh 0.1.0 https://releases.example.org/v0.1.0 \
     Popcorn-0.1.0-universal.dmg Popcorn-0.1.0-x64.msi \
     popcorn_0.1.0_amd64.deb popcorn_0.1.0_arm64.deb > unsigned.json
   ```

2. Review the version, URLs, SHA-256 digests and sizes against the approved
   build outputs. The JSON follows `popcorn-pqc::ReleaseManifest` directly,
   with the positional form `[version, [[os, arch, url, sha256_hex, size_bytes], ...]]`.
   A universal DMG supplies both macOS targets. The signer accepts one artifact
   per OS and CPU. Generate a second feed with AppImages replacing the Debian
   files for those same CPUs.
3. On the offline machine, use `popcorn manifest sign --help` for the installed
   CLI's input, key and output options. Run `popcorn manifest sign` with
   `unsigned.json`, the offline ML-DSA-65 release key and a new signed output
   `manifest.json`. The CLI flags are pending in this checkout. The signer must
   use `SignedReleaseManifest::sign` with the release-manifest context.
   Verify the signed result against the public key pinned in the clients using
   `SignedReleaseManifest::verify`. Keep the private key off CI and mirrors.
4. Transfer only installers and the verified signed manifest to the publisher.
   Upload installers first, fetch and check the published bytes, then publish
   the signed manifest last on static mirrors such as GitHub Releases. Keep
   the previous release available. Changing any signed URL requires re-signing.
5. Check that update discovery is opt-in, validates the pinned signature,
   rejects downgrades, checks byte count and SHA-256, and asks for confirmation
   before installation. Test an unreachable mirror and a damaged download.
   Neither should interrupt local operation or require a central runtime service.
