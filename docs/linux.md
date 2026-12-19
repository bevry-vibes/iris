# Iris on Fedora with Ollama

`gtk/` contains `iris`, a native GTK4 front end for Iris on Fedora Linux.
It uses Ollama as the local model backend and keeps the upstream macOS and Windows applications unchanged.

![Iris window after a Fix check with Ollama](images/linux.png)

![Iris Settings with the Ollama server URL and model list](images/linux-settings.png)

![Iris setup wizard](images/linux-setup.png)

## Requirements

- Fedora Linux with GTK 4.20 or newer development packages (Fedora 45 ships GTK 4.24).
- Rust from [rustup.rs](https://rustup.rs). The repository `rust-toolchain.toml` pins Rust 1.100.0.
- A running Ollama server and at least one installed model.
- For direct focused-app Quick Fix and Wayland app detection: accessibility enabled. Setup and Settings › Shortcuts have an **Enable accessibility** button.
- For the default tap-twice Ctrl Quick Fix trigger and native Wayland app detection: GNOME Shell 45 through 51 with the **Iris Quick Fix** extension installed by **Install GNOME shortcuts**.
- Optional for local UI tests: `xorg-x11-server-Xvfb`, `dbus-daemon`, `ImageMagick`, and `google-noto-sans-vf-fonts` (the visual suite pins Noto Sans 11).

## Install dependencies on Fedora

```bash
sudo dnf install gtk4-devel pkgconf-pkg-config gcc curl tar gzip
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
```

Install Ollama if it is not installed, then start it and pull a model:

```bash
ollama serve
ollama pull nemotron-3-nano:4b
# or, for a faster smaller model:
ollama pull qwen3:1.7b
```

`nemotron-3-nano:4b` is recommended for reliable tone rewrites and explanations, especially on personal or sensitive drafts. `qwen3:1.7b` is a faster lightweight option. Tiny `qwen3:0.6b` is too weak for dependable tone rewrites: it may leave drafts nearly unchanged, fix only some typos, or miss the requested tone, so Iris prefers larger known models when no model is explicitly selected.
The app reads the installed model list from Ollama.
Open **Settings** to select the model, change the server URL, or refresh the list.

Optional desktop tools:

- `wl-clipboard` on Wayland or `xsel` / `xclip` on X11 for the clipboard Quick Fix fallback.
- `libnotify` (`notify-send`) for desktop notifications.

## Build and run

```bash
(cd gtk && cargo test)
scripts/build-linux.sh
scripts/install-linux.sh
iris
```

`scripts/build-linux.sh` builds the release binary, stages it in `dist/iris-linux-<arch>/`, and writes `dist/iris-linux-<arch>.tar.gz` with a `.sha256` file.
`scripts/install-linux.sh` installs the binary to `~/.local/bin/iris`, the desktop entry to `~/.local/share/applications/com.bevry.iris.desktop`, and the icon to the hicolor icon theme.
Set `PREFIX` or `XDG_DATA_HOME` to change the install locations.
After installing or rebuilding locally, restart any running `iris` window or Flatpak instance so the live process loads the new binary (and refresh a `~/.local/bin/iris` symlink if you use one rather than copying the binary).
Run the headless UI smoke suite with `xvfb-run -a scripts/smoke-ui.sh` and the screenshot regression suite with `xvfb-run -a -s '-screen 0 1280x800x24' scripts/visual-ui.sh`. After an intentional UI change, recompute the checked-in baselines with `IRIS_UPDATE_VISUAL=1 xvfb-run -a -s '-screen 0 1280x800x24' scripts/visual-ui.sh` and inspect the updated PNGs under `scripts/visual-baselines/`.

The `release` GitHub Actions workflow builds Linux tarballs for x86_64 and aarch64 on tags matching `v*`, signs each tarball with Ed25519 (`openssl pkeyutl`), verifies it against `gtk/assets/iris-release-public.pem`, and attaches every `.tar.gz`, `.tar.gz.sha256`, and `.tar.gz.sig` file to the GitHub release. The private key is stored only in the repository secret `IRIS_RELEASE_SIGNING_KEY`.

## Flatpak

The repository root contains `com.bevry.iris.yml` and `com.bevry.iris.metainfo.xml`.
The manifest builds against `org.gnome.Platform//51` with `/usr/lib/sdk/rust-stable/bin` and vendored Cargo sources in `flatpak/cargo-sources.json` (regenerate with `python3 scripts/generate-flatpak-sources.py` after changing `gtk/Cargo.lock`). Clipboard commands are forwarded to the host with `flatpak-spawn --host`.

Install Flatpak and `flatpak-builder` on Fedora, add Flathub, and build:

```bash
sudo dnf install flatpak flatpak-builder
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install flathub org.gnome.Platform//51 org.gnome.Sdk//51 org.freedesktop.Sdk.Extension.rust-stable//26.08
flatpak-builder --user --force-clean --repo=flatpak-repo flatpak-build com.bevry.iris.yml
flatpak build-bundle flatpak-repo iris.flatpak com.bevry.iris
flatpak install --user ./iris.flatpak
flatpak run com.bevry.iris
```

Flatpak app ID: `com.bevry.iris`.
Inside the sandbox the command is still `iris`, settings live under `~/.var/app/com.bevry.iris/config/bevry-iris/settings.json`, and Clipboard Quick Fix uses the host's `wl-clipboard`, `xsel`, or `xclip` through `flatpak-spawn --host`.

Flatpak limits:

- Updates are managed by Flatpak: use `flatpak update com.bevry.iris`. **Install update** and `--install-update` explain this instead of replacing files inside the sandbox.
- GNOME shortcuts and the Iris Quick Fix extension cannot be installed from inside the sandbox. Install them from a host build with `iris --install-shortcuts`, or copy the bundled extension files from `/app/share/com.bevry.iris/gnome-extension` into the host's `~/.local/share/gnome-shell/extensions/iris-quickfix@bevry.org/`.
- Accessibility is controlled by the host desktop; enable it in GNOME Settings or with host Iris. AT-SPI reads the focused text box through the shared accessibility bus when it is enabled.
- Clipboard Quick Fix needs `wl-clipboard` (Wayland) or `xsel`/`xclip` (X11) installed on the host, because the sandbox forwards clipboard commands through `flatpak-spawn --host` so the selection owner survives after the sandboxed CLI exits.
- XDG autostart written inside the sandbox is app-local; start Iris through Flatpak instead of the host Settings autostart toggle.
- Custom HTTPS CA and client-certificate/key PEM files must be placed where the sandbox can read them, for example under `~/.var/app/com.bevry.iris/config/`.

## Use the window

- Add or paste text in the editor. Select part of the text first to check only that part; **Use** replaces the selection.
- Select **Fix** or a tone: **Professional**, **Friendly**, **Shorter**, **Clearer**, **Funny**, or a custom tone.
- Press **Fix and rewrite** or `Ctrl+Enter`. Press `Ctrl+R` to try again. Terse English requests such as `help me good english` are repaired to `Help me improve my English.` Funny only tidies sensitive drafts (for example racism, discrimination, illness, or complaints) instead of adding jokes, and a tidy fallback prevents chat replies or off-task errors on hard tone prompts.
- Read the diff: removed words have a strike-through, added words are bold on pink, and extra spacing separates removed, normal, and added runs so replacements are easier to read.
- Press **Copy** to copy the answer, or **Use** to put it in the editor.
- Press **Explain** to see why each change was made and short word notes for the changed words. If you select a sentence in the result first, the whole draft and result are still sent for context, but the request and deterministic fallback focus only on the selected sentence. If the model claims an unlisted word was added or removed, Iris shows an exact change list from the diff instead of the hallucinated explanation.
- Press **Word guide** to look up a word or phrase: its definition, usage guide, and etymology. Select a word in the result first to look it up directly; otherwise a selection in the editor is used.
- Press **Paste** to read text from the clipboard.
- When the draft is mostly another language (Hindi, Hinglish, Devanagari, Spanish, and others), **Fix** translates it to English and shows the original underneath.
- Press **Use** (after checking a selection, it replaces only that selection), then edit the text back. If you restore a word Iris changed, Iris asks **keep "word"?** and adds it to Words when you choose **Keep it**.

The **Menu** button in the title bar has the actions from the upstream menu-bar slip:

- **Check text** starts a check.
- **Quick Fix** reads the selected text or the whole focused text box through AT-SPI accessibility when it is enabled, fixes it, and replaces it in place. If the focused app does not expose an accessible text box, it falls back to the clipboard.
- **Free model memory** unloads the Ollama model.
- **Setup...** opens the first-run wizard again.
- **Settings** opens the settings pages.
- **Check for updates...** asks GitHub for the latest release of this fork.
- **About Iris** and **Quit Iris**.

A StatusNotifierItem tray icon appears when the desktop has an AppIndicator host (GNOME needs the AppIndicator extension).
Its menu has the same actions.
The app frees the model from Ollama memory after the idle time in General.

On first launch, **Set up Iris** has three steps: welcome with the **Enable accessibility** button, Ollama connection and model, and a practice sentence.

## Quick Fix

Quick Fix fixes the selected text, or the whole focused text box, with the **Fix** prompt:

1. **AT-SPI accessibility** reads the focused editable text box and its selection. It works for X11, XWayland, and native Wayland apps that expose their accessibility tree (GTK, Qt, Chromium/Electron apps with accessibility enabled, and others).
2. **XTest** is a fallback for X11 sessions without accessibility. GNOME Wayland blocks XTest input injection to XWayland apps, so it is skipped on Wayland sessions.
3. **Clipboard** is the final fallback: copy the text first, run Quick Fix, then paste the result. Iris intentionally does not automate copy/paste with `xdg-desktop-portal` RemoteDesktop input because that portal cannot check whether focus is a password field and requires a desktop permission prompt for each session.

Safety rules match upstream Iris:

- Unchanged text is left alone and says **No changes needed.**
- A translation or a large rewrite is not pasted in place. The result goes to the clipboard with a **Review before replacing** notice.
- Replacement happens only if the same field is still focused and its text has not changed; otherwise the result goes to the clipboard.
- Password fields are never read through accessibility. Apps in **Settings › Apps** (password managers by default) are skipped before any text is read on every path.

The default Quick Fix trigger is **TapCtrl**: tap the left or right Ctrl key twice (each tap under 300 ms, the second within 400 ms of the first release).
**Settings › Shortcuts › Install GNOME shortcuts** installs the embedded `iris-quickfix@bevry.org` GNOME Shell extension that watches for this gesture and writes the focused window's app id so per-app tones and excluded apps work on native Wayland too.
It also registers `iris --open` as a GNOME custom shortcut.
You can replace `TapCtrl` with a key chord such as `Ctrl+Alt+Shift+G`; the extension then leaves the tap gesture idle while continuing to report the focused app.
Run `iris --install-shortcuts` to do the same from a terminal.

## HTTPS certificates

For a remote HTTPS Ollama server with a private CA or mTLS:

- In **Settings › Model & memory**, set **Custom CA certificate** to the CA PEM file and/or set both **Client certificate** (chain PEM) and **Client private key** (PEM).
- Or pass `--ollama-ca`, `--ollama-client-cert`, and `--ollama-client-key` to any CLI command.
- A client certificate and key must be provided together. Invalid, missing, or unreadable PEM files fail with an Ollama TLS error.

## Settings pages

Open **Settings** to change:

- **General**: starting tone, marked-up result or plain text, idle minutes, start at login, and update checks at launch.
- **Tones**: reorder tones, hide tones from the mode bar, add and remove custom tones, and edit style rules.
- **Words**: words and phrases Iris never changes.
- **Apps**: apps where Iris is turned off (password managers are on the list at start) and a starting tone for each app.
- **Shortcuts**: Open Iris and Quick Fix triggers, **Enable accessibility**, and **Install GNOME shortcuts**.
- **Model & memory**: Ollama server URL, HTTP/HTTPS, custom CA certificate and mTLS client certificate/key PEM paths, model list, **Disable model thinking**, loaded models, **Free model memory**, and **Pull a model**.
- **Updates**: check GitHub releases, **Install update** when a signed Linux package with a SHA-256 checksum is attached, and read the upstream changelog.
- **Privacy** and **About**.

Settings are stored in `~/.config/bevry-iris/settings.json` (or under `$XDG_CONFIG_HOME`).
Iris remembers the main-window position and size in `windowGeometry` and restores them on the next launch, clamped to the current screen layout.
It uses the X11 backend through XWayland for this placement. Set `IRIS_BACKEND=wayland` to force native Wayland; window position restore is not available on Wayland.
Context menus use the stock GTK widgets and theme.

**Install update** downloads the release tarball, its Ed25519 `.sig` signature, and its `.sha256` checksum from GitHub, verifies both in Rust, unpacks the archive with `tar`, and atomically replaces `~/.local/bin/iris`.
Restart Iris after installing.
If a release has no signed and checksummed Linux package for the current architecture, the Updates page shows the release link instead. Flatpak builds update through Flatpak rather than installing over the sandbox.

## Command line

The binary also runs without a display:

```bash
iris --open
iris --quick-fix
iris --install-shortcuts
iris --check-update
iris --install-update
iris --smoke-test
iris --list-models
iris --check "hey team, i has a error in the deploy script" --mode fix
iris --check "hey team, i has a error in the deploy script" --mode fix --explain
iris --check "hey, can u look at the deploy" --mode professional --model qwen3:1.7b --json
iris --lookup serendipity
printf 'hey team, i has a error' | iris --check - --mode fix
```

The `--open` command opens the window or focuses the running window.
The `--quick-fix` command fixes the focused text box when accessibility is on, or the clipboard otherwise, and shows a notification when `notify-send` is available.
The `--install-shortcuts` command writes and enables the Iris Quick Fix GNOME Shell extension and installs the configured GNOME shortcuts. On Wayland, GNOME Shell does not discover a newly installed extension until the next login, so the command queues it in `org.gnome.shell enabled-extensions` and asks for a logout and login.
The `--check-update` command asks GitHub for the latest fork release and prints whether a newer release exists.
The `--install-update` command downloads the latest Linux release tarball, its Ed25519 `.sig` signature, and its `.sha256` checksum, verifies both, and installs the binary into `~/.local/bin/iris` (or `IRIS_UPDATE_BIN`). It can also reinstall the current release.

Options:

- `--mode <id>`: `fix`, `professional`, `friendly`, `concise`, `clearer`, `funny`, or a custom tone ID.
- `--model <name>`: overrides the model in `settings.json`.
- `--ollama-url <url>`: overrides the Ollama URL.
- `--ollama-ca <path>`: PEM CA certificate for a private or self-signed HTTPS Ollama server.
- `--ollama-client-cert <path>`: PEM client certificate chain for Ollama mTLS.
- `--ollama-client-key <path>`: PEM client private key for Ollama mTLS.
- `--explain`: with `--check`, explains each change and gives word notes.
- `--lookup <word>`: prints a definition, usage guide, and etymology for a word or phrase.
- `--json`: prints JSON for `--check`, `--lookup`, `--list-models`, `--smoke-test`, `--check-update`, and `--install-update`.

Environment variables:

- `OLLAMA_HOST`: default Ollama server when the settings file has no URL.
- `IRIS_OLLAMA_MODEL`: default model when the settings file has no model.
- `IRIS_HOME`: directory that holds `settings.json`, for tests.
- `IRIS_UPDATE_BIN`: override the binary installed by **Install update** or `--install-update`, for tests.
- `IRIS_BACKEND=wayland`: use native Wayland instead of XWayland.
- `IRIS_NO_TRAY=1`: do not start the StatusNotifierItem tray.
- `IRIS_SKIP_SETUP=1`: skip the first-run setup wizard.
- `IRIS_PREFILL`: initial editor text, for tests.
- `IRIS_AUTOCHECK`: start a check at launch when set, for tests and screenshots.
- `IRIS_OPEN_SETTINGS`: open Settings at launch, for tests.
- `IRIS_OPEN_SETUP`: open Setup at launch, for tests.
- `IRIS_EXIT_AFTER_MS=<ms>`: quit cleanly after the delay and print `UI smoke test finished`, for headless UI tests.
- `IRIS_UI_TEST_FIX`: mocked fixed text for the Check → Use UI test flow.
- `IRIS_UI_TEST_FLOW=1`: click Check, wait for the mocked result, click Use, and verify the editor.
- `IRIS_UI_TEST_HOLD=1`: keep the mocked Check → Use run open until `IRIS_EXIT_AFTER_MS` so tests can screenshot the checked result.

## How it works

The `gtk/` crate has these modules:

- `app.rs` builds the GTK4 window, header menu, mode buttons, diff view, word-insight dialogs, idle timer, and tray polling.
- `settings_ui.rs` builds the nine Settings pages (General, Tones, Words, Apps, Shortcuts, Model & memory, Updates, Privacy, About).
- `setup_ui.rs` builds the three-step first-run wizard, including the accessibility button.
- `checker.rs` runs one check: protect, prompt, stream, restore, guard, and diff; it also runs change explanations and word lookups.
- `protector.rs` masks mentions, links, code, emails, emoji shortcodes, and glossary terms with `{{n}}` placeholders.
- `prompts.rs` holds the Fix, tone, translate, explanation, and word-guide prompts and the custom tones.
- `fix_guard.rs` cleans model wrappers, strips thinking blocks, rejects off-task answers, and judges Fix edits.
- `language.rs` detects non-English drafts for automatic translation.
- `learn.rs` detects words the writer puts back after applying a result.
- `diff.rs` computes the word diff, changed-word count, and changed-word pairs.
- `tones.rs` owns tone order, hidden tones, defaults, and per-app starting tones.
- `shortcuts.rs` parses shortcuts and the TapCtrl trigger, installs GNOME custom shortcuts, and writes the embedded GNOME Shell extension.
- `gnome-extension/` holds the Iris Quick Fix GNOME Shell extension (`extension.js`, `metadata.json`, pure `gesture.js`, and `gesture.test.mjs`) that detects tap-twice Ctrl and writes the focused app id for Wayland. `gesture.js` also holds the pure focus-bridge app id selection and trigger-marker parsing. Run the tests with `gjs -m gtk/gnome-extension/gesture.test.mjs`; CI runs them on Fedora 43, 44, and 45, and the Rust tests assert `metadata.json` covers GNOME Shell 45–51.
- `scripts/smoke-ui.sh` boots the main window, Settings, and Setup under a headless display (Xvfb in CI), runs a Check → Use interaction flow, isolates its D-Bus session and config, and fails on GTK warnings or panics.
- `scripts/visual-ui.sh` captures the main window, the checked result after Use, Settings, and Setup under Xvfb with pinned fonts and compares them with `scripts/visual-baselines/*.png` using ImageMagick RMSE (threshold 0.03).
- `accessibility.rs` reads and replaces focused text through AT-SPI over D-Bus, skips password fields and excluded apps, and checks that the field is unchanged before replacing.
- `focus.rs` chooses AT-SPI, the X11 XTest fallback, or the clipboard fallback.
- `clipboard.rs` reads, writes, and notifies through `wl-clipboard`, `xsel`, or `xclip`.
- `tray.rs` provides the StatusNotifierItem menu through `ksni`.
- `updates.rs` checks the fork's GitHub releases, verifies the Ed25519 signature against the embedded `RELEASE_PUBLIC_KEY`, verifies SHA-256 checksums, and atomically installs the Linux package.
- `ollama.rs` calls `/api/tags`, `/api/version`, `/api/ps`, `/api/chat`, `/api/generate`, and `/api/pull`.
- `settings.rs` reads and writes `settings.json` and the XDG autostart entry.
- `window_state.rs` reads and restores the main-window rectangle, reads the extension's focused-app file, and reads the active X11 app through X11.

The rules follow the upstream Iris Swift and GPUI implementations.
The crate keeps the upstream MIT notice in the source comments.

The check retries with a strict editor prompt when a model answers about the text instead of rewriting it; tone checks also try concise single-turn and thinking-aware retries plus a tidy fallback, and accept an explicit "nothing to correct" reply as unchanged.

The app sends text only to the Ollama server URL in the settings.
Protected spans are replaced with placeholders before the model sees the text.
If the model drops or duplicates a placeholder, Iris rejects the answer and keeps the draft.

## Limits

- AT-SPI direct Quick Fix needs accessibility enabled and an app that exposes an editable text interface. Some native Wayland apps and games expose no accessible text box; those fall back to the clipboard. The `org.freedesktop.portal.RemoteDesktop` v2 input portal on GNOME 51 cannot inspect field roles (so it cannot avoid password fields) and asks for permission each session, so Iris does not use it to automate copy/paste.
- XTest synthetic keys do not work for XWayland apps under GNOME Wayland; XTest is only used on X11 sessions. X11 XTest cannot tell a password field from a normal field, so keep password managers in **Settings › Apps** on X11 sessions without accessibility.
- Tap-twice Ctrl and native Wayland focused-app detection need the Iris Quick Fix GNOME Shell extension (GNOME Shell 45–51). Without it, per-app tones and excluded apps match X11/XWayland window classes and AT-SPI application names.
- Per-app tones and excluded apps match app ids, window classes, or AT-SPI application names.
- GNOME custom shortcuts and the extension are installed by the **Install GNOME shortcuts** button or `iris --install-shortcuts`. On GNOME Wayland the running Shell cannot load a freshly written extension; it is queued in `org.gnome.shell enabled-extensions`, so log out and back in once to activate tap-twice Ctrl and action the focused-app bridge. The gesture, focus-bridge, and trigger-marker helpers are covered by `gjs` tests on Fedora 43–45 (GNOME 49–51), and `metadata.json` declares GNOME Shell 45–51; live Shell activation has been verified on GNOME 51 and requires that re-login.
- The GNOME top bar shows the tray icon only with an AppIndicator extension. The header **Menu** button always has the same actions.
- The GTK app talks to an HTTP or HTTPS Ollama URL. HTTPS uses `ureq` with rustls and public root certificates. Private/self-signed CAs and client-certificate (mTLS) authentication are supported with PEM files in Settings › Model & memory or `--ollama-ca`, `--ollama-client-cert`, and `--ollama-client-key`. Private keys are read from disk and never copied into settings. Flatpak builds can only read PEM files inside the sandbox, such as files placed under `~/.var/app/com.bevry.iris/config/`.
- Input is limited to 6000 characters per check, matching upstream Iris.
- Update checks and installs contact GitHub only when you ask (or launch with automatic checks on). Self-update needs a release with matching Linux tarball, `.sig`, and `.sha256` assets for x86_64 or aarch64; otherwise it shows the release link.
- The selected Ollama model controls the quality of the fix, rewrite, explanation, translation, and word guide. Small models can make small or incorrect edits.
