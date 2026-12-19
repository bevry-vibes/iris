//! Prompts and tone modes, ported from Iris `Sources/IrisCore/Prompts.swift` and `gpui/src/tones.rs`
//! (MIT License, Copyright (c) 2026 the Iris authors).

/// A tone or Fix mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode {
	pub id: String,
	pub label: String,
	pub instruction: String,
}

impl Mode {
	pub fn fix() -> Mode {
		Mode {
			id: "fix".into(),
			label: "Fix".into(),
			instruction: String::new(),
		}
	}

	pub fn is_fix(&self) -> bool {
		self.id == "fix"
	}

	pub const CUSTOM_PREFIX: &'static str = "custom-";
}

/// One chat turn for the Ollama chat API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptTurn {
	pub role: &'static str,
	pub content: String,
}

impl PromptTurn {
	pub fn system(content: impl Into<String>) -> Self {
		Self {
			role: "system",
			content: content.into(),
		}
	}

	pub fn user(content: impl Into<String>) -> Self {
		Self {
			role: "user",
			content: content.into(),
		}
	}
}

/// The built-in tones in their canonical order.
pub fn built_in_tones() -> Vec<Mode> {
	vec![
		Mode {
			id: "professional".into(),
			label: "Professional".into(),
			instruction: r#"Sound clear and professional, like a capable colleague. Not stiff or flowery: no "I hope this finds you well", no "kindly". Professional changes how a thing is said, never whether it is said: a complaint, a disagreement, a refusal, frustration, an apology, thanks, and a courtesy like "I know it's late" all stay, put calmly and plainly. Never drop a point because it is blunt, and never soften a complaint into a request. Keep the point, not the wording: say each point in plain professional words, turning slang, sarcasm, insults and filler words like "really" or "super" into calm, direct language, so it reads as a colleague wrote it, not as the draft with its spelling fixed."#.into(),
		},
		Mode {
			id: "friendly".into(),
			label: "Friendly".into(),
			instruction: r#"Sound warm and easygoing, like a teammate people enjoy working with. Use contractions and plain, everyday words. Show warmth with words, never emoji: every rewrite gets one warm touch, such as a thanks, a word of acknowledgment, or a friendly opener like "Hey" or "Quick heads-up:". When the message is routine, one light, good-natured turn of phrase can make it friendlier; leave it out for bad news, apologies, complaints, or anything urgent, and never use sarcasm or joke about anyone. At most one exclamation mark. No filler openers like "Hope you're doing well". Be warm in the wording, never by hedging: if it says something will happen, it still will."#.into(),
		},
		Mode {
			id: "concise".into(),
			label: "Shorter".into(),
			instruction: "Make it as short as possible by cutting filler words and repetition. Every fact, question, request, and condition stays.".into(),
		},
		Mode {
			id: "clearer".into(),
			label: "Clearer".into(),
			instruction: "Restructure it so the reader knows what to do on the first read: put the main point or request in the first sentence, then the details. Split long sentences, use everyday words, and use a short list when there are several items or steps.".into(),
		},
		Mode {
			id: "funny".into(),
			label: "Funny".into(),
			instruction: "Add one light, good-natured touch of humor beside the message and change nothing else: keep the message's own words, and invent no facts or details. Never joke about people, mistakes, or anything sensitive. When humor doesn't fit (bad news, an apology, a complaint), only tidy the message.".into(),
		},
	]
}

/// Returns all built-in tones followed by the user's custom tones.
pub fn modes(custom_tones: &[crate::settings::CustomTone]) -> Vec<Mode> {
	let mut out = built_in_tones();
	for tone in custom_tones {
		let label = tone.label.trim();
		if label.is_empty() {
			continue;
		}
		out.push(Mode {
			id: tone.id.clone(),
			label: label.to_string(),
			instruction: tone.instruction.trim().to_string(),
		});
	}
	out
}

/// Finds a mode by ID, defaulting to Fix when the ID is unknown.
pub fn mode_by_id(custom_tones: &[crate::settings::CustomTone], id: &str) -> Mode {
	if id == "fix" {
		return Mode::fix();
	}
	modes(custom_tones)
		.into_iter()
		.find(|m| m.id == id)
		.unwrap_or_else(Mode::fix)
}

