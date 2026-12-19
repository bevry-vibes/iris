//! Settings stored in `$XDG_CONFIG_HOME/bevry-iris/settings.json`.
//! `IRIS_HOME` overrides the directory, for tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTone {
	pub id: String,
	pub label: String,
	pub instruction: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRef {
	pub id: String,
	pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
	pub x: i32,
	pub y: i32,
	pub width: i32,
	pub height: i32,
}

fn default_tone_order() -> Vec<String> {
	crate::prompts::built_in_tones()
		.into_iter()
		.map(|mode| mode.id)
		.collect()
}

fn default_excluded_apps() -> Vec<AppRef> {
	vec![
		AppRef {
			id: "1password".into(),
			name: "1Password".into(),
		},
		AppRef {
			id: "bitwarden".into(),
			name: "Bitwarden".into(),
		},
		AppRef {
			id: "keepassxc".into(),
			name: "KeePassXC".into(),
		},
		AppRef {
			id: "seahorse".into(),
			name: "Passwords and Keys".into(),
		},
	]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
	pub ollama_url: String,
	/// Optional PEM CA certificate path for a private or self-signed HTTPS Ollama endpoint.
	pub ollama_ca_cert: String,
	/// Optional PEM client certificate chain path for mTLS to Ollama.
	pub ollama_client_cert: String,
	/// Optional PEM client private key path for mTLS to Ollama.
	pub ollama_client_key: String,
	pub model: String,
	pub glossary: Vec<String>,
	pub style_rules: Vec<String>,
	pub custom_tones: Vec<CustomTone>,
	/// `Some(false)` disables model thinking for faster replies. `None` uses the Ollama default.
	pub think: Option<bool>,
	/// Last main-window position and size on the X11 root, restored on the next launch.
	pub window_geometry: Option<WindowGeometry>,
	/// Tone IDs in display order.
	pub tone_order: Vec<String>,
	/// Tone IDs hidden from the mode bar.
	pub hidden_tones: Vec<String>,
	/// Tone the panel starts on.
	pub default_mode: String,
	/// Per-application starting tones. Keys are application IDs or names.
	pub app_modes: BTreeMap<String, String>,
	/// Applications where Iris does not read or replace text.
	pub excluded_apps: Vec<AppRef>,
	pub open_shortcut: String,
	pub quick_fix_shortcut: String,
	/// Set to 1 after the old placeholder Quick Fix default is migrated to `TapCtrl`.
	#[serde(default)]
	pub shortcut_version: u32,
	pub onboarded: bool,
	pub idle_minutes: u32,
	pub load_at_launch: bool,
	pub show_changes: bool,
	pub auto_check_updates: bool,
}

/// Installed models tried first when no model is explicitly selected, best tone quality first.
pub const PREFERRED_MODELS: [&str; 4] = ["nemotron-3-nano:4b", "qwen3:1.7b", "granite3.3:2b", "qwen3:0.6b"];

/// Picks the best known installed model, falling back to the first sorted model.
pub fn preferred_model(models: &[String]) -> Option<String> {
	for preferred in PREFERRED_MODELS {
		if let Some(found) = models.iter().find(|model| model.eq_ignore_ascii_case(preferred)) {
			return Some(found.clone());
		}
	}
	models.first().cloned()
}

pub fn preferred_model_index(models: &[String]) -> Option<usize> {
	let preferred = preferred_model(models)?;
	models.iter().position(|model| model.eq_ignore_ascii_case(&preferred))
}

pub fn default_url() -> String {
	let raw = std::env::var("OLLAMA_HOST").unwrap_or_default();
	normalize_url(&raw)
}

pub fn normalize_url(raw: &str) -> String {
	let trimmed = raw.trim();
	let base = if trimmed.is_empty() {
		"http://127.0.0.1:11434"
	} else if trimmed.contains("://") {
		trimmed
	} else {
		return normalize_url(&format!("http://{trimmed}"));
	};
	base.trim_end_matches('/').to_string()
}

