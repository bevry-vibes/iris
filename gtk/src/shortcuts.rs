//! Keyboard shortcut parsing, the tap-twice Ctrl Quick Fix trigger, GNOME custom shortcuts, and
//! the small GNOME Shell extension that provides the trigger and focused-app bridge.

use std::path::PathBuf;
use std::process::Command;

use crate::settings::Settings;

const EXTENSION_UUID: &str = "iris-quickfix@bevry.org";
const EXTENSION_METADATA: &str = include_str!("../gnome-extension/metadata.json");
const EXTENSION_JS: &str = include_str!("../gnome-extension/extension.js");
const EXTENSION_GESTURE_JS: &str = include_str!("../gnome-extension/gesture.js");
pub const TAP_CTRL: &str = "TapCtrl";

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

/// A global shortcut can be a key chord or the default tap-twice Ctrl trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
	Keys(Shortcut),
	TapCtrl,
}

impl Trigger {
	/// Parses a key chord, or `TapCtrl` (and its aliases) when `allow_tap` is true.
	pub fn parse(input: &str, allow_tap: bool) -> Result<Trigger, String> {
		let trimmed = input.trim();
		let lower = trimmed.to_lowercase();
		let tap_alias =
			matches!(
				lower.as_str(),
				"tapctrl"
					| "tap ctrl" | "tap ctrl twice"
					| "ctrl twice" | "ctrl twice (tap ctrl twice)"
					| "ctrl+ctrl" | "double ctrl"
			);
		if tap_alias {
			if allow_tap {
				Ok(Trigger::TapCtrl)
			} else {
				Err("The Open Iris shortcut needs a key combination, for example Ctrl+Alt+G.".into())
			}
		} else {
			Shortcut::parse(trimmed).map(Trigger::Keys)
		}
	}

	pub fn canonical(&self) -> String {
		match self {
			Trigger::Keys(shortcut) => shortcut.canonical(),
			Trigger::TapCtrl => TAP_CTRL.to_string(),
		}
	}

	pub fn gnome_binding(&self) -> Option<String> {
		match self {
			Trigger::Keys(shortcut) => Some(shortcut.gnome_binding()),
			Trigger::TapCtrl => None,
		}
	}
}

#[cfg(test)]
pub fn canonical(input: &str) -> Result<String, String> {
	Trigger::parse(input, true).map(|trigger| trigger.canonical())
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

fn parse_string_list(raw: &str) -> Vec<String> {
	let mut paths = Vec::new();
	let mut rest = raw;
	while let Some(start) = rest.find('\'') {
		rest = &rest[start + 1..];
		if let Some(end) = rest.find('\'') {
			paths.push(rest[..end].to_string());
			rest = &rest[end + 1..];
		} else {
			break;
		}
	}
	paths
}

fn existing_custom_keybindings() -> Result<Vec<String>, String> {
	let raw = run_gsettings(&[
		"get",
		"org.gnome.settings-daemon.plugins.media-keys",
		"custom-keybindings",
	])?;
	Ok(parse_string_list(&raw))
}

fn extension_dir() -> PathBuf {
	let data = std::env::var_os("XDG_DATA_HOME")
		.filter(|value| !value.is_empty())
		.map(PathBuf::from)
		.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| ".".into())).join(".local/share"));
	data.join("gnome-shell/extensions").join(EXTENSION_UUID)
}

fn install_extension_files() -> Result<PathBuf, String> {
	let dir = extension_dir();
	std::fs::create_dir_all(&dir).map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
	let write = |name: &str, content: &str| {
		let path = dir.join(name);
		std::fs::write(&path, content).map_err(|error| format!("Cannot write {}: {error}", path.display()))
	};
	write("metadata.json", EXTENSION_METADATA)?;
	write("extension.js", EXTENSION_JS)?;
	write("gesture.js", EXTENSION_GESTURE_JS)?;
	Ok(dir)
}

