Name:           miuni-settings
Version:        0.1.0
Release:        1%{?dist}
Summary:        Miuni input method settings (GTK4 / libadwaita, Wayland only)

License:        MIT OR Apache-2.0
URL:            https://github.com/rongrong-drm/miuni
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  rust cargo
BuildRequires:  gtk4-devel
BuildRequires:  libadwaita-devel >= 1.6
BuildRequires:  blueprint-compiler
BuildRequires:  gettext
Requires:       gtk4 >= 4.10
Requires:       libadwaita >= 1.6

%description
Miuni 设置用于编辑 Miuni 输入法的配置、个人词库与候选窗口外观。
界面只支持 Wayland，并针对 niri 的滚动平铺布局做了响应式适配。

%prep
%autosetup

%build
cargo build --release --locked -p miuni-settings

%install
install -Dm755 target/release/miuni-settings %{buildroot}%{_bindir}/miuni-settings
install -Dm644 apps/miuni-settings/resources/io.github.miuni.Settings.desktop \
  %{buildroot}%{_datadir}/applications/io.github.miuni.Settings.desktop
install -Dm644 apps/miuni-settings/resources/io.github.miuni.Settings.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/io.github.miuni.Settings.metainfo.xml
install -Dm644 apps/miuni-settings/resources/icons/scalable/apps/io.github.miuni.Settings.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.miuni.Settings.svg
install -Dm644 apps/miuni-settings/resources/icons/scalable/actions/io.github.miuni.Settings-symbolic.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/actions/io.github.miuni.Settings-symbolic.svg

%check
cargo test --locked -p miuni-settings-core

%files
%{_bindir}/miuni-settings
%{_datadir}/applications/io.github.miuni.Settings.desktop
%{_datadir}/metainfo/io.github.miuni.Settings.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.miuni.Settings.svg
%{_datadir}/icons/hicolor/scalable/actions/io.github.miuni.Settings-symbolic.svg

%changelog
* Mon Dec 14 2026 Miuni contributors - 0.1.0-1
- Initial settings frontend.