impl Default for Settings {
	fn default() -> Self {
		let model = std::env::var("IRIS_OLLAMA_MODEL").unwrap_or_default();
		Self {
			ollama_url: default_url(),
			ollama_ca_cert: String::new(),
			ollama_client_cert: String::new(),
			ollama_client_key: String::new(),
			model,
			glossary: Vec::new(),
			style_rules: Vec::new(),
			custom_tones: Vec::new(),
			think: None,
			window_geometry: None,
			tone_order: default_tone_order(),
			hidden_tones: Vec::new(),
			default_mode: "fix".into(),
			app_modes: BTreeMap::new(),
			excluded_apps: default_excluded_apps(),
			open_shortcut: "Ctrl+Alt+G".into(),
			quick_fix_shortcut: crate::shortcuts::TAP_CTRL.into(),
			shortcut_version: 1,
			onboarded: false,
			idle_minutes: 30,
			load_at_launch: false,
			show_changes: true,
			auto_check_updates: false,
		}
	}
}

pub fn config_dir() -> PathBuf {
	if let Ok(home) = std::env::var("IRIS_HOME")
		&& !home.trim().is_empty()
	{
		return PathBuf::from(home);
	}
	if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
		&& !xdg.trim().is_empty()
	{
		return PathBuf::from(xdg).join("bevry-iris");
	}
	let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
	PathBuf::from(home).join(".config/bevry-iris")
}

pub fn settings_path() -> PathBuf {
	config_dir().join("settings.json")
}

impl Settings {
	pub fn load() -> Self {
		let mut settings = std::fs::read_to_string(settings_path())
			.ok()
			.and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
			.unwrap_or_default();
		settings.ollama_url = normalize_url(&settings.ollama_url);
		settings.ollama_ca_cert = settings.ollama_ca_cert.trim().to_string();
		settings.ollama_client_cert = settings.ollama_client_cert.trim().to_string();
		settings.ollama_client_key = settings.ollama_client_key.trim().to_string();
		settings.glossary = settings
			.glossary
			.into_iter()
			.map(|s| s.trim().to_string())
			.filter(|s| !s.is_empty())
			.collect();
		settings.style_rules = settings
			.style_rules
			.into_iter()
			.map(|s| s.trim().to_string())
			.filter(|s| !s.is_empty())
			.collect();
		settings.custom_tones.retain(|t| !t.label.trim().is_empty());
		settings.ollama_url = normalize_url(&settings.ollama_url);
		// Keep tone order in sync with custom tones loaded from older files.
		let custom_ids: Vec<String> = settings.custom_tones.iter().map(|t| t.id.clone()).collect();
		settings.tone_order.retain(|id| id != "fix" && !id.is_empty());
		for id in custom_ids {
			if !settings.tone_order.contains(&id) {
				settings.tone_order.push(id);
			}
		}
		settings.migrate_shortcuts();
		if settings.default_mode.trim().is_empty() {
			settings.default_mode = "fix".into();
		}
		settings
	}

