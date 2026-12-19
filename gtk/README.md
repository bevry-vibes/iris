# Iris GTK

`iris-gtk` is the Fedora Linux front end for Iris.
It uses GTK4 for the interface and Ollama for local model inference.

See [docs/linux-gtk.md](../docs/linux-gtk.md) for install, build, settings, and command-line usage.

## Layout

- `src/main.rs`: CLI flags and GTK application start.
- `src/app.rs`: GTK window, settings dialog, mode bar, diff view, and background check thread.
- `src/checker.rs`: protect, prompt, Ollama chat, restore, guard, and diff pipeline.
- `src/ollama.rs`: Ollama HTTP client with streaming `/api/chat`.
- `src/protector.rs`: protected-span masker and restorer.
- `src/prompts.rs`: Fix and tone prompts, built-in modes, and custom tones.
- `src/fix_guard.rs`: answer cleanup, off-task guard, and Fix verdict.
- `src/diff.rs`: word diff and changed-word count.
- `src/settings.rs`: `settings.json` load and save.
- `src/window_state.rs`: saves and restores the main-window X11 rectangle.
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
