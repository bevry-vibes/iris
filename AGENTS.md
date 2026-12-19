# AGENTS.md

This project conforms to Bevry's skills.
Reference their remote URLs only — do not pull their contents into this file.
When a referenced skill applies with your project's tweaks, the local `<name>.md` file at this repo root references the remote URL and lists the tweaks underneath;
this process is documented in the upstream repo's [local tweaks pattern](https://github.com/bevry-vibes/skills#local-tweaks-pattern).

- https://github.com/bevry-vibes/skills/blob/main/policy.md — **applies.** Bevry's AI policy, mandating which AIs are permitted
- https://github.com/bevry-vibes/skills/blob/main/secrets.md — **applies.** Secrets come only from their documented locations; never probe for them, print them, or commit them
- https://github.com/bevry-vibes/skills/blob/main/author.md — **applies.** Authorship: identities, the co-author and assisted-by trailers, and signing — human commits sign through 1Password, agent-made commits are never signed
- https://github.com/bevry-vibes/skills/blob/main/commits.md — **applies.** Commit hygiene and the release flow: version bump, draft the notes, the annotated `<version>` tag carries them, and the workflow publishes the release with the tag's message as the body
- https://github.com/bevry-vibes/skills/blob/main/conventions.md — **applies.** The bevry/base config files, the wrapping rule (break for meaning, never for width), the writing style, and splat naming
- https://github.com/bevry-vibes/skills/blob/main/plans.md — **applies.** Cross-harness plan recording in `.plans/`
- https://github.com/bevry-vibes/skills/blob/main/design.md — **applies.** Evergreen decisions live in `DESIGN.md`; dated history lives in `.plans/`
- [build.md](./build.md) — **applies**, with this project's tweaks (Fedora GTK build, packaging, and artifact names; upstream macOS and Windows build scripts stay unchanged)
- [license.md](./license.md) — **applies**, with this project's tweaks (upstream Iris is MIT; new work in this fork is RPL-1.5)
- [automate.md](./automate.md) — **applies**, with this project's tweaks (Fedora sound cues and restore rules for interactive desktop automation; no macOS TCC permissions)
- https://github.com/bevry-vibes/skills/blob/main/cloudflare.md — **does not apply.** The project has no Cloudflare Workers, CMS, or Relay
- https://github.com/bevry-vibes/skills/blob/main/emdash.md — **does not apply.** The project has no CMS
- https://github.com/bevry-vibes/skills/blob/main/python.md — **does not apply.** The new work uses Rust and GTK4; the upstream Python feed script is inherited unchanged
- https://github.com/bevry-vibes/skills/blob/main/powershell.md — **does not apply.** The new work uses Rust and Bash on Fedora; the upstream Windows scripts are inherited unchanged
- https://github.com/bevry-vibes/skills/blob/main/zig.md — **does not apply.** The project uses Rust, Swift, and GTK
- https://github.com/bevry-vibes/skills/blob/main/zcode.md — **does not apply.** The harness is OpenCode
- https://github.com/bevry-vibes/skills/blob/main/minimax.md — **does not apply.** The model is DeepSeek

## project rules

