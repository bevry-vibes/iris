//! Clipboard access for Quick Fix and the global shortcut, using the desktop tools available
//! on Fedora (wl-clipboard on Wayland, xsel or xclip on X11).

use std::io::Write;
use std::process::{Command, Stdio};

fn has_env(name: &str) -> bool {
	std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn clipboard_command(command: &str) -> Command {
	if crate::updates::is_flatpak() {
		let mut cmd = Command::new("flatpak-spawn");
		cmd.args(["--host", command]);
		cmd
	} else {
		Command::new(command)
	}
}

fn run_capture(command: &str, args: &[&str]) -> Result<String, String> {
	let output = clipboard_command(command)
		.args(args)
		.output()
		.map_err(|error| format!("{command}: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		return Err(format!("{command}: {}", error.trim()));
	}
	Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn run_write(command: &str, args: &[&str], text: &str) -> Result<(), String> {
	// Clipboard owners like wl-copy fork a background process that may inherit open pipes.
	// Use a temporary file for stderr so waiting on the direct child does not wait for the
	// daemon to close an inherited pipe.
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|duration| duration.as_nanos())
		.unwrap_or(0);
	let error_path = std::env::temp_dir().join(format!("iris-clipboard-{}-{nanos}.err", std::process::id()));
	let error_file = std::fs::File::create(&error_path).map_err(|error| format!("{command}: {error}"))?;
	let error_handle = error_file.try_clone().map_err(|error| format!("{command}: {error}"))?;
	let mut child = clipboard_command(command)
		.args(args)
		.stdin(Stdio::piped())
		.stdout(Stdio::null())
		.stderr(Stdio::from(error_handle))
		.spawn()
		.map_err(|error| {
			let _ = std::fs::remove_file(&error_path);
			format!("{command}: {error}")
		})?;
	drop(error_file);
	if let Some(mut stdin) = child.stdin.take() {
		if let Err(error) = stdin.write_all(text.as_bytes()) {
			let _ = child.kill();
			let _ = child.wait();
			let _ = std::fs::remove_file(&error_path);
			return Err(format!("{command} stdin: {error}"));
		}
	}
	let status = child.wait().map_err(|error| {
		let _ = std::fs::remove_file(&error_path);
		format!("{command}: {error}")
	})?;
	let error = std::fs::read_to_string(&error_path).unwrap_or_default();
	let _ = std::fs::remove_file(&error_path);
	if !status.success() {
		return Err(format!("{command}: {}", error.trim()));
	}
	Ok(())
}

/// Reads text from the desktop clipboard.
pub fn read_clipboard() -> Result<String, String> {
	let mut errors = Vec::new();
	if has_env("WAYLAND_DISPLAY") {
		match run_capture("wl-paste", &["--no-newline"]) {
			Ok(text) => return Ok(text),
			Err(error) => errors.push(error),
		}
	}
	if has_env("DISPLAY") {
		match run_capture("xsel", &["--clipboard", "--output"]) {
			Ok(text) => return Ok(text),
			Err(error) => errors.push(error),
		}
		match run_capture("xclip", &["-selection", "clipboard", "-o"]) {
			Ok(text) => return Ok(text),
			Err(error) => errors.push(error),
		}
	}
	Err(format!(
		"Cannot read the clipboard. Install wl-clipboard or xsel. {}",
		errors.join("; ")
	))
}

/// Writes text to the desktop clipboard.
pub fn write_clipboard(text: &str) -> Result<(), String> {
	let mut errors = Vec::new();
	if has_env("WAYLAND_DISPLAY") {
		match run_write("wl-copy", &[], text) {
			Ok(()) => return Ok(()),
			Err(error) => errors.push(error),
		}
	}
	if has_env("DISPLAY") {
		match run_write("xsel", &["--clipboard", "--input"], text) {
			Ok(()) => return Ok(()),
			Err(error) => errors.push(error),
		}
		match run_write("xclip", &["-selection", "clipboard"], text) {
			Ok(()) => return Ok(()),
			Err(error) => errors.push(error),
		}
	}
	Err(format!(
		"Cannot write the clipboard. Install wl-clipboard or xsel. {}",
		errors.join("; ")
	))
}

/// Shows a desktop notification when notify-send is available.
pub fn notify(title: &str, body: &str) {
	let _ = Command::new("notify-send")
		.args(["-a", "Iris", title, body])
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.status();
}

/// Reads text from the X11 clipboard (used for XTest copy and paste in X11 apps).
pub fn read_x11_clipboard() -> Result<String, String> {
	let mut errors = Vec::new();
	if has_env("DISPLAY") {
		match run_capture("xsel", &["--clipboard", "--output"]) {
			Ok(text) => return Ok(text),
			Err(error) => errors.push(error),
		}
		match run_capture("xclip", &["-selection", "clipboard", "-o"]) {
			Ok(text) => return Ok(text),
			Err(error) => errors.push(error),
		}
	}
	Err(format!(
		"Cannot read the X11 clipboard. Install xsel or xclip. {}",
		errors.join("; ")
	))
}

/// Writes text to the X11 clipboard.
pub fn write_x11_clipboard(text: &str) -> Result<(), String> {
	let mut errors = Vec::new();
	if has_env("DISPLAY") {
		match run_write("xsel", &["--clipboard", "--input"], text) {
			Ok(()) => return Ok(()),
			Err(error) => errors.push(error),
		}
		match run_write("xclip", &["-selection", "clipboard"], text) {
			Ok(()) => return Ok(()),
			Err(error) => errors.push(error),
		}
	}
	Err(format!(
		"Cannot write the X11 clipboard. Install xsel or xclip. {}",
		errors.join("; ")
	))
}
