Assisted-by: OpenCode · DeepSeek V4.1 Flash <opencode-opencodego-deepseekv41flash@local>

# DESIGN.md — Iris (Bevry fork: Fedora GTK and Ollama)

**Status:** evergreen design reference · last revised 2026-12-19 · fork of <https://github.com/imaxisXD/iris>

This document records what is true now, why it is true, and what would make the fork revisit a decision.
It is not a changelog.
Dated work lives in [`.plans/`](.plans/); the verbatim prompt is in the plan companion.

## 1. Problem and goals

Upstream Iris is a private grammar and tone checker for macOS (MLX) and Windows (llama.cpp).
The fork must:

- stay a public fork of `imaxisXD/iris` under `bevry-vibes/iris`;
- follow Bevry's skills and record its decisions in this document and `.plans/`;
- run on Fedora Linux with a GTK4 interface;
- use a local Ollama server as the model backend.

Non-goals for the fork:

- changing the upstream macOS or Windows apps;
- cloud inference, accounts, analytics, or telemetry;
- direct replacement in native Wayland apps that do not expose an editable AT-SPI text interface;
- installing new models without Ollama.

## 2. Architecture

| Part | Choice | Reason |
| --- | --- | --- |
| Upstream macOS app | Swift, MLX, GPUI | Inherited unchanged from `imaxisXD/iris`. |
| Upstream Windows app | Rust GPUI with Swift `iris-brain` and llama.cpp | Inherited unchanged from `imaxisXD/iris`. |
| Fedora Linux app | Rust crate `gtk/` (`iris`) with `gtk4-rs` | GTK4 is native on Fedora and avoids the macOS/Windows-only GPUI brain. |
| Fedora inference | Ollama HTTP API at the configured URL | Ollama provides local model management and a stable chat API on Fedora without a Swift toolchain. |
| HTTP client | `ureq` with `serde_json` and rustls | Small blocking client for local or HTTPS Ollama and streaming NDJSON. |
| Fedora packaging | `scripts/build-linux.sh`, `scripts/install-linux.sh`, desktop entry, and Flatpak manifest `com.bevry.iris.yml` | Mirrors the upstream script style and the Bevry build skill; Flatpak packages the same binary with vendored Cargo sources and host clipboard forwarding. |
| CI | `.github/workflows/linux.yml` on `fedora:45` plus a `fedora:43`–`45` extension matrix | Checks tests, release build, binary smoke, headless UI flow, screenshot regressions, and the embedded extension on the target distribution and recent GNOME releases. |
| Settings UI | `settings_ui.rs` with a sidebar and nine pages | Matches the upstream Settings topics on GTK4. |
| Setup wizard | `setup_ui.rs` three-step wizard | Covers first-run accessibility, Ollama connection and model choice, and practice. |
| Insights | `Explain` and `Word guide` dialogs plus CLI flags | Explains changes and gives definitions, usage guidance, and etymology through Ollama. |
| Language | `language.rs` detection with `Prompts::translate_turns` | Sends non-English drafts through the upstream translation flow. |
| Shortcuts | GNOME custom shortcuts through `gsettings` and an embedded GNOME Shell extension (`iris-quickfix@bevry.org`) | Registers key chords and the default tap-twice Ctrl trigger on GNOME Wayland; the extension also reports the focused app for Wayland per-app settings. |
| Quick Fix | AT-SPI direct capture/replace through `accessibility.rs` and `focus.rs`, XTest on X11, clipboard fallback | Reads the selected or focused text and replaces it when accessibility is on; falls back safely when an app exposes no accessible text. |
| Tray and menu | `ksni` StatusNotifierItem and the header Menu button | Provides the upstream menu actions; GNOME needs an AppIndicator extension for the tray icon. |
| Updates | `updates.rs` checking the fork's GitHub releases, verifying Ed25519 signatures and SHA-256 checksums, and installing the Linux tarball | Downloads, verifies, and atomically replaces `~/.local/bin/iris`; `.github/workflows/release.yml` publishes the tarball, checksum, and Ed25519 signature on `v*` tags. |
| Remote Ollama TLS | `ureq`/rustls with public roots, optional custom CA PEM, and optional mTLS client cert/key PEM | HTTPS works for local or remote Ollama without extra system packages, including private CAs and client certificates. |

