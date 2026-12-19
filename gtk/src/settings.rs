//! Settings stored in `$XDG_CONFIG_HOME/bevry-iris-gtk/settings.json`.
//! `IRIS_GTK_HOME` overrides the directory, for tests.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTone {
	pub id: String,
	pub label: String,
	pub instruction: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
	pub x: i32,
	pub y: i32,
	pub width: i32,
	pub height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
	pub ollama_url: String,
	pub model: String,
	pub glossary: Vec<String>,
	pub style_rules: Vec<String>,
	pub custom_tones: Vec<CustomTone>,
	/// `Some(false)` disables model thinking for faster replies. `None` uses the Ollama default.
	pub think: Option<bool>,
	/// Last main-window position and size on the X11 root, restored on the next launch.
	pub window_geometry: Option<WindowGeometry>,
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
			model,
			glossary: Vec::new(),
			style_rules: Vec::new(),
			custom_tones: Vec::new(),
			think: None,
			window_geometry: None,
		}
	}
}

pub fn config_dir() -> PathBuf {
	if let Ok(home) = std::env::var("IRIS_GTK_HOME")
		&& !home.trim().is_empty()
	{
		return PathBuf::from(home);
	}
	if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
		&& !xdg.trim().is_empty()
	{
		return PathBuf::from(xdg).join("bevry-iris-gtk");
	}
	let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
	PathBuf::from(home).join(".config/bevry-iris-gtk")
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

	/// Sets the model name from an argument or the first model Ollama reports.
	pub fn resolved_model(&self, models: &[String]) -> Option<String> {
		if !self.model.trim().is_empty() {
			return Some(self.model.trim().to_string());
		}
		models.first().cloned()
	}

	/// Adds a custom tone with a fresh ID. Returns false when the label is blank or already used.
	pub fn add_custom_tone(&mut self, label: &str, instruction: &str) -> bool {
		let label: String = label
			.split_whitespace()
			.collect::<Vec<_>>()
			.join(" ")
			.chars()
			.take(20)
			.collect();
		let label = label.trim().to_string();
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
			id,
			label,
			instruction: instruction.trim().to_string(),
		});
		true
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn normalizes_ollama_urls() {
		assert_eq!(normalize_url(""), "http://127.0.0.1:11434");
		assert_eq!(normalize_url("127.0.0.1:11434/"), "http://127.0.0.1:11434");
		assert_eq!(normalize_url("http://localhost:11434///"), "http://localhost:11434");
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
