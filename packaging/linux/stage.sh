#!/usr/bin/env bash
# Common /usr tree. Only the deb installs a unit in the host search path.
stage_linux() {
    local usr=$1
    stage_binaries "$usr/bin"
    install -Dm644 "$pkg/linux/popcorn.desktop" "$usr/share/applications/popcorn.desktop"
    install -Dm644 "$pkg/linux/popcorn.svg" "$usr/share/icons/hicolor/scalable/apps/popcorn.svg"
    install -Dm644 "$pkg/linux/popcorn-node.service" "$usr/lib/systemd/user/popcorn-node.service"
}
