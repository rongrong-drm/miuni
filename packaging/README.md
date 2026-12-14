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
