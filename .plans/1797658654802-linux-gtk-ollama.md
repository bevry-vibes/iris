* Assisted-by: OpenCode · DeepSeek V4.1 Flash <opencode-opencodego-deepseekv41flash@local>
* Companion: [1797658654802-linux-gtk-ollama.companion.md](1797658654802-linux-gtk-ollama.companion.md)

# Linux GTK and Ollama support for Iris

## goal

Create the public fork `bevry-vibes/iris` of `imaxisXD/iris`.
Make the fork follow the Bevry skills, run on Fedora Linux with GTK4, and use Ollama as its local model backend.

## deliverables

1. A public GitHub fork `bevry-vibes/iris` with `imaxisXD/iris` as its parent.
2. Bevry skill conformance: `AGENTS.md`, `DESIGN.md`, `.plans/`, `LICENSE.md`, `.editorconfig`, `.gitattributes`, `.gitignore`, and local tweak files.
3. A Rust GTK4 application in `gtk/` (`iris-gtk`) that runs on Fedora and uses Ollama.
4. Tests for the protected-text masker, prompts, fix guard, word diff, Ollama protocol, and the checks.
5. A Fedora build and install script, a desktop entry, and an icon.
   A GitHub Actions workflow is deferred because the active `gh` token has no `workflow` scope.
6. Documentation in the root README and `docs/linux-gtk.md`.
7. Live verification on this Fedora workstation: build, unit tests, real Ollama fix and tone checks, and a GTK window screenshot.

## architecture

- `gtk/` is a new Rust crate. It uses `gtk4-rs` for the window and `ureq` for the Ollama HTTP API.
- The app calls Ollama at `http://127.0.0.1:11434` by default.
  The URL, model, glossary, style rules, and custom tones live in `~/.config/bevry-iris-gtk/settings.json`.
- A check pipeline copies the Iris rules: mask protected spans, build the Iris prompt, stream the Ollama chat reply, restore the protected spans, clean and guard the reply, and compute a word diff.
- The GUI shows the input, tone selector, streaming result, diff, status line, and settings dialog.
- Headless commands (`--check`, `--list-models`, `--smoke-test`, `--version`) do not need a display and allow scripted checks.
- The fork keeps the upstream macOS, Windows, Swift, and GPUI code unchanged.

## verification

- `cargo test` in `gtk/` passes.
- `cargo build --release` in `gtk/` succeeds on Fedora 45.
- `iris-gtk --smoke-test` reaches Ollama and lists the installed models.
- `iris-gtk --check "..." --mode fix` returns a corrected message from a real Ollama model.
- `iris-gtk` opens a GTK4 window on Fedora and runs a check from the UI.
- Push `main` to `bevry-vibes/iris` and confirm the repository is public and is a fork.

## out of scope

- Changing the upstream macOS and Windows applications.
- Global hotkeys and accessibility text capture on Wayland.
- Downloading or managing Ollama models.
