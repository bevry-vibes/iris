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
- direct replacement in a native Wayland window, because Wayland blocks global key injection;
- installing new models without Ollama.

## 2. Architecture

| Part | Choice | Reason |
| --- | --- | --- |
| Upstream macOS app | Swift, MLX, GPUI | Inherited unchanged from `imaxisXD/iris`. |
| Upstream Windows app | Rust GPUI with Swift `iris-brain` and llama.cpp | Inherited unchanged from `imaxisXD/iris`. |
| Fedora Linux app | Rust crate `gtk/` (`iris-gtk`) with `gtk4-rs` | GTK4 is native on Fedora and avoids the macOS/Windows-only GPUI brain. |
| Fedora inference | Ollama HTTP API at the configured URL | Ollama provides local model management and a stable chat API on Fedora without a Swift toolchain. |
| HTTP client | `ureq` with `serde_json` | Small blocking client for local HTTP and streaming NDJSON. |
| Fedora packaging | `scripts/build-linux-gtk.sh`, `scripts/install-linux-gtk.sh`, desktop entry | Mirrors the upstream script style and the Bevry build skill. |
| CI | `.github/workflows/linux-gtk.yml` on `fedora:45` | Checks tests, release build, and binary smoke checks on the target distribution. |
| Settings UI | `settings_ui.rs` with a sidebar and nine pages | Matches the upstream Settings topics on GTK4. |
| Setup wizard | `setup_ui.rs` three-step wizard | Covers first-run Ollama connection, model choice, and practice. |
| Insights | `Explain` and `Word guide` dialogs plus CLI flags | Explains changes and gives definitions, usage guidance, and etymology through Ollama. |
| Language | `language.rs` detection with `Prompts::translate_turns` | Sends non-English drafts through the upstream translation flow. |
| Shortcuts | GNOME custom shortcuts through `gsettings` and `shortcuts.rs` | Works on GNOME Wayland without global key injection. |
| Quick Fix | `clipboard.rs` plus `iris-gtk --quick-fix` | Works across apps through the clipboard; native Wayland blocks direct paste injection. |
| Tray and menu | `ksni` StatusNotifierItem and the header Menu button | Provides the upstream menu actions; GNOME needs an AppIndicator extension for the tray icon. |
| Updates | `updates.rs` checking the fork's GitHub releases | Shows a release link; does not self-update. |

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

A failed guard attempt retries once with a strict editor prompt and a temperature of 0.3.
An explicit "nothing to correct" answer returns the draft unchanged.

The command line uses the same pipeline without starting GTK.
CLI options: `--open`, `--quick-fix`, `--check`, `--lookup`, `--list-models`, `--smoke-test`, `--version`, and `--help`.

## 3. Protocol and data decisions

### Ollama

- Default URL: `http://127.0.0.1:11434`, overridden by `OLLAMA_HOST` or settings.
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
- The client speaks plain HTTP. The documented setup uses a local URL.

### Settings

Path: `$IRIS_GTK_HOME/settings.json`, else `$XDG_CONFIG_HOME/bevry-iris-gtk/settings.json`, else `~/.config/bevry-iris-gtk/settings.json`.

```json
{
  "ollamaUrl": "http://127.0.0.1:11434",
  "model": "granite3.3:2b",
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
  "quickFixShortcut": "Ctrl+Alt+Shift+G",
  "onboarded": true,
  "idleMinutes": 30,
  "loadAtLaunch": false,
  "showChanges": true,
  "autoCheckUpdates": false
}
```

`model` empty means "use the first installed Ollama model".
`think` values are `null` (Ollama default), `false` (disable thinking), or `true`.
`windowGeometry` stores the main window's X11 root rectangle and is restored on the next launch, clamped to the current root size.
`toneOrder` and `hiddenTones` control the mode bar; `defaultMode` and `appModes` choose the starting tone.
`excludedApps` blocks Quick Fix for matching window classes; defaults include password managers.
`openShortcut` and `quickFixShortcut` are installed as GNOME custom shortcuts that call `iris-gtk --open` and `iris-gtk --quick-fix`.
`loadAtLaunch` writes or removes `~/.config/autostart/bevry-iris-gtk.desktop`.

### Prompts and protection

- Fix prompt and tone instructions are ports of `Sources/IrisCore/Prompts.swift`.
- Placeholders use `{{n}}` with one-based indexes, matching upstream.
- Built-in patterns run in the upstream order: existing placeholders, fenced code, inline code, Slack tokens, URLs, emails, mentions, channels, emoji shortcodes, then the glossary.
- The glossary is case-sensitive and respects word boundaries.
- A shown placeholder must appear exactly once in the model answer. A missing or duplicated placeholder fails the check with `LostProtectedText`.
- The UI escapes all model text before setting Pango markup.

### UI and test seams

