#!/usr/bin/env bash
# Download and extract the pinned llama-server runtime and its shared libraries.
set -euo pipefail

if (( $# < 2 || $# > 3 )); then
    echo "Usage: $0 <macos-arm64|linux-x64|linux-arm64|windows-x64> <dest-dir> [tag]" >&2
    exit 2
fi

platform=$1
dest=$2
tag=${3:-${LLAMA_CPP_TAG:-b13895}}

case $platform in
    macos-arm64) asset="llama-${tag}-bin-macos-arm64.tar.gz" ;;
    linux-x64) asset="llama-${tag}-bin-ubuntu-vulkan-x64.tar.gz" ;;
    linux-arm64) asset="llama-${tag}-bin-ubuntu-vulkan-arm64.tar.gz" ;;
    windows-x64) asset="llama-${tag}-bin-win-vulkan-x64.zip" ;;
    *)
        echo "Unsupported platform: $platform" >&2
        exit 2
        ;;
esac

url="https://github.com/ggml-org/llama.cpp/releases/download/${tag}/${asset}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL --retry 3 --retry-delay 2 -o "$work/$asset" "$url"
mkdir -p "$work/unpacked" "$dest"

if [[ $asset == *.tar.gz ]]; then
    tar -xzf "$work/$asset" -C "$work/unpacked"
else
    if command -v unzip >/dev/null 2>&1; then
        unzip -q "$work/$asset" -d "$work/unpacked"
    else
        python3 -m zipfile -e "$work/$asset" "$work/unpacked"
    fi
fi

src=$(find "$work/unpacked" -maxdepth 3 \( -name llama-server -o -name llama-server.exe \) -print -quit)
[[ -n $src ]] || { echo "llama-server not found in $asset" >&2; exit 1; }
root=$(dirname "$src")

copy_matches() {
    local pattern f
    shopt -s nullglob
    for pattern in "$@"; do
        for f in "$root"/$pattern; do
            cp -a "$f" "$dest/"
        done
    done
    shopt -u nullglob
}

case $platform in
    macos-arm64)
        copy_matches \
            'llama-server' \
            'libggml*.dylib' \
            'libllama.dylib' \
            'libllama.*.dylib' \
            'libllama-common*.dylib' \
            'libllama-server-impl*.dylib' \
            'libmtmd*.dylib'
        ;;
    linux-x64|linux-arm64)
        copy_matches \
            'llama-server' \
            'libggml*.so*' \
            'libllama.so*' \
            'libllama-common.so*' \
            'libllama-server-impl.so*' \
            'libmtmd.so*'
        ;;
    windows-x64)
        copy_matches \
            'llama-server.exe' \
            'ggml*.dll' \
            'llama.dll' \
            'llama-common.dll' \
            'llama-server-impl.dll' \
            'mtmd.dll' \
            'libomp*.dll'
        ;;
esac

if [[ -f "$root/LICENSE" ]]; then
    cp -f "$root/LICENSE" "$dest/LICENSE-llama.cpp"
fi

test -f "$dest/llama-server" -o -f "$dest/llama-server.exe"
echo "Staged llama.cpp $tag ($platform) into $dest"
