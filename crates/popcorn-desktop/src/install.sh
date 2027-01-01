#!/bin/sh
set -eu
image=$1
pid=$2
app=$3
work=$(dirname "$image")
[ "$work" = "$(dirname "$0")" ] && [ "$image" = "$work/update.dmg" ] || exit 1
mount=$work/mount
stage=
attached=false
relaunch=false
cleanup() {
    status=$?
    trap - EXIT
    if $attached; then hdiutil detach -quiet "$mount" || return 1; fi
    if [ -n "$stage" ]; then
        if [ "$status" -ne 0 ] && [ -d "$stage/old.app" ]; then
            if [ -e "$app" ]; then mv "$app" "$stage/failed.app" || return 1; fi
            mv "$stage/old.app" "$app" || return 1
            if $relaunch; then open -n "$app" || true; fi
        fi
        rm -rf "$stage"
    fi
    rm -f "$image" "$0"
    rmdir "$mount" 2>/dev/null || true
    rmdir "$work"
    exit "$status"
}
trap cleanup EXIT
case "$app" in
    /Applications/*.app|"$HOME"/Applications/*.app) ;;
    *) echo "Move Popcorn to Applications before updating." >&2; exit 1 ;;
esac
stage=$(mktemp -d "$(dirname "$app")/.popcorn.XXXXXXXX")
mkdir "$mount"
hdiutil attach -readonly -nobrowse -quiet -mountpoint "$mount" "$image"
attached=true
ditto "$mount/Popcorn.app" "$stage/new.app"
test -x "$stage/new.app/Contents/MacOS/popcorn-desktop"
codesign --verify --deep --strict "$stage/new.app"
hdiutil detach -quiet "$mount"
attached=false
mv "$app" "$stage/old.app"
mv "$stage/new.app" "$app"
agent="$HOME/Library/LaunchAgents/ai.popcorn.node.plist"
if [ -f "$agent" ]; then
    domain="gui/$(id -u)"
    launchctl bootout "$domain" "$agent" || true
    for delay in 1 2 3; do
        launchctl bootstrap "$domain" "$agent" && break
        sleep "$delay"
    done
    launchctl kickstart -k "$domain/ai.popcorn.node"
fi
kill -TERM "$pid" || true
tries=0
while kill -0 "$pid" 2>/dev/null; do
    tries=$((tries+1))
    if [ "$tries" -gt 100 ]; then echo "Close Popcorn to finish updating." >&2; exit 1; fi
    sleep 0.1
done
relaunch=true
open -n "$app"
