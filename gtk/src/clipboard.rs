//! Clipboard access for Quick Fix and the global shortcut, using the desktop tools available
//! on Fedora (wl-clipboard on Wayland, xsel or xclip on X11).

use std::io::Write;
use std::process::{Command, Stdio};

fn has_env(name: &str) -> bool {
	std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn run_capture(command: &str, args: &[&str]) -> Result<String, String> {
	let output = Command::new(command)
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
	let mut child = Command::new(command)
		.args(args)
		.stdin(Stdio::piped())
		.stdout(Stdio::null())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|error| format!("{command}: {error}"))?;
	if let Some(mut stdin) = child.stdin.take() {
		stdin
			.write_all(text.as_bytes())
			.map_err(|error| format!("{command} stdin: {error}"))?;
	}
	let output = child
		.wait_with_output()
		.map_err(|error| format!("{command}: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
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
