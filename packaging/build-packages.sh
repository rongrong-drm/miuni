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
# Cross building GTK4 / libadwaita for aarch64 is out of scope, so the default
# ARM64 packages ship the daemon and command line tools only. If a prebuilt
# aarch64 miuni-settings binary is placed in --bindir, it is packaged too.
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
pre=${MIUNI_PRERELEASE:-beta.4}
deb_version="${base_version}~${pre}"
rpm_version="${base_version}~${pre}"
pkg_version="${base_version}"        # + pkgrel below
pkgrel="${pre}"
apk_version="${base_version}_${pre//./}"
plain_version="${base_version}-${pre}"

repo_url=${MIUNI_URL:-https://github.com/rongrong-drm/miuni}

# --- binaries ----------------------------------------------------------------
with_settings=""
binaries=(miuni-daemon miuni-dict miuni-probe)
if [ -z "$minimal" ]; then
    if [ "$arch" = x86_64 ] || [ -x "$bindir/miuni-settings" ]; then
        with_settings=1
        binaries=(miuni-daemon miuni-settings miuni-dict miuni-probe)
    fi
fi

for b in "${binaries[@]}"; do
    if [ ! -x "$bindir/$b" ]; then
        echo "missing binary: $bindir/$b" >&2
        echo "build it first: cargo build --release -p ..." >&2
        exit 1
    fi
done

# --- descriptions ------------------------------------------------------------
summary_en="Miuni input method (Wayland / niri)"
summary_zh="Miuni 输入法（Wayland / niri）"
summary_ja="Miuni 入力メソッド（Wayland / niri）"

desc_en="Miuni is a multi-language input method for Wayland (Chinese, Japanese,
English) without IBus, Fcitx or Rime. Three customizable input modes (1+1,
1+1+1, 2+1, weighted mixed) switch with Ctrl+Space, with modular mixed input,
pinyin/double pinyin/wubi/romaji, U/V modes, candidate paging/selection and
personal dictionaries. It targets niri and supports XWayland applications
through a built-in XIM server."
desc_zh="Miuni 是一个不依赖 IBus / Fcitx / Rime 的 Wayland 多语言输入法
（中文、日文、英文）。支持三种可自定义输入模式（1+1、1+1+1、2+1、加权 mixed），
使用 Ctrl+Space 切换；内置中英日混合输入、拼音/双拼/五笔/罗马字、U/V 模式、
候选翻页与选词、个人词库等功能。目标合成器为 niri，并通过内置 XIM 服务支持
XWayland 应用。"
desc_ja="Miuni は IBus / Fcitx / Rime に依存しない Wayland 向け多言語入力
メソッド（中国語・日本語・英語）です。3 つのカスタマイズ可能な入力モード
（1+1・1+1+1・2+1・重み付き mixed）を Ctrl+Space で切り替え、混合入力、
ピイン／ツーピン／五筆／ローマ字、U/V モード、候補ページ送り・選択、個人辞書に
対応します。対象は niri で、組み込み XIM サーバーにより XWayland アプリに
対応します。"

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
if [ -n "$with_settings" ]; then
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
        "$stage/usr/lib/environment.d" \
        "$stage/usr/share/doc/miuni" \
        "$stage/usr/share/miuni" \
        "$stage/usr/share/miuni/dicts" \
        "$stage/usr/share/fonts/miuni" \
        "$stage/usr/lib/systemd/user" \
        "$stage/usr/share/icons/hicolor/scalable/apps" \
        "$stage/usr/share/icons/hicolor/scalable/actions"

    local b
    for b in "${binaries[@]}"; do
        install -m755 "$bindir/$b" "$stage/usr/bin/$b"
    done

    install -m644 "$root/packaging/miuni-daemon.service" \
        "$stage/usr/lib/systemd/user/miuni-daemon.service"
    install -m644 "$root/packaging/90-miuni.conf" \
        "$stage/usr/lib/environment.d/90-miuni.conf"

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

    # Dictionaries and fonts are installed as data files, never compiled into
    # the daemon binary. The default configuration uses these paths directly.
    local f
    for f in zh-pinyin.tsv zh-wanxiang.tsv wubi-shuishan.tsv ja-mozc.tsv; do
        install -m644 "$root/data/$f" "$stage/usr/share/miuni/dicts/$f"
    done
    for f in MiSans-Medium.ttf NotoSansCJKjp-Regular.otf \
        LorchinSansP0_merge_glyphs.ttf LorchinSansP2_merge_glyphs.ttf; do
        install -m644 "$root/data/fonts/$f" "$stage/usr/share/fonts/miuni/$f"
    done
    for f in README.md README.cn.md README.jp.md LICENSE LICENSE-MIT LICENSE-APACHE; do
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
        echo "Wayland and niri primary; XWayland apps supported via built-in XIM (no IBus/Fcitx)."
        echo "Wayland と niri が主対象: XWayland アプリは組み込み XIM で対応（IBus / Fcitx は非対応）。"
        echo "以 Wayland 与 niri 为主：XWayland 应用通过内置 XIM 支持（不集成 IBus、Fcitx）。"
        echo
        echo "Miuni input method / Miuni 输入法 / Miuni 入力メソッド"
        echo
        echo "Three customizable input modes (1+1, 1+1+1, 2+1, mixed) switch with Ctrl+Space."
        echo "三种可自定义输入模式（1+1、1+1+1、2+1、mixed）使用 Ctrl+Space 切换。"
        echo "3 つのカスタマイズ可能な入力モード（1+1・1+1+1・2+1・mixed）を Ctrl+Space で切替。"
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
        --define "miuni_with_settings ${with_settings:-0}" \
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
        if [ -n "$with_settings" ]; then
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
