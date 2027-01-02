#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../build-common.sh"
source "$pkg/linux/stage.sh"
linux_arch
dir=$work/Popcorn.AppDir
stage_linux "$dir/usr"
if [[ -n ${LLAMA_DIR:-} ]]; then
    [[ -f "$LLAMA_DIR/llama-server" ]] || { echo "Missing llama-server in $LLAMA_DIR" >&2; exit 2; }
    shopt -s nullglob
    cp -a "$LLAMA_DIR/llama-server" "$dir/usr/bin/"
    chmod 755 "$dir/usr/bin/llama-server"
    for lib in "$LLAMA_DIR"/lib*.so*; do
        cp -a "$lib" "$dir/usr/bin/"
    done
    shopt -u nullglob
    if [[ -f "$LLAMA_DIR/LICENSE-llama.cpp" ]]; then
        install -Dm644 "$LLAMA_DIR/LICENSE-llama.cpp" "$dir/usr/share/doc/popcorn/LICENSE-llama.cpp"
    fi
fi
cp "$pkg/linux/"popcorn.{desktop,svg} "$dir/"
ln -s popcorn.svg "$dir/.DirIcon"
cat > "$dir/AppRun" <<'RUN'
#!/bin/sh
set -eu
base=${APPDIR:-$(dirname "$(readlink -f "$0")")}
export PATH="$base/usr/bin:$PATH"
case ${1:-} in
    --node) shift; export POPCORN_SESSION_MODE=graphical; exec popcorn-node "$@" ;;
    --cli) shift; exec popcorn "$@" ;;
    *) exec popcorn-desktop "$@" ;;
esac
RUN
chmod 755 "$dir/AppRun"
# A transient FUSE mount cannot be the login command.
sed -i 's|^ExecStart=.*|ExecStart=%h/Applications/Popcorn.AppImage --node|' \
    "$dir/usr/lib/systemd/user/popcorn-node.service"
find "$dir" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
file=Popcorn-$version-$arch.AppImage
ARCH=$arch VERSION=$version appimagetool "$dir" "$work/$file"
chmod 755 "$work/$file"
mv -f "$work/$file" "$out/$file"
