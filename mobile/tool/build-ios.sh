#!/bin/sh
set -eu
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
cd "$SRCROOT/../.."
libs=""
for arch in $ARCHS; do
    case "$PLATFORM_NAME-$arch" in
        iphoneos-arm64) target=aarch64-apple-ios ;;
        iphonesimulator-arm64) target=aarch64-apple-ios-sim ;;
        iphonesimulator-x86_64) target=x86_64-apple-ios ;;
        *) echo "Unsupported iOS architecture $PLATFORM_NAME-$arch" >&2; exit 1 ;;
    esac
    cargo build --locked -p popcorn-mobile-ffi --target "$target" --release
    libs="$libs $target"
done
set --
for triple in $libs; do
    set -- "$@" "${CARGO_TARGET_DIR:-target}/$triple/release/libpopcorn_mobile_ffi.a"
done
xcrun lipo -create "$@" -output "$BUILT_PRODUCTS_DIR/libpopcorn_mobile_ffi.a"
