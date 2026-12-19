# Flatpak packaging

`com.bevry.iris.yml` at the repository root builds Iris as the Flatpak app `com.bevry.iris` against `org.gnome.Platform//51` and `org.gnome.Sdk//51`, with Rust from `org.freedesktop.Sdk.Extension.rust-stable//26.08`.

- `flatpak/cargo-sources.json` contains the vendored Cargo crate sources generated from `gtk/Cargo.lock` by `scripts/generate-flatpak-sources.py`. Re-run that script whenever `gtk/Cargo.lock` changes.
- Clipboard commands are forwarded to the host with `flatpak-spawn --host` (the `org.freedesktop.Flatpak` permission), so the host needs `wl-clipboard` or `xsel`/`xclip` for Clipboard Quick Fix.
- The GNOME extension files are bundled at `/app/share/com.bevry.iris/gnome-extension` for manual installation on the host; `iris --install-shortcuts` runs from a host build.
- Updates come from Flatpak (`flatpak update com.bevry.iris`), not the in-app installer.
- Custom HTTPS CA and mTLS PEM files must be placed inside the sandbox, for example under `~/.var/app/com.bevry.iris/config/`.

Build and smoke test:

```bash
flatpak-builder --user --force-clean --install-deps-from=flathub --repo=flatpak-repo flatpak-build com.bevry.iris.yml
flatpak build-bundle flatpak-repo iris.flatpak com.bevry.iris
flatpak install --user ./iris.flatpak
flatpak run --command=iris com.bevry.iris --version
flatpak run --command=iris com.bevry.iris --check-update
```