- Test hooks match upstream's `IRIS_*` seams: `IRIS_GTK_PREFILL` sets editor text, `IRIS_GTK_AUTOCHECK=1` starts a check on launch, and `IRIS_GTK_HOME` changes the settings directory.
- `IRIS_GTK_SKIP_SETUP=1` skips the setup wizard, `IRIS_GTK_OPEN_SETTINGS=1` opens Settings, `IRIS_GTK_OPEN_SETUP=1` opens Setup, and `IRIS_GTK_NO_TRAY=1` disables the tray.
- `IRIS_GTK_BACKEND=wayland` keeps the native Wayland backend and disables X11 position restore.
- Context menus and other popovers use the stock GTK theme. The app sets the GTK light color scheme and does not override popover CSS.
- Network calls go to the configured Ollama URL, plus an explicit or opt-in GitHub release check with `curl`.

## 4. Hard-won lessons and revisions

- **GTK4 instead of GPUI on Fedora.** Upstream GPUI targets macOS and Windows and expects the Swift `iris-brain` helper. Fedora has no Swift toolchain here. GTK4 is native on Fedora Workstation and has mature Rust bindings.
- **Ollama instead of bundled llama.cpp.** A native Linux `iris-brain` would need Swift plus a llama.cpp build and the Iris-trained models. Ollama gives a local server and model management, and the fork keeps the upstream prompt and protection rules.
- **Thinking models need budget.** Testing `qwen3` through Ollama showed that a small `num_predict` cap can be consumed by reasoning tokens before the answer starts. The client now adds thinking headroom when thinking is enabled.
- **Thinking default.** `think: false` made small `qwen3` answers worse in local tests. The default is `None` so the model keeps its normal behavior; the setting remains available for speed.
- **Small model quality.** `qwen3:0.6b` only changed one word in a local test, while `granite3.3:2b` fixed the full sentence in 3.6 s. The model picker and `--model` flag make model choice explicit.
- **UI automation on Xwayland.** GTK4 window updates are visible to `import -window <id>` after focus changes, and test hooks give stable screenshots without input injection.
- **Stock GTK menus.** Custom popover CSS caused an unreadable context menu and then a doubled border. The app now sets the GTK light color scheme, removes popover CSS, and lets GTK draw stock menus.
- **Window geometry on Wayland.** GNOME Wayland places new windows under the pointer and gives clients no position API. The app uses XWayland (`GDK_BACKEND=x11`) and saves the X11 root rectangle with `x11rb` on close. The next launch restores the rectangle and clamps it to the current root screen. Native Wayland cannot restore position.
- **Off-task guard on short imperatives.** "make me better english" caused models to answer about the text. Prompts now state that the message is data, the check retries once with a strict editor prompt, and a "nothing to correct" reply becomes an unchanged result.
- **Word insights.** Explain sends the draft, result, and changed word pairs for usage notes; Word guide asks for definition, usage guide, and etymology as three sections.
- **Language check without Foundation.** Linux has no Apple NaturalLanguage framework, so `language.rs` uses script ratios plus small function-word lists for Hinglish, Spanish, French, German, and Portuguese.
- **Keep words.** After **Use**, edits to the editor are compared with the applied result; a restored changed word offers **Keep it** and adds the word to the glossary.
- **Quick Fix on Wayland.** Native Wayland blocks synthetic key events and focused text capture. Quick Fix uses the clipboard through `wl-clipboard` or `xsel`, and global shortcuts use GNOME custom shortcuts.

## 5. Decision register

| Decision | Reason | Revisit when |
| --- | --- | --- |
| Fork under `bevry-vibes/iris` | Keeps the GitHub fork link to `imaxisXD/iris`. | Upstream asks for a rename or transfer. |
| Linux UI in Rust with GTK4 | Native Fedora toolkit and safe Rust. | GTK4 bindings block a needed feature or portability target. |
| Inference through Ollama HTTP | Local model management without Swift or custom llama.cpp builds. | A native llama.cpp backend or MLX port becomes a goal. |
| Default Ollama URL `http://127.0.0.1:11434` | Matches Ollama defaults. | Upstream Ollama changes its default or TLS becomes required. |
| Default `think` is `null` | Preserves model quality; user can disable thinking. | Defaults become too slow on common models. |
| Settings under `~/.config/bevry-iris-gtk` | XDG convention and separate from upstream Iris. | Settings migration into a shared Iris directory is needed. |
| X11 backend via XWayland | GNOME Wayland cannot position toplevel windows; X11 lets the app restore its display, position, and size. | GNOME adds a Wayland window placement protocol or the app targets pure Wayland. |
| Stock GTK menus and light color scheme | Stock widgets keep correct borders and behavior; the light scheme keeps text readable on the paper UI. | The app adopts a full libadwaita theme. |
| GNOME custom shortcuts for global keys | Work on GNOME Wayland without blocking global grabs. | The app implements XDG GlobalShortcuts or a tray-only workflow. |
| Clipboard Quick Fix | Works across native Wayland and X11 apps without input injection. | Wayland exposes a safe focused-text API. |
| New work under RPL-1.5, upstream under MIT | Respects the upstream MIT licence and Bevry's licence skill. | Upstream changes its licence or the fork is upstreamed. |

## 6. Open items

- Direct focused-app read and replace on native Wayland (blocked by compositor policy).
- Flatpak packaging and a signed Linux release workflow.
- HTTPS support for a remote Ollama URL.
- Automatic installer for the downloaded release (updates currently open the release link).
- More automated UI tests and a screenshot refresh in CI.
