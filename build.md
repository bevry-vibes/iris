# build.md

Local application of the bevry-vibes skills [build.md](https://github.com/bevry-vibes/skills/blob/main/build.md) — see the upstream [local tweaks pattern](https://github.com/bevry-vibes/skills#local-tweaks-pattern).

## this project's tweaks

- Upstream Iris keeps its macOS Swift/Xcode build and Windows PowerShell build unchanged. The Fedora Linux app is additional and lives in `gtk/`.
- The Fedora Linux toolchain is pinned by the repository `rust-toolchain.toml` (Rust 1.100.0), and CI uses the same pinned toolchain through rustup in a `fedora:45` container.
- The Fedora Linux app uses Rust with `gtk4-rs`. Install `gtk4-devel`, `pkgconf-pkg-config`, and `gcc` before building. The crate has `gtk/rustfmt.toml` with hard tabs. Run the pure GNOME extension gesture tests with `gjs -m gtk/gnome-extension/gesture.test.mjs` (CI installs `gjs`).
- Build the release app with `scripts/build-linux.sh`. The script stages `dist/iris-linux-<arch>/iris` with its desktop entry, icon, licence files, and link to the Linux guide, then writes `dist/iris-linux-<arch>.tar.gz` and `dist/iris-linux-<arch>.tar.gz.sha256`.
- Install for a user with `scripts/install-linux.sh`. It writes the binary to `$PREFIX/bin/iris` (default `~/.local/bin`), the desktop entry to `$XDG_DATA_HOME/applications/com.bevry.iris.desktop`, and the icon to `$XDG_DATA_HOME/icons/hicolor/512x512/apps/com.bevry.iris.png`.
- The app keeps its application icon and desktop entry under the ID `com.bevry.iris`. Tray integration through `ksni`, login autostart, GNOME custom shortcuts, and the embedded Iris Quick Fix GNOME Shell extension are implemented in `gtk/`.
- CI for the Fedora app is `.github/workflows/linux.yml`. It installs GTK4 development packages and `gjs`, runs `cargo test --locked` and the gesture tests, runs the build script, and checks `--version` and `--help`.
- `.github/workflows/release.yml` runs the same tests and build on `v*` tags for x86_64 and aarch64, signs each `iris-linux-<arch>.tar.gz` with Ed25519 using the `IRIS_RELEASE_SIGNING_KEY` repository secret, verifies the signature against `gtk/assets/iris-release-public.pem`, and publishes the tarballs with `.sha256` and `.sig` assets using the annotated tag message for release notes. Self-update verifies the signature and checksum before replacing `~/.local/bin/iris`.
- The Flatpak manifest is `com.bevry.iris.yml` with generated `flatpak/cargo-sources.json`; clipboard commands use `flatpak-spawn --host` so the host needs `wl-clipboard` or `xsel`/`xclip`. Build it with `flatpak-builder --user --force-clean --repo=flatpak-repo flatpak-build com.bevry.iris.yml`, then `flatpak build-bundle flatpak-repo iris.flatpak com.bevry.iris`.
