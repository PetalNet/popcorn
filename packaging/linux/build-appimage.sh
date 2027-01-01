#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../build-common.sh"
source "$pkg/linux/stage.sh"
linux_arch
dir=$work/Popcorn.AppDir
stage_linux "$dir/usr"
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