The GTK crate has one main window, Settings, Setup, and insight dialogs.
`app.rs` owns widgets and spawns one background thread per check or Ollama action.
The thread sends events over an `mpsc` channel; a GLib timeout polls the channel on the main loop.
A generation number discards events from cancelled checks.

The check pipeline (`checker.rs`) follows upstream `Rewriter`:

1. Reject empty input and input above 6000 characters.
2. Mask protected spans with `{{n}}` placeholders (`protector.rs`).
3. Detect a non-English Fix draft and use the translation prompt (`language.rs`).
4. Build Fix or tone turns (`prompts.rs`).
5. Stream `/api/chat` from Ollama (`ollama.rs`).
6. Strip reasoning, wrappers, and tone labels; run the off-task guard (`fix_guard.rs`).
7. Restore placeholders; reject missing or duplicated placeholders.
8. Apply the upstream dash/emoji guards and compute the word diff (`diff.rs`).
9. Return text, segments, verdict, changed-word count, translation flag, latency, and model name.

Fix and translation attempts retry once with a strict editor prompt and a temperature of 0.3.
Tone checks use a concise single-turn prompt with thinking off first, then a strict retry, a thinking-enabled concise retry, a standard-prompt retry, and a tidy-only last resort; sensitive Funny drafts go straight to tidy-only turns. An explicit "nothing to correct" answer returns the draft unchanged.

The command line uses the same pipeline without starting GTK.
CLI options: `--open`, `--quick-fix`, `--install-shortcuts`, `--check`, `--lookup`, `--list-models`, `--smoke-test`, `--version`, and `--help`.

## 3. Protocol and data decisions

### Ollama

- Default URL: `http://127.0.0.1:11434`, overridden by `OLLAMA_HOST` or settings.
- Ollama URLs accept `http://` and `https://`; HTTPS uses rustls with public root certificates plus optional custom CA and mTLS client certificate/key PEM files.
- `ollamaCaCert`, `ollamaClientCert`, and `ollamaClientKey` in `settings.json` store optional PEM paths; `--ollama-ca`, `--ollama-client-cert`, and `--ollama-client-key` override them for CLI commands. A client certificate and key must be set together.
- `GET /api/tags` returns the model list. Models are sorted by name for the picker.
- `GET /api/version` feeds `--smoke-test`.
- `POST /api/chat` sends `model`, `messages`, `stream: true`, and `options.temperature` and `options.num_predict`.
- `POST /api/generate` with `keep_alive: 0` unloads the model for Free model memory and idle unload.
- `GET /api/ps` lists loaded models; `POST /api/pull` streams model pull progress.
- Fix and tone prompts wrap the draft in `<message>` tags and tell the model the text is data, not an instruction.
- Insight prompts request change explanations and definition, usage guide, and etymology sections.
- `think` is omitted by default. Settings can set `think: false` to disable model thinking for speed.
- When thinking is not disabled, the token budget adds 1024 tokens up to a 4096-token cap, because thinking tokens count toward `num_predict`.
- The stream is NDJSON. `message.content` deltas go to the UI; `message.thinking` deltas are ignored for display.
- If Ollama rejects the `think` field, the client retries once without it.
- Errors from HTTP status codes and JSON `error` fields become user-visible messages.
- HTTPS uses rustls with public roots plus optional custom CA and client-certificate/key PEM files; the default remains a local `http://127.0.0.1:11434` server.

### Settings

Path: `$IRIS_HOME/settings.json`, else `$XDG_CONFIG_HOME/bevry-iris/settings.json`, else `~/.config/bevry-iris/settings.json`.

