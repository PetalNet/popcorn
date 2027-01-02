#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/../build-common.sh"
source "$pkg/linux/stage.sh"
linux_arch
root=$work/root
stage_linux "$root/usr"
extra_depends=""
recommends=""
if [[ -n ${LLAMA_DIR:-} ]]; then
    [[ -f "$LLAMA_DIR/llama-server" ]] || { echo "Missing llama-server in $LLAMA_DIR" >&2; exit 2; }
    mkdir -p "$root/usr/lib/popcorn"
    shopt -s nullglob
    cp -a "$LLAMA_DIR/llama-server" "$root/usr/lib/popcorn/"
    chmod 755 "$root/usr/lib/popcorn/llama-server"
    for lib in "$LLAMA_DIR"/lib*.so*; do
        cp -a "$lib" "$root/usr/lib/popcorn/"
    done
    shopt -u nullglob
    if [[ -f "$LLAMA_DIR/LICENSE-llama.cpp" ]]; then
        install -Dm644 "$LLAMA_DIR/LICENSE-llama.cpp" "$root/usr/share/doc/popcorn/LICENSE-llama.cpp"
    fi
    extra_depends=", libgomp1, libssl3t64 | libssl3"
    recommends="Recommends: libvulkan1"
fi
mkdir "$root/DEBIAN"
# Resolve actual ELF dependencies using the build host's Debian metadata.
mkdir "$work/debian"
cat > "$work/debian/control" <<EOF_CONTROL
Source: popcorn
Section: utils
Priority: optional
Maintainer: Popcorn Contributors <${DEBEMAIL:-releases@petalcat.dev}>
Standards-Version: 4.6.2

Package: popcorn
Architecture: any
Description: Popcorn desktop, CLI and inference Node
EOF_CONTROL
deps=$(cd "$work" && dpkg-shlibdeps -O -eroot/usr/bin/popcorn -eroot/usr/bin/popcorn-node -eroot/usr/bin/popcorn-desktop)
[[ $deps == shlibs:Depends=* ]] || { echo 'Missing dependency metadata' >&2; exit 1; }
libs=${deps#shlibs:Depends=}
cat > "$root/DEBIAN/control" <<EOF_CONTROL
Package: popcorn
Version: $version
Section: utils
Priority: optional
Architecture: $debarch
Maintainer: Popcorn Contributors <${DEBEMAIL:-releases@petalcat.dev}>
Depends: systemd${extra_depends}${libs:+, $libs}
${recommends:+$recommends
}Description: Popcorn desktop, CLI and inference Node
 Share local inference compute with invite-only Collectives.
EOF_CONTROL
cat > "$root/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ] && [ -z "${2:-}" ]; then
    systemctl --global enable popcorn-node.service
fi
POST
cat > "$root/DEBIAN/prerm" <<'PRE'
#!/bin/sh
set -e
if [ "$1" = remove ] || [ "$1" = deconfigure ]; then
    systemctl --global disable popcorn-node.service
fi
PRE
chmod 755 "$root/DEBIAN/"{postinst,prerm}
find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
file=popcorn_${version}_$debarch.deb
dpkg-deb --root-owner-group -Zxz --build "$root" "$work/$file"
mv -f "$work/$file" "$out/$file"