- Read [DESIGN.md](DESIGN.md) before changing architecture, the Ollama protocol, or the check pipeline.
- The Linux app lives in `gtk/` and uses Rust with `gtk4-rs`. Do not add a Python, Node, or web runtime for the GTK app.
- Keep the upstream macOS, Windows, Swift, and GPUI code unchanged unless the Linux work requires a change.
- Build the Fedora app with `scripts/build-linux.sh`. Run tests with `(cd gtk && cargo test --locked)`.
- Send model requests only to the Ollama URL in the user's settings. Do not add cloud APIs, accounts, analytics, or telemetry.
- Keep the prompts, protected-text rules, Fix guard, and word diff aligned with upstream `Sources/IrisCore` where compatible; keep the Linux/Ollama tone retry, tidy fallback, and guard deviations documented in `DESIGN.md`. Update tests with each rule change.
- Keep explanation validation and the deterministic diff-change fallback covered by tests; model explanations must not claim unlisted word changes.
- Store user settings in `~/.config/bevry-iris/settings.json` (or under `$XDG_CONFIG_HOME`). Do not commit local settings files.
- Fedora build dependencies are `gtk4-devel`, `pkgconf-pkg-config`, and `gcc`; UI test tooling adds `xorg-x11-server-Xvfb`, `dbus-daemon`, `ImageMagick`, and `google-noto-sans-vf-fonts`. Document any new system package in `docs/linux.md`.
- Keep the test hooks `IRIS_PREFILL`, `IRIS_AUTOCHECK`, `IRIS_HOME`, `IRIS_SKIP_SETUP`, `IRIS_OPEN_SETTINGS`, `IRIS_OPEN_SETUP`, `IRIS_NO_TRAY`, `IRIS_BACKEND`, and `IRIS_EXIT_AFTER_MS` stable for tests and screenshots; keep the internal `IRIS_UI_TEST_FIX`/`IRIS_UI_TEST_FLOW`/`IRIS_UI_TEST_HOLD` harness used by `scripts/smoke-ui.sh` and `scripts/visual-ui.sh` passing.
- Do not add custom CSS for GTK popovers or menus. Keep stock GTK menus and the light color scheme.
- Keep the header Menu, tray menu, and GNOME shortcut commands in sync (`--open` and `--quick-fix`).
- Keep tone order, hidden tones, defaults, and per-app tones covered by the `tones` tests.
- Keep direct focused-app Quick Fix on AT-SPI (`accessibility.rs`) with XTest only on X11 sessions and the clipboard fallback intact. Never read password fields or excluded apps. Do not add role-blind `xdg-desktop-portal` RemoteDesktop keyboard automation for native Wayland apps without AT-SPI; it cannot detect password fields and needs per-session consent.
- Keep the GNOME Shell extension (`gtk/gnome-extension/`) embedded in `shortcuts.rs`, include GNOME 45 through 51 in `metadata.json`, and keep `TapCtrl` as the default Quick Fix shortcut with the one-time `shortcutVersion` migration. Keep the pure gesture/focus/marker helpers in `gesture.js` with `gesture.test.mjs`, and keep the Fedora 43–45 extension test matrix in CI.
- Keep self-update downloads verified against both the release `.sig` (Ed25519) and `.sha256` assets before replacing `~/.local/bin/iris` (or `IRIS_UPDATE_BIN`).
- `RELEASE_PUBLIC_KEY` in `gtk/src/updates.rs` must match `gtk/assets/iris-release-public.pem`. The private signing key lives only in the repository secret `IRIS_RELEASE_SIGNING_KEY`; never commit or print it.
- Keep release assets named `iris-linux-<arch>.tar.gz` with matching `.tar.gz.sha256` and `.tar.gz.sig` files; `.github/workflows/release.yml` signs and publishes them on `v*` tags.
- Keep Ollama TLS support through `ureq`'s rustls-backed `tls` feature plus optional custom CA and mTLS client certificate/key PEM files; do not drop HTTPS or add a system OpenSSL build dependency. Keep `gtk/tests/fixtures/tls` as test-only certificates and never log private key contents.
- Run `gjs -m gtk/gnome-extension/gesture.test.mjs` when changing `gtk/gnome-extension/`; CI runs it on Fedora 43–45.
- Keep `scripts/smoke-ui.sh` passing for the main window, Settings, and Setup; CI runs it under Xvfb; the script isolates its D-Bus session and `IRIS_HOME`.
- Keep `scripts/visual-ui.sh` and `scripts/visual-baselines/*.png` passing and in sync; CI installs `ImageMagick` and `google-noto-sans-vf-fonts` and compares the main, checked-result, Settings, and Setup screenshots under Xvfb. Update baselines only for intentional UI changes and inspect them.
- On GNOME Shell, when `gnome-extensions enable` fails for a freshly copied extension, queue its UUID in `org.gnome.shell enabled-extensions` and tell the user to log out and back in.
- Keep the Flatpak manifest `com.bevry.iris.yml`, `com.bevry.iris.metainfo.xml`, and `flatpak/cargo-sources.json` (generated by `scripts/generate-flatpak-sources.py`) in sync with `gtk/Cargo.lock` and binary/desktop/icon names. Inside Flatpak, keep update, shortcut-install, and autostart limits documented instead of writing host files.
