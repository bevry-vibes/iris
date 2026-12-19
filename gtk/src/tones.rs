//! Tone list rules (`ToneList` in Iris `gpui/src/tones.rs`): ordering, visibility,
//! defaults, per-app starting tones, and custom tone labels.

use unicode_segmentation::UnicodeSegmentation;

use crate::prompts::{self, Mode};
use crate::settings::Settings;

pub const MAX_LABEL_CHARS: usize = 20;

pub fn clean_label(raw: &str) -> String {
	let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
	let cut: String = collapsed.graphemes(true).take(MAX_LABEL_CHARS).collect();
	cut.trim_end().to_string()
}

fn built_in() -> Vec<Mode> {
	prompts::built_in_tones()
}

fn custom_modes(settings: &Settings) -> Vec<Mode> {
	settings
		.custom_tones
		.iter()
		.filter_map(|tone| {
			let label = clean_label(&tone.label);
			if label.is_empty() {
				return None;
			}
			Some(Mode {
				id: tone.id.clone(),
				label,
				instruction: tone.instruction.trim().to_string(),
			})
		})
		.collect()
}

/// All tones in saved order (Fix is not a tone and is handled separately).
pub fn all_tones(settings: &Settings) -> Vec<Mode> {
	let available: Vec<Mode> = built_in().into_iter().chain(custom_modes(settings)).collect();
	let mut out: Vec<Mode> = Vec::new();
	for id in &settings.tone_order {
		if let Some(mode) = available.iter().find(|mode| &mode.id == id) {
			out.push(mode.clone());
		}
	}
	for mode in available {
		if !out.iter().any(|existing| existing.id == mode.id) {
			out.push(mode);
		}
	}
	out
}

/// Tones shown in the mode bar: all tones except hidden ones.
pub fn visible_tones(settings: &Settings) -> Vec<Mode> {
	all_tones(settings)
		.into_iter()
		.filter(|mode| !settings.hidden_tones.contains(&mode.id))
		.collect()
}

/// Mode bar entries: Fix first, then visible tones.
pub fn panel_modes(settings: &Settings) -> Vec<Mode> {
	let mut out = vec![Mode::fix()];
	out.extend(visible_tones(settings));
	out
}

/// Every mode for pickers: Fix first, then all tones.
pub fn option_modes(settings: &Settings) -> Vec<Mode> {
	let mut out = vec![Mode::fix()];
	out.extend(all_tones(settings));
	out
}

pub fn tone_by_id(settings: &Settings, id: &str) -> Option<Mode> {
	all_tones(settings).into_iter().find(|mode| mode.id == id)
}

pub fn is_hidden(settings: &Settings, id: &str) -> bool {
	settings.hidden_tones.iter().any(|hidden| hidden == id)
}

pub fn set_hidden(settings: &mut Settings, id: &str, hidden: bool) {
	if id == "fix" {
		return;
	}
	if hidden {
		if !settings.hidden_tones.iter().any(|h| h == id) {
			settings.hidden_tones.push(id.to_string());
		}
	} else {
		settings.hidden_tones.retain(|h| h != id);
	}
}

pub fn move_tone(settings: &mut Settings, id: &str, by: isize) {
	let mut ids: Vec<String> = all_tones(settings).into_iter().map(|mode| mode.id).collect();
	let Some(index) = ids.iter().position(|item| item == id) else {
		return;
	};
	let target = index as isize + by;
	if target < 0 || target as usize >= ids.len() {
		return;
	}
	ids.swap(index, target as usize);
	settings.tone_order = ids;
}

pub fn set_default_mode(settings: &mut Settings, id: &str) {
	if id == "fix" || tone_by_id(settings, id).is_some() {
		settings.default_mode = id.to_string();
	}
}

/// Finds a per-app tone by exact or case-insensitive application ID.
pub fn app_tone(settings: &Settings, app: &str) -> Option<String> {
	if let Some(tone) = settings.app_modes.get(app) {
		return Some(tone.clone());
	}
	settings
		.app_modes
		.iter()
		.find(|(key, _)| key.eq_ignore_ascii_case(app))
		.map(|(_, tone)| tone.clone())
}

/// The tone ID the panel starts on for an app, or the default.
pub fn starting_tone_id(settings: &Settings, app: Option<&str>) -> String {
	let visible: Vec<String> = visible_tones(settings).into_iter().map(|mode| mode.id).collect();
	let valid = |id: &str| id == "fix" || visible.iter().any(|visible_id| visible_id == id);
	if let Some(app) = app
		&& let Some(tone) = app_tone(settings, app)
		&& valid(&tone)
	{
		return tone;
	}
	if valid(&settings.default_mode) {
		settings.default_mode.clone()
	} else {
		"fix".into()
	}
}

pub fn starting_mode(settings: &Settings, app: Option<&str>) -> Mode {
	let id = starting_tone_id(settings, app);
	if id == "fix" {
		Mode::fix()
	} else {
		tone_by_id(settings, &id).unwrap_or_else(Mode::fix)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn orders_and_moves_tones() {
		let mut settings = Settings::default();
		let ids: Vec<String> = all_tones(&settings).into_iter().map(|m| m.id).collect();
		assert_eq!(ids[0], "professional");
		move_tone(&mut settings, "clearer", -2);
		let ids2: Vec<String> = all_tones(&settings).into_iter().map(|m| m.id).collect();
		assert_eq!(ids2[1], "clearer");
		move_tone(&mut settings, "clearer", -1);
		assert_eq!(all_tones(&settings)[0].id, "clearer");
	}

	#[test]
	fn hides_and_restores_tones() {
		let mut settings = Settings::default();
		set_hidden(&mut settings, "funny", true);
		assert!(visible_tones(&settings).iter().all(|m| m.id != "funny"));
		assert!(all_tones(&settings).iter().any(|m| m.id == "funny"));
		set_hidden(&mut settings, "fix", true);
		assert!(!settings.hidden_tones.contains(&"fix".to_string()));
		set_hidden(&mut settings, "funny", false);
		assert!(visible_tones(&settings).iter().any(|m| m.id == "funny"));
	}

	#[test]
	fn picks_default_and_per_app_tones() {
		let mut settings = Settings::default();
		assert_eq!(starting_tone_id(&settings, None), "fix");
		set_default_mode(&mut settings, "professional");
		assert_eq!(starting_tone_id(&settings, None), "professional");
		settings.app_modes.insert("org.gnome.Mail".into(), "friendly".into());
		assert_eq!(starting_tone_id(&settings, Some("org.gnome.Mail")), "friendly");
		set_hidden(&mut settings, "friendly", true);
		assert_eq!(starting_tone_id(&settings, Some("org.gnome.Mail")), "professional");
	}

	#[test]
	fn cleans_custom_tone_labels() {
		assert_eq!(clean_label("  Very   Polite  "), "Very Polite");
		assert_eq!(clean_label(&"a".repeat(30)).chars().count(), MAX_LABEL_CHARS);
	}
}
