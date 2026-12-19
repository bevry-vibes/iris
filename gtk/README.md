# Iris GTK

`iris-gtk` is the Fedora Linux front end for Iris.
It uses GTK4 for the interface and Ollama for local model inference.

See [docs/linux-gtk.md](../docs/linux-gtk.md) for install, build, settings, and command-line usage.

## Layout

- `src/main.rs`: CLI flags and GTK application start.
- `src/app.rs`: GTK window, header menu, mode bar, diff view, word-insight dialogs, idle timer, and background threads.
- `src/settings_ui.rs`: General, Tones, Words, Apps, Shortcuts, Model & memory, Updates, Privacy, and About pages.
- `src/setup_ui.rs`: three-step first-run setup wizard.
- `src/checker.rs`: protect, prompt, Ollama chat, restore, guard, diff, explanation, and word-guide pipeline.
- `src/ollama.rs`: Ollama HTTP/HTTPS client for tags, version, chat, generate, pull, and running models.
- `src/protector.rs`: protected-span masker and restorer.
- `src/prompts.rs`: Fix, tone, translate, explain, and word-guide prompts.
- `src/fix_guard.rs`: answer cleanup, off-task guard, and Fix verdict.
- `src/language.rs`: non-English draft detection.
- `src/learn.rs`: detects words put back after applying a result.
- `src/diff.rs`: word diff, changed-word count, and changed-word pairs.
- `src/tones.rs`: tone order, hidden tones, defaults, and per-app starting tones.
- `src/shortcuts.rs`: shortcut and TapCtrl trigger parsing, GNOME custom shortcut registration, and embedded GNOME Shell extension install.
- `gnome-extension/`: Iris Quick Fix GNOME Shell extension for tap-twice Ctrl and focused-app detection on Wayland, with pure `gesture.js` and `gesture.test.mjs` (`gjs -m gtk/gnome-extension/gesture.test.mjs`).
- `src/accessibility.rs`: AT-SPI reading and replacing of the focused text box, skipping password fields and excluded apps.
- `src/focus.rs`: chooses AT-SPI, X11 XTest fallback, or clipboard fallback for Quick Fix.
- `src/clipboard.rs`: clipboard tools and notifications for Quick Fix.
- `src/tray.rs`: StatusNotifierItem tray menu.
- `src/updates.rs`: release checks, Ed25519 signature and SHA-256 verification, and atomic Linux binary install.
- `src/settings.rs`: `settings.json`, autostart entry, and settings defaults.
- `src/window_state.rs`: X11 window rectangle restore and active-app detection through the extension focus file, X11, and AT-SPI.
- `src/style.css`: risograph paper and pink styling.
- `assets/com.bevry.iris-gtk.desktop`: desktop entry.

## Commands

```bash
cargo test --locked
cargo build --release --locked
../scripts/build-linux-gtk.sh
```

Test hooks:

- `IRIS_GTK_PREFILL` fills the editor at launch.
- `IRIS_GTK_AUTOCHECK=1` starts a check at launch.
- `IRIS_GTK_HOME` changes the settings directory.
- `IRIS_GTK_SKIP_SETUP=1` skips the setup wizard.
- `IRIS_GTK_OPEN_SETTINGS=1` opens Settings at launch.
- `IRIS_GTK_OPEN_SETUP=1` opens Setup at launch.
- `IRIS_GTK_NO_TRAY=1` disables the tray.
- `IRIS_GTK_BACKEND=wayland` forces the native Wayland backend.
- `IRIS_UPDATE_BIN` overrides the binary installed by self-update.
