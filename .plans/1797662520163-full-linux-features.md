* Assisted-by: OpenCode · DeepSeek V4.1 Flash <opencode-opencodego-deepseekv41flash@local>
* Companion: [1797662520163-full-linux-features.companion.md](1797662520163-full-linux-features.companion.md)

# Full Fedora GTK parity and word insights

## goal

Add the missing Iris functionality to the Fedora GTK app, fix the off-task false positive for short imperatives, and add word insights (explanations, definitions, usage guides, etymology).

## phases

1. **Check reliability and insights.** Strengthen Fix and tone prompts against Ollama models, add an automatic retry with a strict editor prompt, accept explicit no-change replies, add explanation and word-guide prompts, dialogs, and CLI flags, and add tests.
2. **Language handling and learning words.** Port the non-English check and translation prompt, show translated results with the original, add revert detection to learn glossary words, and show keep-word prompts.
3. **Settings screens.** Split Settings into pages: General, Tones, Words, Apps, Shortcuts, Model and memory, Updates, Privacy, and About. Persist tone order, hidden tones, default mode, per-app tones, excluded apps, shortcuts, idle minutes, autostart, onboarding, and update preferences.
4. **Desktop integration.** Add first-run setup, a header menu and tray/menu actions, global shortcuts, clipboard quick fix, Ollama model memory release and idle unload, autostart, and update checking.
5. **Verification and docs.** Run unit tests, build the Fedora package, exercise the new flows, update docs and DESIGN.md, and push commits as each phase lands.
6. **Focused-app Quick Fix and tap-twice Ctrl.** Add AT-SPI focused text capture and direct replacement with XTest and clipboard fallbacks, accessibility controls in Setup and Settings, safety rules for unchanged, translated, heavy, focus-changed, password, and excluded apps, an embedded GNOME Shell extension for the default tap-twice Ctrl trigger and Wayland focused-app detection, and a one-time `shortcutVersion` migration.
7. **Self-update.** Match the Linux release tarball and SHA-256 asset, verify with `sha2`, unpack with `tar`, atomically replace the user-local binary, add **Install update** to Settings › Updates, and add the `v*` tag release workflow.
8. **Remote HTTPS, signed releases, and extension checks.** Enable rustls HTTPS for remote Ollama URLs, sign release tarballs with Ed25519 in the tag workflow, verify the embedded public key in `updates.rs`, add `--check-update` and `--install-update` CLI commands, test the GNOME gesture state machine with `gjs`, and queue the extension in `org.gnome.shell enabled-extensions` when GNOME Shell cannot hot-load it.
9. **Flatpak, aarch64, and Iris naming.** Rename the package, binary, CLI, desktop entry, app ID, Flatpak ID, env hooks, docs, and release assets from `iris-gtk` to `iris`; add the Flatpak manifest and vendored Cargo sources; extend the release workflow to build and sign x86_64 and aarch64 tarballs.
10. **Custom TLS and UI smoke tests.** Add optional CA certificate and mTLS client certificate/key PEM paths in Settings, Setup, CLI, and rustls setup; add certificate fixtures and a Flatpak Cargo-sources generator; add `IRIS_EXIT_AFTER_MS` and `scripts/smoke-ui.sh` headless GTK tests under Xvfb in CI.
11. **Ground model explanations in the diff.** Strengthen the explain prompt against invented grammar categories and unlisted word removals; validate that every listed change is named and no unlisted additions/removals are claimed, falling back to an exact deterministic change list.
12. **Terse-request repair and UI interaction coverage.** Deterministically repair short English requests like `help me good english` to `Help me improve my English.`, point model guidance at `qwen3:1.7b`, and extend `scripts/smoke-ui.sh` with a mocked Check → Use interaction test.
13. **Visual UI regression coverage, extension matrix, and Wayland scope.** Add `scripts/visual-ui.sh` with checked-in baselines for the main window, checked result, Settings, and Setup; run it under Xvfb in CI with ImageMagick and pinned Noto Sans. Run extension gesture/focus/marker tests on Fedora 43–45, assert extension metadata covers GNOME Shell 45–51, and investigate `xdg-desktop-portal` RemoteDesktop for native Wayland apps without AT-SPI.
14. **Tone output hygiene, selection-aware insights, and diff spacing.** Strip model wrapper elements (`<response>`, `<message>`), duplicate rewrites, stray `/think`, and invented placeholder tokens; remove literal placeholder and terse-English examples from prompts; reject chatty or perspective-flipped tone replies with strict retry. Drive **Word guide** from a word selected in the result, pass result selections to **Explain** as focused context with matching validation/fallback, and add visible spacing between strikethrough, normal, and added diff runs. Verify against the Indonesian/Australia example sentence.

## verification

