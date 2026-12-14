#!/usr/bin/env bash
# Build every distribution package for Miuni from already-built release
# binaries: .deb, .rpm, .pkg.tar.zst, .apk and .AppImage.
#
#   packaging/build-packages.sh --arch x86_64 --bindir target/release
#   packaging/build-packages.sh --arch aarch64 \
#       --bindir target/aarch64-unknown-linux-gnu/release
#
# Options:
#   --arch    x86_64 (default) or aarch64
#   --bindir  directory holding the release binaries
#   --only    comma list of deb,rpm,pkg,apk,appimage (default: all)
#   --out     output directory (default: <repo>/dist)
#   --minimal package only miuni-daemon / miuni-dict / miuni-probe
#             (always on for aarch64, and required for the musl .apk builds)
#   --untested  mark this build as untested (aarch64 default)
#
# The aarch64 build never contains miuni-settings: cross building GTK4 /
# libadwaita is out of scope, so the ARM64 packages ship the daemon and the
# command line tools only.
#
# The .apk must be built from a *musl* bindir (statically linked), because
# Alpine has no glibc:
#   packaging/build-packages.sh --arch x86_64 --minimal \
#     --bindir target/x86_64-unknown-linux-musl/release --only apk
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
dist="$root/dist"
arch=x86_64
bindir=""
only=""
untested=""
minimal=""

while [ $# -gt 0 ]; do
    case "$1" in
        --arch) arch=$2; shift 2 ;;
        --bindir) bindir=$2; shift 2 ;;
        --only) only=$2; shift 2 ;;
        --out) dist=$2; shift 2 ;;
        --minimal) minimal=1; shift ;;
        --untested) untested=1; shift ;;
        -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

case "$arch" in
    x86_64)
        triple=x86_64-unknown-linux-gnu
        deb_arch=amd64
        rpm_arch=x86_64
        pkg_arch=x86_64
        apk_arch=x86_64
        appimage_arch=x86_64
        ;;
    aarch64|arm64)
        arch=aarch64
        triple=aarch64-unknown-linux-gnu
        deb_arch=arm64
        rpm_arch=aarch64
        pkg_arch=aarch64
        apk_arch=aarch64
        appimage_arch=aarch64
        untested=1
        ;;
    *) echo "unsupported arch: $arch" >&2; exit 2 ;;
esac

bindir=${bindir:-"$root/target/$triple/release"}
[ -d "$bindir" ] || bindir="$root/target/release"

# --- version -----------------------------------------------------------------
# Debian / Arch accept "0.1.0-beta.1", rpm needs "~" instead of "-", Alpine
# conventionally uses "_". Everything else is plain text, so keep them equal.
base_version=${MIUNI_VERSION:-0.1.0}
pre=${MIUNI_PRERELEASE:-beta.2}
deb_version="${base_version}~${pre}"
rpm_version="${base_version}~${pre}"
pkg_version="${base_version}"        # + pkgrel below
pkgrel="${pre}"
apk_version="${base_version}_${pre//./}"
plain_version="${base_version}-${pre}"

repo_url=${MIUNI_URL:-https://github.com/rongrong-drm/miuni}

# --- binaries ----------------------------------------------------------------
binaries=(miuni-daemon miuni-dict miuni-probe)
if [ "$arch" = x86_64 ] && [ -z "$minimal" ]; then
    binaries=(miuni-daemon miuni-settings miuni-dict miuni-probe)
fi

for b in "${binaries[@]}"; do
    if [ ! -x "$bindir/$b" ]; then
        echo "missing binary: $bindir/$b" >&2
        echo "build it first: cargo build --release -p ..." >&2
        exit 1
    fi
done

# --- descriptions ------------------------------------------------------------
summary_en="Miuni input method (Wayland / niri only, early prototype)"
summary_zh="Miuni 输入法（仅支持 Wayland / niri，初期原型）"
summary_ja="Miuni 入力メソッド（Wayland / niri のみ、初期プロトタイプ）"

desc_en="Miuni is an early prototype of a multi-language input method (Chinese,
Japanese, English) that runs on Wayland without IBus, Fcitx or Rime. It exists
to demonstrate modular mixed input: several language modules and dictionaries
compete inside one preedit. It targets niri only and does not support X11 or
XWayland.
.
THIS IS AN EARLY TEST BUILD. Most workflows are still rough, it is almost
unusable as a daily input method, and it is NOT recommended for everyday use."
desc_zh="Miuni 是一个不依赖 IBus / Fcitx / Rime 的 Wayland 多语言输入法
初期原型（中文、日文、英文），目标合成器仅为 niri，不支持 X11 与 XWayland。
.
本项目重在展示模块化混合输入的理念：多种语言模块与词典在同一段 preedit 内
竞争、联合分词。当前仍是初期测试版，绝大多数使用流程都很粗糙，几乎不可用，
不建议作为日常输入法。"
desc_ja="Miuni は IBus / Fcitx / Rime に依存しない Wayland 向け多言語入力
メソッド（中国語・日本語・英語）の初期プロトタイプです。複数の言語モジュールと
辞書を同じ preedit 内で競合・統合分かち書きさせる「モジュール式混合入力」の
考え方を示すことを目的としています。対象は niri のみで、X11 と XWayland には
対応しません。
.
これは初期テスト版です。ほとんどの操作はまだ粗く、日常の入力メソッドとしては
ほぼ使えません。常用目的には推奨しません。"

