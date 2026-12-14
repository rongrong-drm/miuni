#!/bin/sh
# Build a .deb with ar/tar only, for systems without dpkg-deb.
# Usage: packaging/build-deb.sh [output-dir]
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=${1:-"$root/dist"}
binary="$root/target/release/miuni-settings"
resources="$root/apps/miuni-settings/resources"
version=${MIUNI_VERSION:-0.1.0}

if [ ! -x "$binary" ]; then
    echo "build the binary first: cargo build --release -p miuni-settings" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64) arch=amd64 ;;
    aarch64|arm64) arch=arm64 ;;
    *) arch=$(uname -m) ;;
esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT INT TERM
mkdir -p "$stage/DEBIAN" "$stage/usr/bin" \
    "$stage/usr/share/applications" "$stage/usr/share/metainfo" \
    "$stage/usr/share/icons/hicolor/scalable/apps" \
    "$stage/usr/share/icons/hicolor/scalable/actions"

install -m755 "$binary" "$stage/usr/bin/miuni-settings"
install -m644 "$resources/io.github.miuni.Settings.desktop" "$stage/usr/share/applications/"
install -m644 "$resources/io.github.miuni.Settings.metainfo.xml" "$stage/usr/share/metainfo/"
install -m644 "$resources/icons/scalable/apps/io.github.miuni.Settings.svg" \
    "$stage/usr/share/icons/hicolor/scalable/apps/"
install -m644 "$resources/icons/scalable/actions/io.github.miuni.Settings-symbolic.svg" \
    "$stage/usr/share/icons/hicolor/scalable/actions/"

size=$(du -sk "$stage/usr" | cut -f1)
cat > "$stage/DEBIAN/control" <<EOF
Package: miuni-settings
Version: $version
Architecture: $arch
Maintainer: Miuni contributors
Installed-Size: $size
Depends: libgtk-4-1, libadwaita-1-0, libglib2.0-0
Section: utils
Priority: optional
Homepage: https://github.com/rongrong-drm/miuni
Description: Miuni input method settings
 GTK4 + libadwaita settings window for the Miuni input method.
 Wayland only; no X11 or XWayland fallback.
EOF

(cd "$stage" && find usr -type f -exec md5sum {} + | sort -k2 > DEBIAN/md5sums)
mkdir -p "$out"
output="$out/miuni-settings_${version}_${arch}.deb"
(
    cd "$stage"
    tar --owner=0 --group=0 -czf control.tar.gz DEBIAN
    tar --owner=0 --group=0 -czf data.tar.gz usr
    echo "2.0" > debian-binary
    ar rcs "$output" debian-binary control.tar.gz data.tar.gz
)
echo "$output"
