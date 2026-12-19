//! Keyboard shortcut parsing and GNOME custom shortcut registration.

use std::process::Command;

use crate::settings::Settings;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
	/// Canonical key name, for example `G`, `Return`, `F5`.
	pub key: String,
	pub ctrl: bool,
	pub alt: bool,
	pub shift: bool,
	pub super_key: bool,
}

fn canonical_key(raw: &str) -> Option<String> {
	let trimmed = raw.trim();
	if trimmed.is_empty() {
		return None;
	}
	let mut chars = trimmed.chars();
	let first = chars.next()?;
	if chars.next().is_none() && (first.is_ascii_alphanumeric()) {
		return Some(first.to_ascii_uppercase().to_string());
	}
	let lower = trimmed.to_lowercase();
	let named = match lower.as_str() {
		"return" | "enter" => "Return",
		"space" | "spacebar" => "Space",
		"tab" => "Tab",
		"escape" | "esc" => "Escape",
		"backspace" => "Backspace",
		"delete" | "del" => "Delete",
		"insert" | "ins" => "Insert",
		"home" => "Home",
		"end" => "End",
		"pageup" | "pgup" => "PageUp",
		"pagedown" | "pgdn" => "PageDown",
		"up" => "Up",
		"down" => "Down",
		"left" => "Left",
		"right" => "Right",
		_ => {
			if let Some(rest) = lower.strip_prefix('f')
				&& let Ok(number) = rest.parse::<u8>()
				&& (1..=24).contains(&number)
			{
				return Some(format!("F{number}"));
			}
			return None;
		}
	};
	Some(named.to_string())
}

impl Shortcut {
	pub fn parse(input: &str) -> Result<Shortcut, String> {
		let parts: Vec<&str> = input
			.split('+')
			.map(|part| part.trim())
			.filter(|part| !part.is_empty())
			.collect();
		if parts.is_empty() {
			return Err("Shortcut is empty.".into());
		}
		let mut shortcut = Shortcut {
			key: String::new(),
			ctrl: false,
			alt: false,
			shift: false,
			super_key: false,
		};
		for part in parts {
			match part.to_lowercase().as_str() {
				"ctrl" | "control" => shortcut.ctrl = true,
				"alt" | "option" | "opt" => shortcut.alt = true,
				"shift" => shortcut.shift = true,
				"super" | "meta" | "win" | "cmd" | "command" => shortcut.super_key = true,
				_ => {
					if !shortcut.key.is_empty() {
						return Err(format!("Shortcut has two keys: {input}"));
					}
					shortcut.key = canonical_key(part).ok_or_else(|| format!("Unknown key: {part}"))?;
				}
			}
		}
		if shortcut.key.is_empty() {
			return Err(format!("Shortcut needs a key: {input}"));
		}
		if !(shortcut.ctrl || shortcut.alt || shortcut.super_key) {
			return Err(format!("Shortcut needs Ctrl, Alt, or Super: {input}"));
		}
		Ok(shortcut)
	}

	pub fn canonical(&self) -> String {
		let mut parts = Vec::new();
		if self.ctrl {
			parts.push("Ctrl".to_string());
		}
		if self.alt {
			parts.push("Alt".to_string());
		}
		if self.shift {
			parts.push("Shift".to_string());
		}
		if self.super_key {
			parts.push("Super".to_string());
		}
		parts.push(self.key.clone());
		parts.join("+")
	}

	/// GNOME custom keybinding syntax, for example `<Control><Alt>g` or `<Control><Alt>Return`.
	pub fn gnome_binding(&self) -> String {
		let mut out = String::new();
		if self.ctrl {
			out.push_str("<Control>");
		}
		if self.alt {
			out.push_str("<Alt>");
		}
		if self.shift {
			out.push_str("<Shift>");
		}
		if self.super_key {
			out.push_str("<Super>");
		}
		let key = match self.key.as_str() {
			"Space" => "space".to_string(),
			"PageUp" => "Page_Up".to_string(),
			"PageDown" => "Page_Down".to_string(),
			"Backspace" => "BackSpace".to_string(),
			single if single.chars().count() == 1 => single.to_lowercase(),
			other => other.to_string(),
		};
		out.push_str(&key);
		out
	}
}