# ARM64 is explicitly flagged: nobody has run it on real hardware yet.
if [ -n "$untested" ]; then
    desc_en="$desc_en
.
WARNING: this aarch64 build has NOT been tested on real hardware."
    desc_zh="$desc_zh
.
警告：此 aarch64 构建未经真机测试。"
    desc_ja="$desc_ja
.
警告：この aarch64 ビルドは実機でのテストが行われていません。"
fi

depends_common="libxkbcommon0"
if [ "$arch" = x86_64 ] && [ -z "$minimal" ]; then
    depends_common="libxkbcommon0, libgtk-4-1, libadwaita-1-0, libglib2.0-0"
fi

# The .apk is a static musl build: no shared library dependencies at all, but
# xkbcommon still needs the keyboard layout data at runtime.
apk_depends="xkeyboard-config"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

# --- staging tree ------------------------------------------------------------
stage="$work/stage"
stage_tree() {
    rm -rf "$stage"
    mkdir -p "$stage/usr/bin" \
        "$stage/usr/share/doc/miuni" \
        "$stage/usr/share/miuni" \
        "$stage/usr/share/icons/hicolor/scalable/apps" \
        "$stage/usr/share/icons/hicolor/scalable/actions"

    local b
    for b in "${binaries[@]}"; do
        install -m755 "$bindir/$b" "$stage/usr/bin/$b"
    done

    if printf '%s\n' "${binaries[@]}" | grep -qx miuni-settings; then
        mkdir -p "$stage/usr/share/applications" "$stage/usr/share/metainfo"
        install -m644 "$root/apps/miuni-settings/resources/io.github.miuni.Settings.desktop" \
            "$stage/usr/share/applications/io.github.miuni.Settings.desktop"
        install -m644 "$root/apps/miuni-settings/resources/io.github.miuni.Settings.metainfo.xml" \
            "$stage/usr/share/metainfo/io.github.miuni.Settings.metainfo.xml"
        install -m644 \
            "$root/apps/miuni-settings/resources/icons/scalable/apps/io.github.miuni.Settings.svg" \
            "$stage/usr/share/icons/hicolor/scalable/apps/"
        install -m644 \
            "$root/apps/miuni-settings/resources/icons/scalable/actions/io.github.miuni.Settings-symbolic.svg" \
            "$stage/usr/share/icons/hicolor/scalable/actions/"
    fi

    install -m644 "$root/config.example.toml" "$stage/usr/share/miuni/config.example.toml"
    for f in README.md README.en.md README.ja.md LICENSE LICENSE-MIT LICENSE-APACHE; do
        if [ -f "$root/$f" ]; then
            install -m644 "$root/$f" "$stage/usr/share/doc/miuni/"
        fi
    done
    install -m644 "$root/data/README.md" "$stage/usr/share/doc/miuni/DATA.md"
    cp -r "$root/data/licenses" "$stage/usr/share/doc/miuni/licenses"
    cp -r "$root/data/upstream" "$stage/usr/share/doc/miuni/upstream"
    install -m755 "$root/tools/build_bundled_dicts.sh" \
        "$stage/usr/share/doc/miuni/build_bundled_dicts.sh"
    cp "$root/data/fonts/README.md" "$stage/usr/share/doc/miuni/fonts-README.md"

    {
        echo "Miuni ${plain_version} - ${arch}"
        echo
        if [ -n "$untested" ]; then
            echo "*** UNTESTED BUILD / 未经测试 / 未テスト ***"
            echo
            echo "This aarch64 package has NOT been tested on real hardware."
            echo "この aarch64 パッケージは実機でのテストが行われていません。"
            echo "此 aarch64 打包未经真机测试。"
            echo
        fi
        echo "Wayland and niri only: no X11, no XWayland, no IBus/Fcitx."
        echo "Wayland と niri のみ対応: X11 / XWayland / IBus / Fcitx は非対応。"
        echo "仅支持 Wayland 与 niri：不支持 X11、XWayland、IBus、Fcitx。"
        echo
        echo "EARLY PROTOTYPE / 初期プロトタイプ / 初期测试版"
        echo
        echo "Miuni exists to demonstrate modular mixed Chinese/Japanese/English"
        echo "input inside one preedit. Most workflows are still rough: it is almost"
        echo "unusable as a daily input method and is NOT recommended for everyday use."
        echo
        echo "Miuni 重在展示中/日/英在同一段 preedit 内的模块化混合输入理念。"
        echo "绝大多数流程仍很粗糙，几乎不可用，不建议作为日常输入法。"
        echo
        echo "Miuni は中/日/英を同じ preedit 内で混合するモジュール式入力の考え方を"
        echo "示すためのものです。ほとんどの操作は未完成で、日常用途には推奨しません。"
    } > "$stage/usr/share/doc/miuni/STATUS.txt"

    if [ -n "$untested" ]; then
        install -m644 "$root/packaging/UNTESTED-ARM64.txt" \
            "$stage/usr/share/doc/miuni/UNTESTED-ARM64.txt"
    fi

    (cd "$stage" && find usr -type f -exec wc -c {} + | awk '{s+=$1} END {print s}')
}

