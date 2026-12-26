# Packaging

## Debian / Ubuntu

`cargo-deb` metadata lives in `apps/miuni-settings/Cargo.toml`.

```sh
cargo install cargo-deb
cargo deb -p miuni-settings
```

The package installs the binary, desktop file, AppStream metainfo and icons.
Runtime dependencies are resolved by `cargo-deb` (`libgtk-4-1`,
`libadwaita-1-0`, …).

Full Miuni packages built by `build-packages.sh` (deb, rpm, pkg.tar.zst, apk,
AppImage) also install the packaged dictionaries under
`/usr/share/miuni/dicts/` and the candidate fonts under `/usr/share/fonts/miuni/`.
The daemon loads these data files directly as defaults, so they are not compiled
into the binaries and users do not have to configure paths. They also install
`miuni-settings` (desktop entry, icon, AppStream metadata) as the graphical
configuration application and `miuni-daemon.service` as a systemd user unit.
From the application's overview page the power switch starts/stops the daemon
and (when the systemd user unit is available) enables it for future sessions.
XIM environment variables are intentionally not installed session-wide:
XWayland GTK3/CEF apps need `XMODIFIERS=@im=miuni` and `GTK_IM_MODULE=xim`
set per application. Exporting them globally makes native GTK3 Wayland apps
lose `text-input-v3`, and makes Wine/Proton and other X11 games send every
key press to the IME and pop up candidates outside text fields.

Without `dpkg-deb`, `build-deb.sh` assembles a valid `.deb` with `ar`/`tar`:

```sh
cargo build --release -p miuni-settings
packaging/build-deb.sh            # writes dist/miuni-settings_0.1.0_amd64.deb
```

## Fedora / RPM

```sh
rpmbuild -ba packaging/miuni-settings.spec
```

## Flatpak

The manifest is `io.github.miuni.Settings.yml`. It requests **only**
`--socket=wayland`; there is no `--socket=x11` or `--socket=fallback-x11`.

Cargo dependencies must be vendored for the offline Flatpak build:

```sh
curl -LO https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/master/cargo/flatpak-cargo-generator.py
python3 flatpak-cargo-generator.py ../Cargo.lock -o cargo-sources.json
flatpak-builder --user --install --force-clean build-dir io.github.miuni.Settings.yml
flatpak run io.github.miuni.Settings
```

Run this from `packaging/`. The manifest uses the GNOME 49 runtime
(libadwaita 1.9 / GTK 4.20) and the Rust SDK extension.

## Verification

```sh
# no X11 anywhere in the dependency graph
cargo tree -p miuni-settings | grep -i x11    # must print nothing
# no X11 sockets in the manifest
! ! grep -E -- '--socket=(x11|fallback-x11)' packaging/*.yml
```
