#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../build-common.sh"
arch=${2:-arm64}
export MACOSX_DEPLOYMENT_TARGET=12.0
if [[ -n ${NOTARY_PROFILE:-} && -z ${APPLE_SIGNING_IDENTITY:-} ]]; then
    echo 'Notarization requires APPLE_SIGNING_IDENTITY' >&2
    exit 2
fi
app=$work/image/Popcorn.app
bin=$app/Contents/MacOS
case $arch in
    arm64) stage_binaries "$bin" aarch64-apple-darwin ;;
    x86_64) stage_binaries "$bin" x86_64-apple-darwin ;;
    universal)
        if [[ -n ${BIN_DIR:-} ]]; then
            stage_binaries "$bin"
        else
            stage_binaries "$work/arm" aarch64-apple-darwin
            stage_binaries "$work/intel" x86_64-apple-darwin
            mkdir -p "$bin"
            for name in "${programs[@]}"; do
                lipo -create "$work/arm/$name" "$work/intel/$name" -output "$bin/$name"
            done
        fi ;;
    *) echo 'Expected arm64, x86_64 or universal' >&2; exit 2 ;;
esac
for name in "${programs[@]}"; do
    if [[ $arch == universal ]]; then
        lipo "$bin/$name" -verify_arch arm64 x86_64
    else
        lipo "$bin/$name" -verify_arch "$arch"
    fi
done
info=$app/Contents/Info.plist
cp "$pkg/macos/Info.plist" "$info"
for key in CFBundleVersion CFBundleShortVersionString; do
    plutil -replace "$key" -string "$version" "$info"
done
mkdir -p "$app/Contents/Resources"
cp "$pkg/macos/ai.popcorn.node.plist" "$app/Contents/Resources/"
cp "$pkg/macos/Popcorn.icns" "$app/Contents/Resources/"
if [[ -n ${LLAMA_DIR:-} ]]; then
    [[ -f "$LLAMA_DIR/llama-server" ]] || { echo "Missing llama-server in $LLAMA_DIR" >&2; exit 2; }
    shopt -s nullglob
    cp -a "$LLAMA_DIR/llama-server" "$bin/"
    chmod 755 "$bin/llama-server"
    for lib in "$LLAMA_DIR"/lib*.dylib; do
        cp -a "$lib" "$bin/"
    done
    shopt -u nullglob
    if [[ -f "$LLAMA_DIR/LICENSE-llama.cpp" ]]; then
        cp -f "$LLAMA_DIR/LICENSE-llama.cpp" "$app/Contents/Resources/"
    fi
fi
ln -s /Applications "$work/image/Applications"
# Sign nested libraries and executables first. An ad hoc signature supports local arm64 builds.
sign=(--force --sign "${APPLE_SIGNING_IDENTITY:--}")
if [[ -n ${APPLE_SIGNING_IDENTITY:-} ]]; then
    sign+=(--timestamp --options runtime)
fi
shopt -s nullglob
for lib in "$bin"/lib*.dylib; do
    if [[ ! -L "$lib" ]]; then
        codesign "${sign[@]}" "$lib"
    fi
done
shopt -u nullglob
if [[ -f "$bin/llama-server" ]]; then
    codesign "${sign[@]}" "$bin/llama-server"
fi
codesign "${sign[@]}" "$bin/popcorn-node"
codesign "${sign[@]}" "$bin/popcorn"
codesign "${sign[@]}" "$app"
codesign --verify --deep --strict "$app"
file=Popcorn-$version-$arch.dmg
hdiutil create -fs HFS+ -format UDZO -volname Popcorn -srcfolder "$work/image" "$work/$file"
if [[ -n ${APPLE_SIGNING_IDENTITY:-} ]]; then
    codesign --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$work/$file"
fi
if [[ -n ${NOTARY_PROFILE:-} ]]; then
    xcrun notarytool submit "$work/$file" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$work/$file"
    xcrun stapler validate "$work/$file"
fi
hdiutil verify "$work/$file"
mv -f "$work/$file" "$out/$file"