#[cfg(test)]
pub fn canonical(input: &str) -> Result<String, String> {
	Shortcut::parse(input).map(|shortcut| shortcut.canonical())
}

const KEYBINDING_BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";
const OPEN_PATH: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/bevry-iris-open/";
const QUICK_FIX_PATH: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/bevry-iris-quick-fix/";

fn run_gsettings(args: &[&str]) -> Result<String, String> {
	let output = Command::new("gsettings")
		.args(args)
		.output()
		.map_err(|error| format!("Cannot run gsettings: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		return Err(format!("gsettings failed: {}", error.trim()));
	}
	Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn existing_custom_keybindings() -> Result<Vec<String>, String> {
	let raw = run_gsettings(&[
		"get",
		"org.gnome.settings-daemon.plugins.media-keys",
		"custom-keybindings",
	])?;
	let mut paths = Vec::new();
	let mut rest = raw.as_str();
	while let Some(start) = rest.find('\'') {
		rest = &rest[start + 1..];
		if let Some(end) = rest.find('\'') {
			paths.push(rest[..end].to_string());
			rest = &rest[end + 1..];
		} else {
			break;
		}
	}
	Ok(paths)
}

/// Adds or updates the GNOME custom shortcuts that call `iris-gtk --open` and `iris-gtk --quick-fix`.
pub fn install_gnome_shortcuts(settings: &Settings) -> Result<(), String> {
	let open = Shortcut::parse(&settings.open_shortcut)?;
	let quick = Shortcut::parse(&settings.quick_fix_shortcut)?;
	if open.canonical() == quick.canonical() {
		return Err("The Open and Quick Fix shortcuts must differ.".into());
	}
	let mut paths = existing_custom_keybindings()?;
	for path in [OPEN_PATH, QUICK_FIX_PATH] {
		if !paths.iter().any(|existing| existing == path) {
			paths.push(path.to_string());
		}
	}
	let list = paths
		.iter()
		.map(|path| format!("'{path}'"))
		.collect::<Vec<_>>()
		.join(", ");
	run_gsettings(&[
		"set",
		"org.gnome.settings-daemon.plugins.media-keys",
		"custom-keybindings",
		&format!("[{list}]"),
	])?;
	let schema = |path: &str| {
		let relative = path
			.strip_prefix(KEYBINDING_BASE)
			.unwrap_or(path)
			.trim_start_matches('/');
		format!("org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:{KEYBINDING_BASE}/{relative}")
	};
	for (path, name, command, binding) in [
		(OPEN_PATH, "Iris", "iris-gtk --open", open.gnome_binding()),
		(
			QUICK_FIX_PATH,
			"Iris Quick Fix",
			"iris-gtk --quick-fix",
			quick.gnome_binding(),
		),
	] {
		let schema = schema(path);
		run_gsettings(&["set", &schema, "name", name])?;
		run_gsettings(&["set", &schema, "command", command])?;
		run_gsettings(&["set", &schema, "binding", &binding])?;
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parses_and_canonicalizes_shortcuts() {
		let shortcut = Shortcut::parse("alt + ctrl + g").unwrap();
		assert!(shortcut.ctrl && shortcut.alt && !shortcut.shift);
		assert_eq!(shortcut.canonical(), "Ctrl+Alt+G");
		assert_eq!(shortcut.gnome_binding(), "<Control><Alt>g");
		assert_eq!(canonical("Super+Shift+Return").unwrap(), "Shift+Super+Return");
		assert_eq!(
			Shortcut::parse("Ctrl+Alt+Shift+Space").unwrap().gnome_binding(),
			"<Control><Alt><Shift>space"
		);
	}

	#[test]
	fn rejects_invalid_shortcuts() {
		assert!(Shortcut::parse("").is_err());
		assert!(Shortcut::parse("G").is_err());
		assert!(Shortcut::parse("Ctrl+Alt").is_err());
		assert!(Shortcut::parse("Ctrl+Alt+G+H").is_err());
		assert!(Shortcut::parse("Ctrl+Alt+NotAKey").is_err());
	}
}