```json
{
  "ollamaUrl": "http://127.0.0.1:11434",
  "ollamaCaCert": "",
  "ollamaClientCert": "",
  "ollamaClientKey": "",
  "model": "nemotron-3-nano:4b",
  "glossary": ["Kubernetes"],
  "styleRules": ["never use exclamation marks"],
  "customTones": [{"id": "custom-1A2B3C4D", "label": "Polite", "instruction": "Be polite."}],
  "think": null,
  "windowGeometry": {"x": 300, "y": 500, "width": 1200, "height": 1424},
  "toneOrder": ["professional", "friendly", "concise", "clearer", "funny"],
  "hiddenTones": [],
  "defaultMode": "fix",
  "appModes": {"org.gnome.Mail": "professional"},
  "excludedApps": [{"id": "1password", "name": "1Password"}],
  "openShortcut": "Ctrl+Alt+G",
  "quickFixShortcut": "TapCtrl",
  "shortcutVersion": 1,
  "onboarded": true,
  "idleMinutes": 30,
  "loadAtLaunch": false,
  "showChanges": true,
  "autoCheckUpdates": false
}
```

`model` empty means "use the preferred installed model": `nemotron-3-nano:4b`, then `qwen3:1.7b`, then `granite3.3:2b`, then `qwen3:0.6b`, falling back to the first sorted model.
`think` values are `null` (Ollama default), `false` (disable thinking), or `true`.
`windowGeometry` stores the main window's X11 root rectangle and is restored on the next launch, clamped to the current root size.
`toneOrder` and `hiddenTones` control the mode bar; `defaultMode` and `appModes` choose the starting tone.
`excludedApps` blocks Quick Fix for matching app ids, window classes, or AT-SPI app names; defaults include password managers.
`quickFixShortcut` defaults to `TapCtrl` (tap Ctrl twice). Other values are key chords such as `Ctrl+Alt+Shift+G`.
`shortcutVersion` is 1; older files are migrated once from the old `Ctrl+Alt+Shift+G` placeholder default to `TapCtrl`.
`openShortcut` is installed as a GNOME custom keybinding calling `iris --open`; `quickFixShortcut` is a GNOME keybinding when it is a chord, or the embedded GNOME Shell extension tap gesture when it is `TapCtrl`.
`loadAtLaunch` writes or removes `~/.config/autostart/bevry-iris.desktop`.

### Prompts and protection

- Fix prompts and built-in tone instructions are ported from `Sources/IrisCore/Prompts.swift`; the Ollama tone path adds the concise single-turn framing, sensitive Funny tidy rule, retries, and guard cleanup documented below.
- Placeholders use `{{n}}` with one-based indexes, matching upstream.
- Built-in patterns run in the upstream order: existing placeholders, fenced code, inline code, Slack tokens, URLs, emails, mentions, channels, emoji shortcodes, then the glossary.
- The glossary is case-sensitive and respects word boundaries.
- A shown placeholder must appear exactly once in the model answer. A missing or duplicated placeholder fails the check with `LostProtectedText`.
- The UI escapes all model text before setting Pango markup.

### UI and test seams