installed_size_kb() {
    du -sk "$stage/usr" | cut -f1
}

file_count_size() {
    # bytes of all staged files
    (cd "$stage" && find usr -type f -exec wc -c {} + | awk '{s+=$1} END {print s+0}')
}

sha256() { sha256sum "$1" | cut -d' ' -f1; }

# --- .deb --------------------------------------------------------------------
build_deb() {
    local out="$dist/miuni_${deb_version}_${deb_arch}.deb"
    local ctl="$work/deb"
    rm -rf "$ctl"
    mkdir -p "$ctl/DEBIAN"
    cp -a "$stage/." "$ctl/"

    local size
    size=$(installed_size_kb)
    {
        echo "Package: miuni"
        echo "Version: $deb_version"
        echo "Architecture: $deb_arch"
        echo "Maintainer: Miuni contributors <miuni@users.noreply.github.com>"
        echo "Installed-Size: $size"
        echo "Depends: $depends_common"
        echo "Section: utils"
        echo "Priority: optional"
        echo "Homepage: $repo_url"
        echo "Description: $summary_en"
        printf '%s\n' "$desc_en" | sed -e 's/^$/ ./; s/^/ /'
        echo " ."
        printf '%s\n' "$desc_zh" | sed -e 's/^$/ ./; s/^/ /'
        echo " ."
        printf '%s\n' "$desc_ja" | sed -e 's/^$/ ./; s/^/ /'
    } > "$ctl/DEBIAN/control"

    (cd "$ctl" && find usr -type f -exec md5sum {} + | sort -k2 > DEBIAN/md5sums)
    # dpkg expects `control` (and friends) at the root of control.tar.*,
    # and `./usr/...` entries in data.tar.*.
    (cd "$ctl/DEBIAN" && tar --owner=0 --group=0 --sort=name -czf "$work/control.tar.gz" \
        --transform 's,^,./,' control md5sums)
    (cd "$ctl" && tar --owner=0 --group=0 --sort=name --transform 's,^,./,' \
        -czf "$work/data.tar.gz" usr)
    echo "2.0" > "$work/debian-binary"
    rm -f "$out"
    ar rcs "$out" "$work/debian-binary" "$work/control.tar.gz" "$work/data.tar.gz"
    echo "  deb   -> $out"
}