	pub fn save(&self) -> Result<(), String> {
		let path = settings_path();
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
		}
		let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
		std::fs::write(&path, json + "\n").map_err(|e| format!("cannot write {}: {e}", path.display()))
	}

	/// Moves the old placeholder Quick Fix default to the tap-twice Ctrl trigger.
	fn migrate_shortcuts(&mut self) {
		if self.shortcut_version < 1 {
			if self.quick_fix_shortcut.trim().is_empty() || self.quick_fix_shortcut.trim() == "Ctrl+Alt+Shift+G" {
				self.quick_fix_shortcut = Settings::default().quick_fix_shortcut;
			}
			self.shortcut_version = 1;
		}
		if self.quick_fix_shortcut.trim().is_empty() {
			self.quick_fix_shortcut = Settings::default().quick_fix_shortcut;
		}
		if self.open_shortcut.trim().is_empty() {
			self.open_shortcut = Settings::default().open_shortcut;
		}
	}

	/// Sets the model name from an argument or the best model Ollama reports.
	pub fn resolved_model(&self, models: &[String]) -> Option<String> {
		if !self.model.trim().is_empty() {
			return Some(self.model.trim().to_string());
		}
		preferred_model(models)
	}

	/// Adds a custom tone with a fresh ID. Returns false when the label is blank or already used.
	pub fn add_custom_tone(&mut self, label: &str, instruction: &str) -> bool {
		let label = crate::tones::clean_label(label);
		if label.is_empty() {
			return false;
		}
		let key = label.to_lowercase();
		if key == "fix" {
			return false;
		}
		if self.custom_tones.iter().any(|t| t.label.to_lowercase() == key)
			|| crate::prompts::built_in_tones()
				.iter()
				.any(|m| m.label.to_lowercase() == key)
		{
			return false;
		}
		let nanos = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_nanos())
			.unwrap_or(0);
		let id = format!(
			"{}{:08X}",
			crate::prompts::Mode::CUSTOM_PREFIX,
			((nanos ^ (nanos >> 32)) as u32)
		);
		self.custom_tones.push(CustomTone {
			id: id.clone(),
			label,
			instruction: instruction.trim().to_string(),
		});
		if !self.tone_order.contains(&id) {
			self.tone_order.push(id);
		}
		true
	}

	/// Removes a custom tone and clears references to it.
	pub fn remove_custom_tone(&mut self, id: &str) {
		self.custom_tones.retain(|tone| tone.id != id);
		self.tone_order.retain(|tone| tone != id);
		self.hidden_tones.retain(|tone| tone != id);
		if self.default_mode == id {
			self.default_mode = "fix".into();
		}
		self.app_modes.retain(|_, tone| tone != id);
	}

	/// True when the app ID or window class matches a turned-off app.
	pub fn is_excluded_app(&self, app_id: &str) -> bool {
		let lower = app_id.to_lowercase();
		self.excluded_apps.iter().any(|app| {
			let id = app.id.to_lowercase();
			!id.is_empty() && (lower == id || lower.contains(&id) || app.name.eq_ignore_ascii_case(app_id))
		})
	}

	/// Sets the menu bar or desktop shortcut state for autostart.
	pub fn set_autostart(&mut self, enabled: bool) -> Result<(), String> {
		let path = autostart_path();
		if enabled {
			if let Some(parent) = path.parent() {
				std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
			}
			let binary = std::env::current_exe().map_err(|e| e.to_string())?;
			let content = format!(
				"[Desktop Entry]\nType=Application\nName=Iris\nComment=Fix grammar and change tone with local Ollama\nExec=\"{}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
				binary.display()
			);
			std::fs::write(&path, content).map_err(|e| e.to_string())?;
		} else if path.exists() {
			std::fs::remove_file(&path).map_err(|e| e.to_string())?;
		}
		self.load_at_launch = enabled;
		Ok(())
	}
}