pub struct Prompts;

impl Prompts {
	pub const MESSAGE_OPEN: &'static str = "<message>";
	pub const MESSAGE_CLOSE: &'static str = "</message>";

	pub fn fix_input(text: &str) -> String {
		format!("{}\n{}\n{}", Self::MESSAGE_OPEN, text, Self::MESSAGE_CLOSE)
	}

	pub const FIX_SYSTEM: &'static str = "Proofread the message between <message> and </message>. Correct only clear mistakes in spelling, grammar, capitalization and punctuation. Change nothing else: keep the writer's words, style, short forms, emoji, numbers and line breaks. Copy placeholders like {{1}} exactly once. If there are no mistakes, return the message exactly as it is. Reply with only the corrected message.";

	pub fn fix_turns(text: &str) -> Vec<PromptTurn> {
		vec![
			PromptTurn::system(Self::FIX_SYSTEM),
			PromptTurn::user(Self::fix_input(text)),
		]
	}

	pub fn style_section(rules: &[String]) -> String {
		let clean: Vec<&str> = rules.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
		if clean.is_empty() {
			return String::new();
		}
		let mut out = String::from("\n\nThe writer's own style. Follow it unless it would change the meaning:\n");
		for rule in clean {
			out.push_str("- ");
			out.push_str(rule);
			out.push('\n');
		}
		out
	}

	pub fn tone_system(mode: &Mode, style_rules: &[String]) -> String {
		format!(
			"Rewrite the message in a {} tone. {}\nKeep every point of the draft and add nothing. Keep who does what, and keep questions as questions. Fix grammar and spelling. Copy placeholders like {{{{1}}}} exactly once. No em dashes. Reply with only the rewritten message.{}",
			mode.label.to_lowercase(),
			mode.instruction,
			Self::style_section(style_rules)
		)
	}

	pub fn tone_turns(text: &str, mode: &Mode, style_rules: &[String]) -> Vec<PromptTurn> {
		vec![
			PromptTurn::system(Self::tone_system(mode, style_rules)),
			PromptTurn::user(text),
		]
	}

	pub fn turns_for(text: &str, mode: &Mode, style_rules: &[String]) -> Vec<PromptTurn> {
		if mode.is_fix() {
			Self::fix_turns(text)
		} else {
			Self::tone_turns(text, mode, style_rules)
		}
	}

	/// Room for the answer, capped for safety.
	pub fn max_tokens(text: &str, mode: &Mode) -> usize {
		let approx_tokens = (text.chars().count() / 3).max(16);
		if mode.is_fix() {
			return (approx_tokens * 8 / 5 + 48).min(2048);
		}
		let factor = if mode.id == "concise" { 1.35 } else { 2.2 };
		((approx_tokens as f64 * factor) as usize + 48).min(2048)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn fix_prompt_keeps_the_message_between_tags() {
		let turns = Prompts::fix_turns("helo");
		assert_eq!(turns.len(), 2);
		assert_eq!(turns[0].content, Prompts::FIX_SYSTEM);
		assert_eq!(turns[1].content, "<message>\nhelo\n</message>");
	}

	#[test]
	fn tone_prompt_includes_style_rules() {
		let mode = mode_by_id(&[], "professional");
		let turns = Prompts::tone_turns("hey", &mode, &["never use exclamation marks".into()]);
		assert!(
			turns[0]
				.content
				.starts_with("Rewrite the message in a professional tone.")
		);
		assert!(turns[0].content.contains("- never use exclamation marks"));
	}

	#[test]
	fn custom_tones_are_selectable() {
		let custom = vec![crate::settings::CustomTone {
			id: "custom-1".into(),
			label: "Polite".into(),
			instruction: "Be polite.".into(),
		}];
		let mode = mode_by_id(&custom, "custom-1");
		assert_eq!(mode.label, "Polite");
		assert_eq!(mode.instruction, "Be polite.");
	}

	#[test]
	fn max_tokens_is_bounded() {
		let fix = Mode::fix();
		assert_eq!(Prompts::max_tokens("short", &fix), 73);
		assert_eq!(Prompts::max_tokens(&"a".repeat(6000), &fix), 2048);
	}
}