# --- .rpm --------------------------------------------------------------------
build_rpm() {
    local spec="$root/packaging/miuni.spec"
    local top="$work/rpmbuild"
    mkdir -p "$top"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}

    local untested_flag=0
    [ -n "$untested" ] && untested_flag=1

    rpmbuild -bb --target "$rpm_arch" \
        --define "_topdir $top" \
        --define "miuni_arch $rpm_arch" \
        --define "miuni_version $rpm_version" \
        --define "miuni_stage $stage" \
        --define "miuni_url $repo_url" \
        --define "miuni_untested $untested_flag" \
        --define "miuni_bindir_list ${binaries[*]}" \
        "$spec" > "$work/rpmbuild.log" 2>&1 || {
            cat "$work/rpmbuild.log" >&2
            return 1
        }
    local rpm_file
    rpm_file=$(find "$top/RPMS" -name '*.rpm' | head -1)
    [ -n "$rpm_file" ] || { echo "rpmbuild produced no package" >&2; cat "$work/rpmbuild.log" >&2; return 1; }
    cp "$rpm_file" "$dist/miuni-${rpm_version}-1.${rpm_arch}.rpm"
    echo "  rpm   -> $dist/miuni-${rpm_version}-1.${rpm_arch}.rpm"
}

# --- .pkg.tar.zst (Arch) -----------------------------------------------------
build_pkg() {
    local out="$dist/miuni-${pkg_version}-${pkgrel}-${pkg_arch}.pkg.tar.zst"
    local root_dir="$work/pkgroot"
    rm -rf "$root_dir"
    mkdir -p "$root_dir"
    cp -a "$stage/." "$root_dir/"

    local size
    size=$(file_count_size)
    {
        echo "pkgname = miuni"
        echo "pkgbase = miuni"
        echo "pkgver = ${pkg_version}-${pkgrel}"
        echo "pkgdesc = ${summary_en}"
        echo "url = $repo_url"
        echo "builddate = $(date +%s)"
        echo "packager = Miuni contributors"
        echo "size = $size"
        echo "arch = $pkg_arch"
        echo "license = MIT OR Apache-2.0"
        echo "depend = glibc"
        echo "depend = libxkbcommon"
        if [ "$arch" = x86_64 ]; then
            echo "depend = gtk4"
            echo "depend = libadwaita"
        fi
        echo "depend = hicolor-icon-theme"
    } > "$root_dir/.PKGINFO"

    (cd "$root_dir" && find usr -printf '%p %T@\n' | sort | awk '{
        split($2, a, ".");
        printf "%s %d\n", $1, a[1]
    }' > .MTIME)

    rm -f "$out"
    tar --zstd --owner=0 --group=0 --numeric-owner \
        -cf "$out" -C "$root_dir" .PKGINFO .MTIME usr
    echo "  pkg   -> $out"
}

# --- .apk (Alpine) -----------------------------------------------------------
build_apk() {
    local out="$dist/miuni-${apk_version}-${apk_arch}.apk"
    local root_dir="$work/apkroot"
    rm -rf "$root_dir"
    mkdir -p "$root_dir"
    cp -a "$stage/." "$root_dir/"

    local size
    size=$(file_count_size)
    {
        echo "pkgname = miuni"
        echo "pkgver = $apk_version"
        echo "pkgdesc = $summary_en (musl, statically linked)"
        echo "url = $repo_url"
        echo "maintainer = Miuni contributors <miuni@users.noreply.github.com>"
        echo "arch = $apk_arch"
        echo "license = MIT"
        echo "origin = miuni"
        echo "builddate = $(date +%s)"
        echo "size = $size"
        echo "depend = $apk_depends"
    } > "$root_dir/.PKGINFO"

    rm -f "$out"
    tar -czf "$out" -C "$root_dir" --owner=0 --group=0 --numeric-owner .PKGINFO usr
    echo "  apk   -> $out"
}