fn write_tap_marker(enabled: bool) -> Result<(), String> {
	let dir = crate::settings::config_dir();
	std::fs::create_dir_all(&dir).map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
	let path = dir.join("tap-ctrl-enabled");
	let value = if enabled { "on\n" } else { "off\n" };
	std::fs::write(&path, value).map_err(|error| format!("Cannot write {}: {error}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExtensionEnable {
	Active,
	Queued,
	Failed,
}

fn try_enable_extension() -> ExtensionEnable {
	let enabled = Command::new("gnome-extensions")
		.args(["enable", EXTENSION_UUID])
		.output()
		.map(|output| output.status.success())
		.unwrap_or(false);
	if enabled {
		return ExtensionEnable::Active;
	}
	// A newly installed extension is not known to a running GNOME Shell on Wayland until the
	// next login. Queue it in enabled-extensions so the next session starts it automatically.
	let Ok(raw) = run_gsettings(&["get", "org.gnome.shell", "enabled-extensions"]) else {
		return ExtensionEnable::Failed;
	};
	let mut enabled_extensions = parse_string_list(&raw);
	if !enabled_extensions.iter().any(|uuid| uuid == EXTENSION_UUID) {
		enabled_extensions.push(EXTENSION_UUID.to_string());
	}
	let list = enabled_extensions
		.iter()
		.map(|uuid| format!("'{uuid}'"))
		.collect::<Vec<_>>()
		.join(", ");
	match run_gsettings(&["set", "org.gnome.shell", "enabled-extensions", &format!("[{list}]")]) {
		Ok(_) => ExtensionEnable::Queued,
		Err(_) => ExtensionEnable::Failed,
	}
}

/// Installs or updates the GNOME shortcuts and the Iris Quick Fix extension, then registers the
/// matching GNOME custom keys. Quick Fix can be a key chord or the default `TapCtrl` trigger.
pub fn install_gnome_shortcuts(settings: &Settings) -> Result<String, String> {
	if crate::updates::is_flatpak() {
		return Err("GNOME shortcuts and the Iris Quick Fix extension cannot be installed from the Flatpak sandbox. Install them from a host build with iris --install-shortcuts; extension files are in /app/share/com.bevry.iris/gnome-extension.".into());
	}
	let open = Trigger::parse(&settings.open_shortcut, false)?;
	let quick = Trigger::parse(&settings.quick_fix_shortcut, true)?;
	if open.canonical() == quick.canonical() {
		return Err("The Open and Quick Fix shortcuts must differ.".into());
	}
	let Some(open_binding) = open.gnome_binding() else {
		return Err("The Open Iris shortcut needs a key combination.".into());
	};
	let extension_path = install_extension_files()?;
	let extension_enabled = try_enable_extension();
	let quick_is_tap = matches!(quick, Trigger::TapCtrl);
	write_tap_marker(quick_is_tap)?;

	let mut paths = existing_custom_keybindings()?;
	if !paths.iter().any(|existing| existing == OPEN_PATH) {
		paths.push(OPEN_PATH.to_string());
	}
	match &quick {
		Trigger::Keys(_) => {
			if !paths.iter().any(|existing| existing == QUICK_FIX_PATH) {
				paths.push(QUICK_FIX_PATH.to_string());
			}
		}
		Trigger::TapCtrl => {
			paths.retain(|existing| existing != QUICK_FIX_PATH);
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
	let open_schema = schema(OPEN_PATH);
	run_gsettings(&["set", &open_schema, "name", "Iris"])?;
	run_gsettings(&["set", &open_schema, "command", "iris --open"])?;
	run_gsettings(&["set", &open_schema, "binding", &open_binding])?;
	let quick_label = match &quick {
		Trigger::Keys(shortcut) => {
			let quick_schema = schema(QUICK_FIX_PATH);
			run_gsettings(&["set", &quick_schema, "name", "Iris Quick Fix"])?;
			run_gsettings(&["set", &quick_schema, "command", "iris --quick-fix"])?;
			run_gsettings(&["set", &quick_schema, "binding", &shortcut.gnome_binding()])?;
			shortcut.canonical()
		}
		Trigger::TapCtrl => "tap Ctrl twice".to_string(),
	};
	let mut message = format!(
		"GNOME shortcuts installed. Open Iris: {}. Quick Fix: {}. Focused-app bridge: {}.",
		open.canonical(),
		quick_label,
		extension_path.display()
	);
	match extension_enabled {
		ExtensionEnable::Active => {}
		ExtensionEnable::Queued => {
			message.push_str(" Log out and back in to activate the Iris Quick Fix extension and tap trigger.");
		}
		ExtensionEnable::Failed => {
			message.push_str(" Log out and back in, then enable Iris Quick Fix in the Extensions app.");
		}
	}
	Ok(message)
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
	fn parses_the_tap_ctrl_trigger() {
		assert_eq!(Trigger::parse("TapCtrl", true).unwrap(), Trigger::TapCtrl);
		assert_eq!(Trigger::parse("tap ctrl twice", true).unwrap(), Trigger::TapCtrl);
		assert_eq!(Trigger::parse("Ctrl+Ctrl", true).unwrap(), Trigger::TapCtrl);
		assert_eq!(Trigger::parse("TapCtrl", true).unwrap().canonical(), "TapCtrl");
		assert!(Trigger::parse("TapCtrl", false).is_err());
		assert!(
			Trigger::parse("Ctrl+Alt+Shift+G", true)
				.unwrap()
				.gnome_binding()
				.is_some()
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

	#[test]
	fn parses_gsettings_string_lists() {
		assert_eq!(parse_string_list("@as []"), Vec::<String>::new());
		assert_eq!(parse_string_list("['one', 'two']"), vec!["one", "two"]);
		assert_eq!(parse_string_list("['/a/b/', '/c/']"), vec!["/a/b/", "/c/"]);
	}

	#[test]
	fn embeds_a_valid_extension_metadata() {
		let metadata: serde_json::Value = serde_json::from_str(EXTENSION_METADATA).unwrap();
		assert_eq!(metadata["uuid"], EXTENSION_UUID);
		let versions: Vec<&str> = metadata["shell-version"]
			.as_array()
			.unwrap()
			.iter()
			.map(|value| value.as_str().unwrap())
			.collect();
		for version in ["45", "46", "47", "48", "49", "50", "51"] {
			assert!(versions.contains(&version), "missing GNOME Shell {version}");
		}
		assert_eq!(metadata["session-modes"], serde_json::json!(["user"]));
		assert!(EXTENSION_JS.contains("captured-event"));
		assert!(EXTENSION_JS.contains("GestureDetector"));
		assert!(EXTENSION_JS.contains("resolveFocusAppId"));
		assert!(EXTENSION_JS.contains("parseTapTriggerEnabled"));
	}
}
