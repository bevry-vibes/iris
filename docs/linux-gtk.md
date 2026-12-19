# Iris GTK on Fedora with Ollama

`gtk/` contains `iris-gtk`, a native GTK4 front end for Iris on Fedora Linux.
It uses Ollama as the local model backend and keeps the upstream macOS and Windows applications unchanged.

![Iris GTK window after a Fix check with Ollama](images/linux-gtk.png)

![Iris Settings with the Ollama server URL and model list](images/linux-gtk-settings.png)

![Iris setup wizard](images/linux-gtk-setup.png)

## Requirements

- Fedora Linux with GTK 4.20 or newer development packages (Fedora 45 ships GTK 4.24).
- Rust from [rustup.rs](https://rustup.rs). The repository `rust-toolchain.toml` pins Rust 1.100.0.
- A running Ollama server and at least one installed model.

## Install dependencies on Fedora

```bash
sudo dnf install gtk4-devel pkgconf-pkg-config gcc
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
```

Install Ollama if it is not installed, then start it and pull a model:

```bash
ollama serve
ollama pull granite3.3:2b
```

`granite3.3:2b`, `qwen3:1.7b`, and other instruction models work.
The app reads the installed model list from Ollama.
Open **Settings** to select the model, change the server URL, or refresh the list.

## Build and run

```bash
(cd gtk && cargo test)
scripts/build-linux-gtk.sh
scripts/install-linux-gtk.sh
iris-gtk
```

`scripts/build-linux-gtk.sh` builds the release binary, stages it in `dist/iris-gtk-linux-<arch>/`, and writes `dist/iris-gtk-linux-<arch>.tar.gz` with a `.sha256` file.
`scripts/install-linux-gtk.sh` installs the binary to `~/.local/bin/iris-gtk`, the desktop entry to `~/.local/share/applications/com.bevry.iris-gtk.desktop`, and the icon to the hicolor icon theme.
Set `PREFIX` or `XDG_DATA_HOME` to change the install locations.

## Use the window

- Add or paste text in the editor. Select part of the text first to check only that part; **Use** replaces the selection.
- Select **Fix** or a tone: **Professional**, **Friendly**, **Shorter**, **Clearer**, **Funny**, or a custom tone.
- Press **Fix and rewrite** or `Ctrl+Enter`. Press `Ctrl+R` to try again.
- Read the diff: removed words have a strike-through and added words are bold on pink.
- Press **Copy** to copy the answer, or **Use** to put it in the editor.
- Press **Explain** to see why each change was made and short word notes for the changed words.
- Press **Word guide** to look up a word or phrase: its definition, usage guide, and etymology. Select a word in the editor first to look it up directly.
- Press **Paste** to read text from the clipboard.
- When the draft is mostly another language (Hindi, Hinglish, Devanagari, Spanish, and others), **Fix** translates it to English and shows the original underneath.
- Press **Use** (after checking a selection, it replaces only that selection), then edit the text back. If you restore a word Iris changed, Iris asks **keep "word"?** and adds it to Words when you choose **Keep it**.

The **Menu** button in the title bar has the actions from the upstream menu-bar slip:

- **Check text** starts a check.
- **Quick Fix** reads the clipboard, fixes it, and puts the result back on the clipboard.
- **Free model memory** unloads the Ollama model.
- **Setup...** opens the first-run wizard again.
- **Settings** opens the settings pages.
- **Check for updates...** asks GitHub for the latest release of this fork.
- **About Iris** and **Quit Iris**.

A StatusNotifierItem tray icon appears when the desktop has an AppIndicator host (GNOME needs the AppIndicator extension).
Its menu has the same actions.
The app frees the model from Ollama memory after the idle time in General.

On first launch, **Set up Iris** has three steps: welcome, Ollama connection and model, and a practice sentence.

## Settings pages

Open **Settings** to change:

- **General**: starting tone, marked-up result or plain text, idle minutes, start at login, and update checks at launch.
- **Tones**: reorder tones, hide tones from the mode bar, add and remove custom tones, and edit style rules.
- **Words**: words and phrases Iris never changes.
- **Apps**: apps where Iris is turned off (password managers are on the list at start) and a starting tone for each app.
- **Shortcuts**: Open Iris and Quick Fix shortcuts, with **Install GNOME shortcuts** to register them as GNOME custom shortcuts.
- **Model & memory**: Ollama server URL, model list, **Disable model thinking**, loaded models, **Free model memory**, and **Pull a model**.
- **Updates**: check GitHub releases and read the upstream changelog.
- **Privacy** and **About**.

Settings are stored in `~/.config/bevry-iris-gtk/settings.json` (or under `$XDG_CONFIG_HOME`).
Iris remembers the main-window position and size in `windowGeometry` and restores them on the next launch, clamped to the current screen layout.
It uses the X11 backend through XWayland for this placement. Set `IRIS_GTK_BACKEND=wayland` to force native Wayland; window position restore is not available on Wayland.
Context menus use the stock GTK widgets and theme.

## Command line

The binary also runs without a display:

```bash
iris-gtk --open
iris-gtk --quick-fix
iris-gtk --smoke-test
iris-gtk --list-models
iris-gtk --check "hey team, i has a error in the deploy script" --mode fix
iris-gtk --check "hey team, i has a error in the deploy script" --mode fix --explain
iris-gtk --check "hey, can u look at the deploy" --mode professional --model qwen3:1.7b --json
iris-gtk --lookup serendipity
printf 'hey team, i has a error' | iris-gtk --check - --mode fix
```

The `--open` command opens the window or focuses the running window.
The `--quick-fix` command reads the clipboard, fixes it, writes the result back, and shows a notification when `notify-send` is available.

Options:

- `--mode <id>`: `fix`, `professional`, `friendly`, `concise`, `clearer`, `funny`, or a custom tone ID.
- `--model <name>`: overrides the model in `settings.json`.
- `--ollama-url <url>`: overrides the Ollama URL.
- `--explain`: with `--check`, explains each change and gives word notes.
- `--lookup <word>`: prints a definition, usage guide, and etymology for a word or phrase.
- `--json`: prints JSON for `--check`, `--lookup`, `--list-models`, and `--smoke-test`.

Environment variables:

- `OLLAMA_HOST`: default Ollama server when the settings file has no URL.
- `IRIS_OLLAMA_MODEL`: default model when the settings file has no model.
- `IRIS_GTK_HOME`: directory that holds `settings.json`, for tests.
- `IRIS_GTK_BACKEND=wayland`: use native Wayland instead of XWayland.
- `IRIS_GTK_NO_TRAY=1`: do not start the StatusNotifierItem tray.
- `IRIS_GTK_SKIP_SETUP=1`: skip the first-run setup wizard.
- `IRIS_GTK_PREFILL`: initial editor text, for tests.
- `IRIS_GTK_AUTOCHECK`: start a check at launch when set, for tests and screenshots.
- `IRIS_GTK_OPEN_SETTINGS`: open Settings at launch, for tests.
- `IRIS_GTK_OPEN_SETUP`: open Setup at launch, for tests.

## How it works

The `gtk/` crate has these modules:

- `app.rs` builds the GTK4 window, header menu, mode buttons, diff view, word-insight dialogs, idle timer, and tray polling.
- `settings_ui.rs` builds the nine Settings pages (General, Tones, Words, Apps, Shortcuts, Model & memory, Updates, Privacy, About).
- `setup_ui.rs` builds the three-step first-run wizard.
- `checker.rs` runs one check: protect, prompt, stream, restore, guard, and diff; it also runs change explanations and word lookups.
- `protector.rs` masks mentions, links, code, emails, emoji shortcodes, and glossary terms with `{{n}}` placeholders.
- `prompts.rs` holds the Fix, tone, translate, explanation, and word-guide prompts and the custom tones.
- `fix_guard.rs` cleans model wrappers, strips thinking blocks, rejects off-task answers, and judges Fix edits.
- `language.rs` detects non-English drafts for automatic translation.
- `learn.rs` detects words the writer puts back after applying a result.
- `diff.rs` computes the word diff, changed-word count, and changed-word pairs.
- `tones.rs` owns tone order, hidden tones, defaults, and per-app starting tones.
- `shortcuts.rs` parses shortcuts and installs GNOME custom shortcuts.
- `clipboard.rs` reads, writes, and notifies through `wl-clipboard`, `xsel`, or `xclip`.
- `tray.rs` provides the StatusNotifierItem menu through `ksni`.
- `updates.rs` checks the fork's GitHub releases on request.
- `ollama.rs` calls `/api/tags`, `/api/version`, `/api/ps`, `/api/chat`, `/api/generate`, and `/api/pull`.
- `settings.rs` reads and writes `settings.json` and the XDG autostart entry.
- `window_state.rs` reads and restores the main-window rectangle and the active X11 app through X11.

The rules follow the upstream Iris Swift and GPUI implementations.
The crate keeps the upstream MIT notice in the source comments.

The check retries once with a strict editor prompt when a model answers about the text instead of rewriting it, and accepts an explicit "nothing to correct" reply as unchanged.

The app sends text only to the Ollama server URL in the settings.
Protected spans are replaced with placeholders before the model sees the text.
If the model drops or duplicates a placeholder, Iris rejects the answer and keeps the draft.

## Limits

- Native Wayland blocks global keyboard grabs and active-window text capture. The GTK app uses XWayland for window position, per-app detection, and global shortcuts. Quick Fix reads and writes the clipboard, so copy the text first and paste the result after.
- Per-app starting tones and excluded apps match the focused window class of X11 and XWayland apps. Native Wayland windows may not report a class to X11.
- GNOME custom shortcuts are registered through `gsettings` by the **Install GNOME shortcuts** button and call `iris-gtk --open` and `iris-gtk --quick-fix`. Keyboard focus is never read from password fields.
- The GNOME top bar shows the tray icon only with an AppIndicator extension. The header **Menu** button always has the same actions.
- The GTK app talks to an HTTP Ollama URL. Use the local default URL or a plain HTTP URL on your network.
- Input is limited to 6000 characters per check, matching upstream Iris.
- Update checks open a release link. The app does not self-update.
- The selected Ollama model controls the quality of the fix, rewrite, explanation, translation, and word guide. Small models can make small or incorrect edits.