# --- .AppImage ---------------------------------------------------------------
build_appimage() {
    local appdir="$work/Miuni.AppDir"
    rm -rf "$appdir"
    mkdir -p "$appdir"
    cp -a "$stage/." "$appdir/"

    if printf '%s\n' "${binaries[@]}" | grep -qx miuni-settings; then
        cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
# Miuni AppImage entry point - Wayland / niri only.
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export XDG_DATA_DIRS="$here/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$here/usr/bin/miuni-settings" "$@"
EOF
        install -m644 "$root/apps/miuni-settings/resources/io.github.miuni.Settings.desktop" \
            "$appdir/io.github.miuni.Settings.desktop"
        install -m644 \
            "$root/apps/miuni-settings/resources/icons/scalable/apps/io.github.miuni.Settings.svg" \
            "$appdir/io.github.miuni.Settings.svg"
        local appname="Miuni-${plain_version}-${appimage_arch}.AppImage"
    else
        cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
# Miuni AppImage entry point - Wayland / niri only.
# ARM64: this build is untested on real hardware.
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export XDG_DATA_DIRS="$here/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$here/usr/bin/miuni-daemon" "$@"
EOF
        # no GTK settings front end on ARM64 -> use the daemon as the entry
        # point and provide a desktop entry that matches AppRun's icon name.
        cat > "$appdir/io.github.miuni.Settings.desktop" <<'EOF'
[Desktop Entry]
Name=Miuni
Name[zh]=Miuni 输入法
Name[ja]=Miuni 入力メソッド
Comment=Miuni input method daemon (Wayland / niri only, BETA, ARM64 untested)
Comment[zh]=Miuni 输入法守护进程（仅 Wayland / niri，测试版，ARM64 未经测试）
Comment[ja]=Miuni 入力メソッドデーモン（Wayland / niri のみ、ベータ版、ARM64 未テスト）
Exec=miuni-daemon
Icon=io.github.miuni.Settings
Terminal=false
Type=Application
Categories=Utility;
Keywords=IME;input;Miuni;
EOF
        install -m644 \
            "$root/apps/miuni-settings/resources/icons/scalable/apps/io.github.miuni.Settings.svg" \
            "$appdir/io.github.miuni.Settings.svg"
        local appname="Miuni-${plain_version}-${appimage_arch}-untested.AppImage"
    fi
    chmod 755 "$appdir/AppRun"

    # appimagetool wants a raster icon at the AppDir root to build .DirIcon.
    local svg="$root/apps/miuni-settings/resources/icons/scalable/apps/io.github.miuni.Settings.svg"
    if command -v rsvg-convert >/dev/null 2>&1 && [ -f "$svg" ]; then
        rsvg-convert -w 256 -h 256 "$svg" -o "$appdir/io.github.miuni.Settings.png" \
            >/dev/null 2>&1 || true
    fi

    local tool=/tmp/opencode/tools/appimagetool-${appimage_arch}.AppImage
    if [ ! -x "$tool" ]; then
        echo "appimagetool not found for $appimage_arch: $tool" >&2
        return 1
    fi

    # The type2 runtime is downloaded once and reused; appimagetool's own
    # download step can fail on flaky networks.
    local runtime="${MIUNI_APPIMAGE_RUNTIME:-/tmp/opencode/tools/runtime-${appimage_arch}}"
    local runtime_args=()
    if [ -f "$runtime" ]; then
        runtime_args=(--runtime-file "$runtime")
    fi

    # The AppImage runtime carries an "AI" marker in e_ident, so qemu's normal
    # aarch64 binfmt rule does not match it. Run the cross tool explicitly.
    local runner=()
    if [ "$appimage_arch" = aarch64 ] && [ "$(uname -m)" != aarch64 ]; then
        runner=(qemu-aarch64-static)
    fi

    local out="$dist/$appname"
    rm -f "$out"
    ARCH=$appimage_arch "${runner[@]}" "$tool" --appimage-extract-and-run -n \
        "${runtime_args[@]}" "$appdir" "$out" \
        > "$work/appimage.log" 2>&1 || {
            cat "$work/appimage.log" >&2
            return 1
        }
    echo "  appimage -> $out"
}

# --- run ---------------------------------------------------------------------
mkdir -p "$dist"
echo "staging $arch binaries from $bindir"
stage_tree > /dev/null

[ -n "$only" ] || only=deb,rpm,pkg,apk,appimage
IFS=',' read -r -a formats <<< "$only"
for f in "${formats[@]}"; do
    case "$f" in
        deb) build_deb ;;
        rpm) build_rpm ;;
        pkg) build_pkg ;;
        apk) build_apk ;;
        appimage) build_appimage ;;
        flatpak) echo "  flatpak is built by packaging/build-flatpak.sh" ;;
        *) echo "unknown format: $f" >&2; exit 2 ;;
    esac
done

echo
echo "artifacts in $dist:"
ls -la "$dist"
