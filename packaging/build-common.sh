#!/usr/bin/env bash
# Sourced by the native Bash builders. Keep intermediates on the output volume.
set -euo pipefail
umask 022
export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1704067200}"
pkg=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
version=${1:?Supply a release version (major.minor.patch)}
[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ && $SOURCE_DATE_EPOCH =~ ^[0-9]+$ ]] ||
    { echo "Invalid version or SOURCE_DATE_EPOCH" >&2; exit 2; }
out=$pkg/dist
mkdir -p "$out"
work=$(mktemp -d "$pkg/work.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
programs=(popcorn-desktop popcorn-node popcorn)

stage_binaries() {
    local dest=$1 target=${2:-} src=${BIN_DIR:-} name
    local args=(--bin popcorn-desktop --bin popcorn-node --bin popcorn)
    if [[ -z $src ]]; then
        src=$pkg/target
        if [[ -n $target ]]; then
            args+=(--target "$target")
            src=$src/$target
        fi
        cargo build --locked --release --manifest-path "$pkg/../Cargo.toml" \
            --target-dir "$pkg/target" "${args[@]}"
        src=$src/release
    fi
    mkdir -p "$dest"
    for name in "${programs[@]}"; do
        install -m 755 "$src/$name" "$dest/$name"
    done
}

linux_arch() {
    case $(uname -m) in
        x86_64) arch=x86_64; debarch=amd64 ;;
        aarch64|arm64) arch=aarch64; debarch=arm64 ;;
        *) echo 'Unsupported Linux CPU' >&2; exit 2 ;;
    esac
}