- `(cd gtk && cargo test --locked)` passes with tests for retry, insights, translation, learning, settings, and shortcuts.
- `scripts/build-linux.sh` builds and stages the package.
- CLI checks cover `--explain`, `--lookup`, and a short imperative input such as `make me better english`.
- Window geometry and launcher behavior stay unchanged.
- AT-SPI direct Quick Fix is verified live with the accessibility setting restored afterward; self-update archive extraction and checksum verification are covered by tests.
- The release workflow publishes x86_64 and aarch64 `iris-linux-<arch>.tar.gz` tarballs with `.tar.gz.sha256` and Ed25519 `.tar.gz.sig` assets on `v*` tags.
- `gjs -m gtk/gnome-extension/gesture.test.mjs` passes for the tap-twice Ctrl state machine.
- HTTPS client probe reached `https://example.com` through rustls (HTTP error response, not a transport error).
- Release workflow `v0.11.0` published signed assets; OpenSSL verified the signature and `--install-update` downloaded, verified, and installed the release into a test path.
- The GNOME extension install queued `iris-quickfix@bevry.org` in `org.gnome.shell enabled-extensions` on GNOME 51 Wayland; activation awaits logout/login.
- Flatpak manifest builds and bundles `com.bevry.iris`; installed Flatpak reports `iris 0.11.0`, reaches `--check-update`, rejects in-sandbox update/shortcut writes with clear host messages, and passes direct AT-SPI and clipboard Quick Fix tests.
- The x86_64/aarch64 release matrix published `iris-linux-x86_64.tar.gz` and `iris-linux-aarch64.tar.gz` with `.sha256` and `.sig` assets on `v0.12.0`; both signatures and checksums verified, and `file` confirmed aarch64 ELF for the ARM asset.
- Local Python TLS servers verified custom CA HTTPS and mTLS: `--list-models` with CA+client cert/key returned `fake-tls-model`, while missing CA or client cert failed with clear errors; the same mTLS/CA checks passed inside the Flatpak build.
- `scripts/smoke-ui.sh` passed under Xvfb for main, Settings, and Setup with isolated `IRIS_HOME` and no GTK warnings or panics.
- Live granite CLI on `help me good english --explain` shows the exact diff change list (help -> Help capitalization, added with, english -> English capitalization) instead of the model's invented pronoun/removal explanation; 75 unit tests pass.
- Releases `v0.13.0` and `v0.13.1` published signed x86_64 and aarch64 tarballs; both signatures/checksums verified, `--install-update` installed `iris 0.13.1` into a test path, and Flatpak `com.bevry.iris` reports `iris 0.13.1`.
- Linux CI for `ebcea67` passed with Xvfb UI smoke cases for main, Settings, and Setup; release CI for `28f4f66` passed.
- `scripts/smoke-ui.sh` now also passes Check → Use (`ui interaction ok: check -> use`) with an isolated D-Bus session; live granite CLI on `help me good english --explain` now outputs `Help me improve my English.` with a diff-grounded explanation and 77 unit tests pass.
- Flatpak 0.12.0 rebuilt and installed as `com.bevry.iris`; `flatpak run --command=iris com.bevry.iris --version` reports `iris 0.12.0`, `--check-update` succeeds, and `--install-update`/`--install-shortcuts` explain host management.
- Release workflow and Linux CI runs for `fdf034d` passed; the local launcher, icon, desktop entry, GNOME shortcut command, and autostart naming use `iris`/`com.bevry.iris`.
- `scripts/visual-ui.sh` matches all four checked-in PNG baselines at RMSE 0 locally and in a clean `fedora:45` container; `scripts/smoke-ui.sh` still passes (`ui interaction ok: check -> use`), 77 Rust tests pass, and gesture/focus/marker tests pass under gjs on Fedora 43 (gjs 1.86), 44 (gjs 1.88), and 45 (gjs 1.90).
- GNOME 51 exposes `org.freedesktop.portal.RemoteDesktop` v2 with `NotifyKeyboardKeycode`/`NotifyKeysym` and device types 7 (keyboard, pointer, touch), but sessions require user consent/restore tokens and expose no field roles or password detection, so direct native Wayland replacement without AT-SPI remains a documented non-goal with the clipboard fallback.
- Linux CI run `50488374123` for `bc7952d` passed the Fedora 45 tests, build, smoke, and visual regression job plus the extension matrix on Fedora 43, 44, and 45.
- Tone and insight fixes verified: 87 Rust tests pass; `scripts/smoke-ui.sh` and `scripts/visual-ui.sh` pass with RMSE 0 baselines (including spaced diff runs); release v0.13.3 published signed x86_64/aarch64 assets, both signatures/checksums verified, `--install-update` installed `iris 0.13.3` into a test path, and Flatpak `com.bevry.iris` rebuilt and installed at `iris 0.13.3`.
- Live example sentence `i am indonesian who just moved in Australia...` verified on `qwen3:0.6b` Fix after removing the leaked terse-English prompt example (previously echoed `Help me improve my English.`), plus friendly/funny/clearer checks on `qwen3:0.6b`, `qwen3:1.7b`, and `granite3.3:2b`; tone output no longer emits `<response>` wrappers, duplicate copies, or literal `{{1}}` tokens, and chatty replies trigger strict retry or an explicit off-task error rather than chat text.