- Test hooks match upstream's `IRIS_*` seams: `IRIS_PREFILL` sets editor text, `IRIS_AUTOCHECK=1` starts a check on launch, and `IRIS_HOME` changes the settings directory.
- `IRIS_SKIP_SETUP=1` skips the setup wizard, `IRIS_OPEN_SETTINGS=1` opens Settings, `IRIS_OPEN_SETUP=1` opens Setup, and `IRIS_NO_TRAY=1` disables the tray.
- `IRIS_BACKEND=wayland` keeps the native Wayland backend and disables X11 position restore.
- `IRIS_EXIT_AFTER_MS` quits cleanly after the delay for headless UI smoke tests; `scripts/smoke-ui.sh` runs the main window, Settings, and Setup under Xvfb in CI, drives Check → Use, and rejects GTK warnings or panics.
- `IRIS_UI_TEST_FIX`/`IRIS_UI_TEST_FLOW` drive the mocked Check → Use assertion in `scripts/smoke-ui.sh` and the checked-result visual baseline; `IRIS_UI_TEST_HOLD=1` keeps that run open until `IRIS_EXIT_AFTER_MS` so it can be captured.
- `scripts/visual-ui.sh` pins Noto Sans 11, Adwaita, animations off, and the cairo renderer, then compares main, checked-result, Settings, and Setup screenshots with `scripts/visual-baselines/*.png` (ImageMagick RMSE at most 0.03) under a 1280x800 Xvfb screen. CI installs `ImageMagick` and `google-noto-sans-vf-fonts` and runs this suite after the smoke tests.
- Context menus and other popovers use the stock GTK theme. The app sets the GTK light color scheme and does not override popover CSS.
- Network calls go to the configured Ollama URL (HTTP or HTTPS), plus explicit update checks and downloads from GitHub with `curl` when requested or when automatic checks are enabled.
- `IRIS_UPDATE_BIN` overrides the binary installed by self-update in tests.
- Update commands `--check-update` and `--install-update` use the same release check and verification path as Settings › Updates; `--install-update` can also reinstall the current release.

## 4. Hard-won lessons and revisions