pub fn autostart_path() -> PathBuf {
	if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
		&& !xdg.trim().is_empty()
	{
		return PathBuf::from(xdg).join("autostart/bevry-iris.desktop");
	}
	let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
	PathBuf::from(home).join(".config/autostart/bevry-iris.desktop")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn normalizes_ollama_urls() {
		assert_eq!(normalize_url(""), "http://127.0.0.1:11434");
		assert_eq!(normalize_url("127.0.0.1:11434/"), "http://127.0.0.1:11434");
		assert_eq!(normalize_url("http://localhost:11434///"), "http://localhost:11434");
		assert_eq!(
			normalize_url("https://ollama.example.test:11434/"),
			"https://ollama.example.test:11434"
		);
		assert_eq!(
			normalize_url("ollama.example.test:11434"),
			"http://ollama.example.test:11434"
		);
	}

	#[test]
	fn prefers_capable_installed_models() {
		let mut settings = Settings::default();
		settings.model.clear();
		let models = vec![
			"qwen3:0.6b".to_string(),
			"granite3.3:2b".to_string(),
			"qwen3:1.7b".to_string(),
			"nemotron-3-nano:4b".to_string(),
		];
		assert_eq!(preferred_model(&models).as_deref(), Some("nemotron-3-nano:4b"));
		assert_eq!(preferred_model_index(&models), Some(3));
		assert_eq!(settings.resolved_model(&models).as_deref(), Some("nemotron-3-nano:4b"));
		let without_nemotron = vec!["qwen3:0.6b".to_string(), "qwen3:1.7b".to_string()];
		assert_eq!(preferred_model(&without_nemotron).as_deref(), Some("qwen3:1.7b"));
		let unknown = vec!["llama3.2:3b".to_string(), "qwen3:0.6b".to_string()];
		assert_eq!(preferred_model(&unknown).as_deref(), Some("qwen3:0.6b"));
		settings.model = "granite3.3:2b".into();
		assert_eq!(settings.resolved_model(&models).as_deref(), Some("granite3.3:2b"));
	}

	#[test]
	fn remembers_window_geometry_and_new_defaults() {
		let old = r#"{"ollamaUrl":"http://127.0.0.1:11434","model":"","glossary":[],"styleRules":[],"customTones":[],"think":null,"windowGeometry":{"x":1,"y":2,"width":3,"height":4}}"#;
		let settings: Settings = serde_json::from_str(old).unwrap();
		assert_eq!(settings.window_geometry.unwrap().x, 1);
		assert_eq!(settings.open_shortcut, "Ctrl+Alt+G");
		assert_eq!(settings.quick_fix_shortcut, "TapCtrl");
		assert_eq!(settings.default_mode, "fix");
		assert_eq!(settings.ollama_ca_cert, "");
		assert_eq!(settings.ollama_client_cert, "");
		assert_eq!(settings.ollama_client_key, "");
		assert!(settings.show_changes);
		assert_eq!(settings.idle_minutes, 30);
		assert!(!settings.onboarded);
		assert!(!settings.excluded_apps.is_empty());
	}

	#[test]
	fn excludes_matching_apps() {
		let settings = Settings::default();
		assert!(settings.is_excluded_app("1password"));
		assert!(settings.is_excluded_app("org.keepassxc.KeePassXC"));
		assert!(settings.is_excluded_app("bitwarden-desktop"));
		assert!(!settings.is_excluded_app("org.gnome.Nautilus"));
	}

	#[test]
	fn migrates_the_old_default_quick_fix_shortcut_once() {
		let mut old: Settings = serde_json::from_str(r#"{"quickFixShortcut":"Ctrl+Alt+Shift+G"}"#).unwrap();
		assert_eq!(old.shortcut_version, 0);
		old.migrate_shortcuts();
		assert_eq!(old.quick_fix_shortcut, "TapCtrl");
		assert_eq!(old.shortcut_version, 1);
		let mut explicit: Settings =
			serde_json::from_str(r#"{"quickFixShortcut":"Ctrl+Alt+Shift+G","shortcutVersion":1}"#).unwrap();
		explicit.migrate_shortcuts();
		assert_eq!(explicit.quick_fix_shortcut, "Ctrl+Alt+Shift+G");
	}

	#[test]
	fn adds_custom_tones_and_rejects_duplicates() {
		let mut settings = Settings::default();
		assert!(settings.add_custom_tone("Polite", "Be polite."));
		assert!(!settings.add_custom_tone("polite", "Again."));
		assert!(!settings.add_custom_tone("Professional", "Built in."));
		assert!(!settings.add_custom_tone("", "Blank."));
		assert_eq!(settings.custom_tones[0].label, "Polite");
	}
}
