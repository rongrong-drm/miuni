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
%{!?miuni_version: %global miuni_version 0.1.0~beta.5}
%{!?miuni_stage: %global miuni_stage /tmp/miuni-stage}
%{!?miuni_url: %global miuni_url https://github.com/rongrong-drm/miuni}
%{!?miuni_untested: %global miuni_untested 0}
%{!?miuni_bindir_list: %global miuni_bindir_list miuni-daemon miuni-settings miuni-dict miuni-probe}
%{!?miuni_with_settings: %global miuni_with_settings 0}

Name:           miuni
Version:        %{miuni_version}
Release:        1%{?dist}
Summary:        Miuni input method (Wayland / niri)
License:        MIT OR Apache-2.0
URL:            %{miuni_url}
# Do not set BuildArch here: rpmbuild cross-builds aarch64 from x86_64 only
# when the architecture comes solely from `--target` (see build-packages.sh).
# A BuildArch line makes rpmbuild compare it against the host and refuse.
# The stage tree is already complete; nothing is compiled here.
AutoReqProv:    no
Requires:       libxkbcommon
%if "%{miuni_with_settings}" == "1"
Requires:       gtk4
Requires:       libadwaita
%endif

%description
Miuni is a multi-language input method for Wayland (Chinese, Japanese, English)
without IBus, Fcitx or Rime. Three customizable input modes (1+1, 1+1+1, 2+1,
weighted mixed) switch with Ctrl+Space, with modular mixed input, pinyin,
double pinyin, wubi, romaji, U/V modes, candidate paging/selection and personal
dictionaries. It targets niri and supports XWayland applications through a
built-in XIM server.

Miuni 是一个不依赖 IBus / Fcitx / Rime 的 Wayland 多语言输入法
（中文、日文、英文）。支持三种可自定义输入模式（1+1、1+1+1、2+1、加权 mixed），
使用 Ctrl+Space 切换；内置中英日混合输入、拼音/双拼/五笔/罗马字、U/V 模式、
候选翻页与选词、个人词库等功能。目标合成器为 niri，并通过内置 XIM 服务支持
XWayland 应用。

Miuni は IBus / Fcitx / Rime に依存しない Wayland 向け多言語入力メソッド
（中国語・日本語・英語）です。3 つのカスタマイズ可能な入力モード
（1+1・1+1+1・2+1・重み付き mixed）を Ctrl+Space で切り替え、混合入力、
ピイン／ツーピン／五筆／ローマ字、U/V モード、候補ページ送り・選択、個人辞書に
対応します。対象は niri で、組み込み XIM サーバーにより XWayland アプリに
対応します。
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
%if "%{miuni_with_settings}" == "1"
%{_bindir}/miuni-settings
%{_datadir}/applications/io.github.miuni.Settings.desktop
%{_datadir}/metainfo/io.github.miuni.Settings.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.miuni.Settings.svg
%{_datadir}/icons/hicolor/scalable/actions/io.github.miuni.Settings-symbolic.svg
%endif
%{_datadir}/miuni
%{_datadir}/fonts/miuni
%{_datadir}/doc/miuni
/usr/lib/systemd/user/miuni-daemon.service

%changelog
* Sat Dec 26 2026 Miuni contributors - 0.1.0~beta.5-1
- Only start composing and show the candidate popup for alphabetic keys;
  digits and symbols pass through to the application.
- Add anti-mistouch key-repeat suppression for letters and digits, with a
  settings toggle and `anti_mistouch.enabled` configuration option.
- Make XIM input contexts pass through by default for XWayland games; enable
  composition automatically when a text caret anchor is reported and allow
  toggling with Super+Space. Unfocused input contexts no longer trigger
  composition or candidate windows.
- Add optional `--steam-auto-config` / `MIUNI_STEAM_AUTO_CONFIG=1` manager
  for Steam launch options, and stop installing the session-wide
  `XMODIFIERS` environment.d snippet.
* Sat Dec 19 2026 Miuni contributors - 0.1.0~beta.4-1
- Add built-in XIM server for XWayland applications (GTK3, Xlib,
  Electron/Chromium, ...) with lazy X11 connection and candidate window.
- Keep the native Wayland path free of extra threads, timers and per-key
  syscalls; X11 runs on the existing poll() loop.
- Compact code-indexed dictionaries, parallel parsing and decoding,
  longer candidate paging (default 256), mmap + glyph-cached font
  rendering and fractional scaling for XWayland popups.
- Streamline the settings frontend and sync README / design docs.
  (Wayland/niri primary, XWayland supported via built-in XIM.)
* Tue Dec 15 2026 Miuni contributors - 0.1.0~beta.3-1
- Add three customizable input modes switched with Ctrl+Space: 1+1, 1+1+1,
  2+1 and weighted mixed, with configurable languages/weights.
- Add 2+1 mode, candidate paging/selection arrows, held Backspace repeat,
  Enter+U/V mode triggers, and settings UI updates.
- Sync settings frontend, docs and packaging; English default README with
  Chinese/Japanese links.
- deb / rpm / pkg.tar.zst / apk / flatpak / AppImage, x86_64 and aarch64
  (aarch64 untested).
- Wayland and niri only: no X11, no XWayland, no IBus / Fcitx.