- **GTK4 instead of GPUI on Fedora.** Upstream GPUI targets macOS and Windows and expects the Swift `iris-brain` helper. Fedora has no Swift toolchain here. GTK4 is native on Fedora Workstation and has mature Rust bindings.
- **Ollama instead of bundled llama.cpp.** A native Linux `iris-brain` would need Swift plus a llama.cpp build and the Iris-trained models. Ollama gives a local server and model management, and the fork keeps the upstream prompt and protection rules.
- **Thinking models need budget.** Testing `qwen3` through Ollama showed that a small `num_predict` cap can be consumed by reasoning tokens before the answer starts. The client now adds thinking headroom when thinking is enabled.
- **Thinking default.** `think: false` made small `qwen3` answers worse in local tests. The default is `None` so the model keeps its normal behavior; the setting remains available for speed.
- **Small model quality and model guidance.** `qwen3:0.6b` only changed one word in a local test, while `granite3.3:2b` fixed the full sentence in 3.6 s but produced awkward terse-imperative output (`Help me with good English.`) and invented grammar labels in explanations. `short_english_request` deterministically repairs terse English requests (`help me good english` → `Help me improve my English.`), and explanation guards prevent invented changes. The Settings/Setup guidance, docs, and default model ranking now prefer `nemotron-3-nano:4b`, then `qwen3:1.7b`, then `granite3.3:2b`, before `qwen3:0.6b`; tiny 0.6B models remain too weak for reliable tone rewrites.
- **Tone prompting and retries.** Tone requests now start with a concise single user turn (no system role) that frames the draft as a rewrite task, asks to preserve first-person voice and opinions, and disables thinking first for thinking models so they do not drift into chat or rewrite opinions. A strict system turn remains the retry, followed by a thinking-enabled concise retry and a tidy-only last resort. Sensitive drafts in Funny mode (racism, discrimination, illness, death, apologies, complaints, and similar) use a dedicated tidy prompt instead of jokes, matching the upstream instruction that humor must not target sensitive topics.
- **UI interaction coverage.** `scripts/smoke-ui.sh` isolates D-Bus and `IRIS_HOME`, boots the main window, Settings, and Setup under Xvfb, and drives a Check → Use flow with `IRIS_UI_TEST_FIX`/`IRIS_UI_TEST_FLOW` to verify the editor receives the applied result.
- **Visual UI regression coverage.** `scripts/visual-ui.sh` captures the main window, a mocked checked result after Use, Settings, and Setup under Xvfb and compares them to checked-in PNG baselines with RMSE at most 0.03. Baselines are deterministic with pinned fonts, Adwaita, animations off, cairo rendering, and an isolated `IRIS_HOME`; local Fedora 45 runs and a clean `fedora:45` container both compared at RMSE 0.
- **Native Wayland without AT-SPI is scoped out.** Investigation of `org.freedesktop.portal.RemoteDesktop` v2 on GNOME 51 confirmed keyboard injection (`NotifyKeyboardKeycode`/`NotifyKeysym`) and device selection, but every RemoteDesktop session requires a desktop consent dialog (or a single-use restore token) and portal input cannot inspect field roles or detect password fields. Automating Ctrl+A/C/V through it would read secrets and needs manual approval each session, so apps without an editable AT-SPI interface keep the explicit clipboard fallback.
- **GNOME extension compatibility tests.** Pure helpers in `gtk/gnome-extension/gesture.js` cover the tap-twice Ctrl state machine, left/right Ctrl matching, the focus bridge, and the trigger marker; `gjs -m gtk/gnome-extension/gesture.test.mjs` runs in CI on Fedora 43, 44, and 45 (GNOME 49–51 era), while the Rust tests assert `metadata.json` declares GNOME Shell 45–51. Live Shell activation was verified on GNOME 51; older Shells share the same ESM extension API but are not live-login tested in headless CI.
- **UI automation on Xwayland.** GTK4 window updates are visible to `import -window <id>` after focus changes, and test hooks give stable screenshots without input injection.
- **Stock GTK menus.** Custom popover CSS caused an unreadable context menu and then a doubled border. The app now sets the GTK light color scheme, removes popover CSS, and lets GTK draw stock menus.
- **Window geometry on Wayland.** GNOME Wayland places new windows under the pointer and gives clients no position API. The app uses XWayland (`GDK_BACKEND=x11`) and saves the X11 root rectangle with `x11rb` on close. The next launch restores the rectangle and clamps it to the current root screen. Native Wayland cannot restore position.
- **Off-task guard on short imperatives.** "make me better english" caused models to answer about the text. Prompts now state that the message is data, the check retries once with a strict editor prompt, and a "nothing to correct" reply becomes an unchanged result.
- **Word insights.** Explain sends the draft, result, listed change pairs, and any selected sentence for focus; Word guide asks for definition, usage guide, and etymology as three sections, taking a word selected in the result first.
- **Grounded explanations.** Small models invented grammar labels and nonexistent removals when explaining `help me good english` (for example calling "help" a pronoun and "good" removed). The explain prompt now forbids unlisted changes, and `checker::explanation_is_grounded` requires every changed word to appear and rejects unlisted additions or removals. Ungrounded responses fall back to an exact deterministic change list, which still matches the diff on screen.
- **Selection-aware insights.** Selecting text in the result label takes priority for **Word guide** (falling back to an editor selection). **Explain** passes the selection as `<focus>` alongside the whole draft and result for context, grounds only against the changes touching that selection, and filters the deterministic fallback to the same subset. Diff markup inserts a space between adjacent strikethrough, normal, and added runs because Pango spans have no horizontal margin.
- **Tone output hygiene.** Small Ollama models treated tone prompts as chat, echoed `<message>`/`<response>` wrappers, repeated the whole rewrite, echoed literal `{{1}}` placeholder examples, leaked `/think`, or replied to first-person drafts in second person. Prompts no longer include literal placeholder examples or the terse-English Fix example (deterministic repair handles that case); cleaning strips wrapper elements, stray `/think`, duplicate copies, and invented placeholders while preserving the writer's own tags via protection. Chat/meta replies and perspective flips are rejected and retried through the tone fallback chain; if no tone attempt yields usable text, the final tidy fallback returns a corrected draft instead of a chat reply or off-task error.
- **Language check without Foundation.** Linux has no Apple NaturalLanguage framework, so `language.rs` uses script ratios plus small function-word lists for Hinglish, Spanish, French, German, and Portuguese.
- **Keep words.** After **Use**, edits to the editor are compared with the applied result; a restored changed word offers **Keep it** and adds the word to the glossary.
- **Quick Fix on Wayland.** XTest fake keys from XWayland do not reach XWayland windows under GNOME Wayland, even though the XTest extension is advertised. AT-SPI over D-Bus reads and replaces the focused editable text box for GTK, Qt, Chromium/Electron, and other accessible apps on both Wayland and XWayland. XTest remains the X11-session fallback, and the clipboard is the final fallback. AT-SPI `SetTextContents` is verified against the unchanged text before replacing; translations and heavy rewrites are never pasted in place. AT-SPI refuses password fields; the X11 XTest fallback cannot inspect field roles, so excluded apps cover password managers there.
- **Tap-twice Ctrl and Wayland app ids.** GNOME custom shortcuts cannot bind modifier-only taps, so an embedded GNOME Shell extension watches Ctrl taps and runs `iris --quick-fix`. It also writes the focused window's app id to `$XDG_RUNTIME_DIR/bevry-iris/focus-app`, which lets per-app tones and excluded apps handle native Wayland windows. Removing or changing the chord writes `tap-ctrl-enabled=off` so the extension keeps reporting focus without firing the tap gesture.
- **Self-update.** Releases publish `iris-linux-<arch>.tar.gz`, its `.sha256`, and its Ed25519 `.sig`. The Updates page and `--install-update` command download all three with `curl`, verify the Ed25519 signature against the embedded `RELEASE_PUBLIC_KEY` and the SHA-256 digest in Rust, unpack with `tar`, check the ELF header, and atomically rename the binary over `~/.local/bin/iris`. Restarting applies it; no password or package manager is needed. The private signing key lives only in the repository secret `IRIS_RELEASE_SIGNING_KEY`; the public key is `gtk/assets/iris-release-public.pem`.
- **Remote HTTPS Ollama.** `ureq`'s rustls-backed `tls` feature adds HTTPS with public root certificates and no OpenSSL build dependency. Optional custom CA certificates extend the public root store, and client certificate/key PEM files enable mTLS. A live probe against `https://example.com` reached HTTP and returned Example Domain's 404 page rather than a transport error. A local Python TLS server verified custom CA trust, mTLS with the required client certificate, and rejection when the CA or client certificate was missing.
- **GNOME Shell extension activation.** On GNOME 51 Wayland the running Shell does not discover a newly written user extension and its D-Bus `ReloadExtension` method has no handler (`Missing handler for DBus method ReloadExtension`). `install_gnome_shortcuts` therefore queues the UUID in `org.gnome.shell enabled-extensions` when immediate enable fails and tells the writer to log out and back in. The gesture detector is a pure module tested with `gjs -m`; the focused-app bridge and tap trigger need that re-login before live activation.
- **Flatpak packaging.** `com.bevry.iris.yml` builds `com.bevry.iris` against GNOME 51 with vendored Cargo crates from `flatpak/cargo-sources.json` and host clipboard tools through `flatpak-spawn --host`. Inside Flatpak, updates defer to `flatpak update`, GNOME shortcuts are installed from a host build, and accessibility follows the host desktop setting because the sandboxed `gsettings` cannot read host dconf. The build was verified locally with `flatpak-builder`, bundle install, `flatpak run --command=iris com.bevry.iris --version`, and `--check-update`.
- **Release architecture matrix.** The release workflow builds `iris-linux-x86_64.tar.gz` and `iris-linux-aarch64.tar.gz` on GitHub hosted x86_64 and arm64 runners, signs both, and publishes all `.tar.gz`, `.sha256`, and `.sig` assets.

