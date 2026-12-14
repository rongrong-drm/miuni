# Binary packaging spec for Miuni. The binaries are produced outside rpmbuild
# (see packaging/build-packages.sh) and injected through %{miuni_stage}.
#
#   rpmbuild -bb \
#     --define "miuni_arch x86_64" \
#     --define "miuni_version 0.1.0~beta.1" \
#     --define "miuni_stage /tmp/stage" \
#     --define "miuni_url https://github.com/rongrong-drm/miuni" \
#     --define "miuni_untested " \
#     --define "miuni_bindir_list "miuni-daemon miuni-settings"" \
#     packaging/miuni.spec

# Defaults; packaging/build-packages.sh overrides each of these with
# `rpmbuild --define ...`, so only set them when they are missing.
%{!?miuni_arch: %global miuni_arch x86_64}
%{!?miuni_version: %global miuni_version 0.1.0~beta.1}
%{!?miuni_stage: %global miuni_stage /tmp/miuni-stage}
%{!?miuni_url: %global miuni_url https://github.com/rongrong-drm/miuni}
%{!?miuni_untested: %global miuni_untested 0}
%{!?miuni_bindir_list: %global miuni_bindir_list miuni-daemon miuni-settings miuni-dict miuni-probe}

Name:           miuni
Version:        %{miuni_version}
Release:        1%{?dist}
Summary:        Miuni input method (Wayland / niri only, early prototype)
License:        MIT OR Apache-2.0
URL:            %{miuni_url}
# Do not set BuildArch here: rpmbuild cross-builds aarch64 from x86_64 only
# when the architecture comes solely from `--target` (see build-packages.sh).
# A BuildArch line makes rpmbuild compare it against the host and refuse.
# The stage tree is already complete; nothing is compiled here.
AutoReqProv:    no
Requires:       libxkbcommon
%if "%{miuni_arch}" == "x86_64"
Requires:       gtk4
Requires:       libadwaita
%endif

%description
Miuni is an early prototype of a multi-language input method (Chinese,
Japanese, English) that runs on Wayland without IBus, Fcitx or Rime. It exists
to demonstrate modular mixed input: several language modules and dictionaries
compete inside one preedit. It targets niri only and does not support X11 or
XWayland.

THIS IS AN EARLY TEST BUILD. Most workflows are still rough, it is almost
unusable as a daily input method, and it is NOT recommended for everyday use.

Miuni 是一个不依赖 IBus / Fcitx / Rime 的 Wayland 多语言输入法初期原型
（中文、日文、英文），目标合成器仅为 niri，不支持 X11 与 XWayland。本项目重在
展示模块化混合输入的理念：多种语言模块与词典在同一段 preedit 内竞争、联合分词。
当前仍是初期测试版，绝大多数流程都很粗糙，几乎不可用，不建议作为日常输入法。

Miuni は IBus / Fcitx / Rime に依存しない Wayland 向け多言語入力メソッド
（中国語・日本語・英語）の初期プロトタイプです。複数の言語モジュールと辞書を
同じ preedit 内で競合・統合分かち書きさせる「モジュール式混合入力」の考え方を
示すことを目的としています。対象は niri のみで、X11 と XWayland には対応しません。
これは初期テスト版であり、日常の入力メソッドとしてはほぼ使えません。
%if "%{miuni_untested}" == "1"
.
WARNING: this aarch64 build has NOT been tested on real hardware.
.
警告：此 aarch64 构建未经真机测试。
.
警告：この aarch64 ビルドは実機でのテストが行われていません。
%endif

%prep
# nothing to prepare: binaries come from %{miuni_stage}

%build
# nothing to build: binaries are prebuilt by packaging/build-packages.sh

%install
mkdir -p %{buildroot}
cp -a %{miuni_stage}/. %{buildroot}/

%files
%{_bindir}/miuni-daemon
%{_bindir}/miuni-dict
%{_bindir}/miuni-probe
%if "%{miuni_arch}" == "x86_64"
%{_bindir}/miuni-settings
%{_datadir}/applications/io.github.miuni.Settings.desktop
%{_datadir}/metainfo/io.github.miuni.Settings.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.miuni.Settings.svg
%{_datadir}/icons/hicolor/scalable/actions/io.github.miuni.Settings-symbolic.svg
%endif
%{_datadir}/miuni
%{_datadir}/doc/miuni

%changelog
* Mon Dec 14 2026 Miuni contributors - 0.1.0~beta.2-1
- Second packaged prototype: fixes the niri 26.04 evdev/XKB keycode offset
  that made typing impossible, adds layout logging, and updates packaging.
- deb / rpm / pkg.tar.zst / apk / flatpak / AppImage, x86_64 and aarch64
  (aarch64 untested).
- Wayland and niri only: no X11, no XWayland, no IBus / Fcitx.