## 5. Decision register

| Decision | Reason | Revisit when |
| --- | --- | --- |
| Fork under `bevry-vibes/iris` | Keeps the GitHub fork link to `imaxisXD/iris`. | Upstream asks for a rename or transfer. |
| Linux UI in Rust with GTK4 | Native Fedora toolkit and safe Rust. | GTK4 bindings block a needed feature or portability target. |
| Inference through Ollama HTTP | Local model management without Swift or custom llama.cpp builds. | A native llama.cpp backend or MLX port becomes a goal. |
| Default Ollama URL `http://127.0.0.1:11434` | Matches Ollama defaults. | Upstream Ollama changes its default or TLS becomes required. |
| Default `think` is `null` | Preserves model quality; user can disable thinking. | Defaults become too slow on common models. |
| Settings under `~/.config/bevry-iris` | XDG convention and separate from upstream Iris. | Settings migration into a shared Iris directory is needed. |
| X11 backend via XWayland | GNOME Wayland cannot position toplevel windows; X11 lets the app restore its display, position, and size. | GNOME adds a Wayland window placement protocol or the app targets pure Wayland. |
| Stock GTK menus and light color scheme | Stock widgets keep correct borders and behavior; the light scheme keeps text readable on the paper UI. | The app adopts a full libadwaita theme. |
| GNOME custom shortcuts plus embedded Iris Quick Fix extension | Key chords work through gsettings; the extension adds modifier-only tap-twice Ctrl and Wayland focused-app detection without blocking input globally. | XDG GlobalShortcuts supports modifier-only triggers and focused-app metadata, or the app stops targeting GNOME. |
| AT-SPI Quick Fix with XTest and clipboard fallbacks | AT-SPI works across Wayland and X11 apps that expose accessibility; XTest covers X11 sessions without accessibility; clipboard always works. | A focused-text portal or standard Linux accessibility replacement API replaces AT-SPI. |
| No portal keyboard automation for native Wayland apps without AT-SPI | RemoteDesktop portal input is role-blind (could read password fields) and requires per-session consent; the explicit clipboard fallback is safe. | A focused-text portal exposes field roles and persistent per-app grants. |
| Self-update verifies Ed25519 and SHA-256 and replaces `~/.local/bin/iris` | The detached Ed25519 signature authenticates the release archive with a key embedded in the app; SHA-256 catches corruption; no package manager password is needed. | Flatpak, distribution packages, or Sigstore keyless verification take over updates. |
| rustls HTTPS with custom CA and mTLS for remote Ollama | Pure-Rust TLS keeps Fedora packaging simple, protects remote Ollama traffic, and reads optional CA/client PEM files without extra system packages. | Encrypted PKCS#12 keys, hardware tokens, or system certificate-store integration becomes required. |
| Queue GNOME extension in `enabled-extensions` when Shell cannot hot-load it | GNOME 51 Wayland cannot activate a freshly copied extension until re-login; queuing makes the next login activate it automatically. | GNOME Shell adds a working extension reload D-Bus handler. |
| Flatpak manifest with vendored crates and host clipboard forwarding | Gives Fedora users a sandboxed install without host build dependencies; host-managed updates/extension installation are documented limits. | Iris is published on Flathub or the extension can be installed through Flatpak. |
| x86_64 and aarch64 release matrix | Both supported architectures get the same signed tarball layout. | GitHub removes arm64 hosted runners or another architecture is added. |
| New work under RPL-1.5, upstream under MIT | Respects the upstream MIT licence and Bevry's licence skill. | Upstream changes its licence or the fork is upstreamed. |

## 6. Open items

No pending functional items remain in the fork's scope. The previously listed items are explicitly closed as follows:

- **Native Wayland apps without an AT-SPI editable text interface** are a non-goal and stay on the explicit clipboard fallback. `xdg-desktop-portal` RemoteDesktop input is role-blind and requires per-session consent, so it is intentionally not wired in (see the decision register).
- **GNOME Shell 45–50 live activation and tap-twice gesture** are accepted under the compatibility verification scope: `metadata.json` declares GNOME Shell 45–51, `gjs` tests cover the gesture, trigger marker, and focus bridge on Fedora 43–45 (gjs 1.86, 1.88, 1.90), and live activation was verified on GNOME 51 (`iris-quickfix@bevry.org` ACTIVE, focus bridge updating `$XDG_RUNTIME_DIR/bevry-iris/focus-app`). Headless CI cannot log into older Shell sessions; the install path still queues newly written extensions for the next login on Wayland.
