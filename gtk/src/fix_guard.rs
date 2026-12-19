//! Cleanup and guards for model answers, ported from Iris `Sources/IrisCore/FixGuard.swift`
//! and `Sources/IrisCore/Rewriter.swift` (MIT License, Copyright (c) 2026 the Iris authors).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::diff::{self, Seg, changed_words, word_count};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictKind {
	Unchanged,
	Minor,
	Heavy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
	pub kind: VerdictKind,
	pub text: String,
	pub segments: Vec<Seg>,
}

impl Verdict {
	pub fn changed_words(&self) -> usize {
		changed_words(&self.segments)
	}
}

pub const HEAVY_EDIT_RATIO: f64 = 0.4;
pub const MIN_WORDS_TO_JUDGE: usize = 6;

pub fn fast_trim_whitespace(s: &str) -> String {
	s.trim().to_string()
}

pub fn preserving_outer_whitespace(original: &str, text: &str) -> String {
	if original.chars().all(char::is_whitespace) {
		return original.to_string();
	}
	let leading: String = original.chars().take_while(|c| c.is_whitespace()).collect();
	let trailing: String = original
		.chars()
		.rev()
		.take_while(|c| c.is_whitespace())
		.collect::<String>()
		.chars()
		.rev()
		.collect();
	let inner = text.trim();
	format!("{leading}{inner}{trailing}")
}

const PREAMBLES: [&str; 7] = [
	"corrected message:",
	"corrected text:",
	"corrected:",
	"here is the corrected message:",
	"here's the corrected message:",
	"output:",
	"rewritten message:",
];

fn starts_with_ci(s: &str, prefix: &str) -> bool {
	s.get(..prefix.len())
		.is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Strips wrappers small models add: preambles, `<message>` tags, code fences, and quotes
/// that the writer did not use.
pub fn clean(text: &str, draft: &str) -> String {
	let mut t = fast_trim_whitespace(text);
	let trimmed_draft = fast_trim_whitespace(draft);
	if let Some(first) = t.chars().next()
		&& matches!(first.to_ascii_lowercase(), 'c' | 'h' | 'o' | 'r')
	{
		for preamble in PREAMBLES {
			if starts_with_ci(&t, preamble) && !starts_with_ci(&trimmed_draft, preamble) {
				t = fast_trim_whitespace(&t[preamble.len()..]).to_string();
			}
		}
	}
	if let Some(rest) = t.strip_prefix(crate::prompts::Prompts::MESSAGE_OPEN) {
		t = fast_trim_whitespace(rest).to_string();
	}
	if let Some(rest) = t.strip_suffix(crate::prompts::Prompts::MESSAGE_CLOSE) {
		t = fast_trim_whitespace(rest).to_string();
	}
	if t.starts_with("```") && t.ends_with("```") && t.chars().count() >= 6 {
		t = fast_trim_whitespace(&t[3..t.len() - 3]).to_string();
	}
	for (open, close) in [("\"", "\""), ("“", "”")] {
		if t.starts_with(open)
			&& t.ends_with(close)
			&& t.chars().count() >= 2
			&& !(trimmed_draft.starts_with(open) && trimmed_draft.ends_with(close))
		{
			let inner: String = t
				.chars()
				.skip(1)
				.collect::<String>()
				.chars()
				.rev()
				.skip(1)
				.collect::<String>()
				.chars()
				.rev()
				.collect();
			if !inner.contains(open) {
				t = inner;
			}
		}
	}
	t
}

fn label_regex(label: &str) -> Option<Regex> {
	let escape = regex::escape(label.trim());
	if escape.is_empty() {
		return None;
	}
	let pattern =
		format!(r#"^\s*(?:\*\*)?{escape}(?:\s+(?:tone|version|rewrite|message))?(?:\*\*)?\s*[:：]\s*(?:\*\*)?\s*"#);
	Regex::new(&format!("(?i){pattern}")).ok()
}

/// Drops a tone label the model put before its answer, unless the draft starts with it too.
pub fn removing_label(text: &str, label: &str, original: &str) -> String {
	if label.trim().is_empty() {
		return text.to_string();
	}
	let probe_len = label.chars().count() + 64;
	let probe: String = text.chars().take(probe_len).collect();
	if !probe.contains(':') && !probe.contains('：') {
		return text.to_string();
	}
	let Some(regex) = label_regex(label) else {
		return text.to_string();
	};
	let original_probe: String = original.chars().take(probe_len).collect();
	if regex.is_match(&original_probe) {
		return text.to_string();
	}
	if let Some(found) = regex.find(text) {
		return text[found.end()..].to_string();
	}
	text.to_string()
}

static CONTROL_TOKEN_RE: LazyLock<Regex> =
	LazyLock::new(|| Regex::new(r"<\|[a-z_]+\|?>|<[a-z_]+\|>|</?(?:start|end)_of_turn>").unwrap());

/// Removes model reasoning blocks and leaked control tokens.
pub fn strip_thinking(text: &str) -> String {
	if !text.contains('<') {
		return text.to_string();
	}
	let mut t = text.to_string();
	for (open, close) in [
		(" thinking", "</think>"),
		("<thought>", "</thought>"),
		("<|channel>", "<channel|>"),
	] {
		while let Some(start) = t.find(open) {
			let after_open = start + open.len();
			if let Some(rel_end) = t[after_open..].find(close) {
				let end = after_open + rel_end + close.len();
				t.replace_range(start..end, "");
			} else {
				break;
			}
		}
		if let Some(end) = t.rfind(close) {
			if !t.contains(open) {
				t = t[end + close.len()..].to_string();
			}
		}
		if let Some(start) = t.find(open) {
			t.truncate(start);
		}
	}
	if t.contains('<') {
		t = CONTROL_TOKEN_RE.replace_all(&t, "").to_string();
	}
	t
}

/// Capitalizes standalone English "i" and its contractions.
pub fn capitalizing_i(text: &str) -> String {
	if !text.contains('i') {
		return text.to_string();
	}
	let chars: Vec<char> = text.chars().collect();
	let mut out = String::with_capacity(text.len());
	let mut i = 0;
	while i < chars.len() {
		let c = chars[i];
		if c != 'i' {
			out.push(c);
			i += 1;
			continue;
		}
		let prev = i.checked_sub(1).map(|idx| chars[idx]);
		let prev_blocks =
			prev.is_some_and(|p| p.is_alphanumeric() || matches!(p, '_' | '.' | '\'' | '’' | '{' | '}' | '-'));
		let next = chars.get(i + 1).copied();
		let next_ok = match next {
			Some('\'') | Some('’') => {
				let rest: String = chars[i + 2..].iter().take(3).collect::<String>().to_lowercase();
				rest.starts_with("m") && !rest.starts_with("me")
					|| rest.starts_with("ll")
					|| rest.starts_with("ve")
					|| rest.starts_with("d")
			}
			Some(c) => c.is_whitespace() || matches!(c, ',' | '!' | '?' | ';' | '"'),
			None => true,
		};
		let at_line_list_marker = next == Some('.') && chars.get(i + 2).is_none_or(|c| !c.is_alphanumeric()) && {
			let line_start = chars[..i].iter().rposition(|c| *c == '\n').map(|p| p + 1).unwrap_or(0);
			let prefix: String = chars[line_start..i].iter().collect();
			prefix.chars().all(|c| c == ' ' || c == '\t') && prefix.chars().count() <= 12
		};
		let next_is_period_end =
			next == Some('.') && chars.get(i + 2).is_none_or(|c| !c.is_alphanumeric()) && !at_line_list_marker;
		let should_capitalize = !prev_blocks && (next_ok || next_is_period_end) && !at_line_list_marker;
		out.push(if should_capitalize { 'I' } else { c });
		i += 1;
	}
	out
}

static EM_DASH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]*—[ \t]*").unwrap());
static EN_DASH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+–[ \t]*").unwrap());

fn replacing_dashes(regex: &Regex, text: &str, require_after_space_or_end: bool) -> String {
	let mut out = String::with_capacity(text.len());
	let mut cursor = 0;
	for m in regex.find_iter(text) {
		if require_after_space_or_end {
			let after = text[m.end()..].chars().next();
			if after.is_some_and(|c| !c.is_whitespace()) {
				continue;
			}
		}
		out.push_str(&text[cursor..m.start()]);
		cursor = m.end();
		let next = text[cursor..].chars().next();
		if out.is_empty() || next.is_none() || next.is_some_and(|c| c == '\n' || c == '\r' || ",.!?;:".contains(c)) {
			continue;
		}
		let prev = out.chars().next_back();
		if prev == Some('\n') || prev == Some('\r') {
			out.push_str(m.as_str());
		} else if prev.is_some_and(|c| ",.!?;:".contains(c)) {
			out.push(' ');
		} else {
			out.push_str(", ");
		}
	}
	out.push_str(&text[cursor..]);
	out
}

/// Replaces em dashes and spaced en dashes that the model added, keeping the writer's dash.
pub fn replacing_added_dashes(output: &str, input: &str) -> String {
	let mut t = output.to_string();
	if !input.contains('—') && output.contains('—') {
		t = replacing_dashes(&EM_DASH_RE, output, false);
	}
	if !input.contains('–') && t.contains('–') {
		t = replacing_dashes(&EN_DASH_RE, &t, true);
	}
	t
}

fn is_emoji_char(c: char) -> bool {
	let v = c as u32;
	matches!(v, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0x20E3)
}

/// Drops emoji the model added that the writer did not use.
pub fn removing_added_emoji(output: &str, input: &str) -> String {
	if output.is_ascii() {
		return output.to_string();
	}
	let allowed: HashSet<char> = input.chars().filter(|c| is_emoji_char(*c)).collect();
	if !output.chars().any(|c| is_emoji_char(c) && !allowed.contains(&c)) {
		return output.to_string();
	}
	let chars: Vec<char> = output.chars().collect();
	let mut kept = String::new();
	let mut in_gap = false;
	for (index, &c) in chars.iter().enumerate() {
		if is_emoji_char(c) && !allowed.contains(&c) {
			in_gap = true;
			continue;
		}
		if in_gap {
			let after_space = kept.chars().next_back().is_none_or(|ch| ch == ' ' || ch == '\t');
			if (c == ' ' || c == '\t') && after_space {
				continue;
			}
			let next = chars.get(index + 1).copied();
			let closes = c == '\n'
				|| c == '\r' || ".,!?".contains(c)
				|| (";:".contains(c) && next.is_none_or(|n| n.is_whitespace()));
			if closes {
				while kept.ends_with(' ') || kept.ends_with('\t') {
					kept.pop();
				}
			}
			in_gap = false;
		}
		kept.push(c);
	}
	if in_gap {
		while kept.ends_with(' ') || kept.ends_with('\t') {
			kept.pop();
		}
	}
	kept
}

/// Judges a Fix answer: unchanged, a real proofread, or a heavy rewrite.
pub fn evaluate(original: &str, corrected: &str) -> Verdict {
	let corrected = preserving_outer_whitespace(original, corrected);
	if corrected == original {
		return Verdict {
			kind: VerdictKind::Unchanged,
			text: corrected,
			segments: if original.is_empty() {
				vec![]
			} else {
				vec![Seg::Same(original.into())]
			},
		};
	}
	let segments = diff::diff(original, &corrected);
	let total = word_count(original).max(1);
	let kind = if segments.iter().all(|s| matches!(s, Seg::Same(_))) {
		VerdictKind::Unchanged
	} else if total >= MIN_WORDS_TO_JUDGE && (changed_words(&segments) as f64) / (total as f64) > HEAVY_EDIT_RATIO {
		VerdictKind::Heavy
	} else {
		VerdictKind::Minor
	};
	Verdict {
		kind,
		text: corrected,
		segments,
	}
}

fn words_lower(s: &str) -> Vec<String> {
	s.split(|c: char| !c.is_alphanumeric())
		.filter(|w| !w.is_empty())
		.map(|w| w.to_lowercase())
		.collect()
}

fn keeps_the_draft_lower(output_lower: &str, input_lower: &str, is_fix: bool) -> bool {
	let draft = words_lower(input_lower);
	if draft.len() < 3 {
		return false;
	}
	let answer: HashSet<String> = words_lower(output_lower).into_iter().collect();
	let kept = draft.iter().filter(|w| answer.contains(*w)).count();
	(kept as f64) / (draft.len() as f64) >= if is_fix { 0.6 } else { 0.3 }
}

fn flips_you_to_i_lower(output_lower: &str, input_lower: &str) -> bool {
	let split_words = |s: &str| -> HashSet<String> {
		s.replace('\u{2019}', "'")
			.split(|c: char| !(c.is_alphabetic() || c == '\''))
			.filter(|w| !w.is_empty())
			.map(|w| w.to_string())
			.collect()
	};
	let you: HashSet<&str> = [
		"you", "your", "you're", "youre", "yours", "u", "ur", "you've", "you'll", "you'd",
	]
	.into_iter()
	.collect();
	let me: HashSet<&str> = ["i", "i'm", "im", "my", "me", "mine", "i've", "i'll", "i'd", "myself"]
		.into_iter()
		.collect();
	let in_words = split_words(input_lower);
	let out_words = split_words(output_lower);
	let has = |words: &HashSet<String>, set: &HashSet<&str>| words.iter().any(|w| set.contains(w.as_str()));
	has(&in_words, &you) && !has(&in_words, &me) && has(&out_words, &me) && !has(&out_words, &you)
}

const OFF_TASK_MARKERS: [&str; 25] = [
	"thinking process",
	"**analyze",
	"**check for",
	"the input is",
	"the user wants",
	"the user is asking",
	"no text provided",
	"nothing to correct",
	"please provide",
	"appears to be gibberish",
	"not a complete sentence",
	"doesn't appear to be",
	"does not appear to be",
	"random letters",
	"i cannot fulfill",
	"i can't fulfill",
	"i cannot rewrite",
	"i can't rewrite",
	"i cannot help",
	"i can't help",
	"i can only rewrite",
	"not sure how to respond",
	"not sure what you mean",
	"could you please clarify",
	"as an ai",
];

/// True when a short model reply says the draft needs no changes.
pub fn indicates_no_change(output: &str) -> bool {
	let lower = output.to_lowercase();
	[
		"nothing to correct",
		"no mistakes",
		"no errors",
		"already correct",
		"no changes needed",
		"no change needed",
		"already fine",
		"looks correct",
		"looks good",
	]
	.iter()
	.any(|marker| lower.contains(marker))
}

/// Checks whether the model answered about the text instead of returning the text.
pub fn is_off_task(output: &str, input: &str, is_fix: bool) -> bool {
	let lower = output.to_lowercase();
	let input_lower = input.to_lowercase();
	if !keeps_the_draft_lower(&lower, &input_lower, is_fix) {
		for marker in OFF_TASK_MARKERS {
			if lower.contains(marker) && !input_lower.contains(marker) {
				return true;
			}
		}
	}
	if flips_you_to_i_lower(&lower, &input_lower) {
		return true;
	}
	let trimmed = output.trim();
	let input_trimmed = input.trim();
	let wrapped_note = matches!(
		(trimmed.chars().next(), trimmed.chars().next_back()),
		(Some('('), Some(')')) | (Some('['), Some(']'))
	);
	if wrapped_note && !input_trimmed.starts_with(trimmed.chars().next().unwrap()) {
		return true;
	}
	let in_words = word_count(input).max(1);
	let out_words = word_count(output);
	let allowed = if is_fix { in_words * 2 + 6 } else { in_words * 3 + 12 };
	out_words > allowed
}

/// The message in what the model wrote: no reasoning, no wrappers, no tone label.
pub fn answer(output: &str, mode: &crate::prompts::Mode, original: &str) -> String {
	let stripped = strip_thinking(output);
	let cleaned = clean(&stripped, original);
	removing_label(&cleaned, &mode.label, original)
}

/// Repairs terse "help me good english" / "make me better english" requests into natural
/// English. Small Ollama models often produce awkward literal edits such as "Help me with good
/// English." for these fragments, so this deterministic repair keeps the meaning and voice clear.
fn short_english_request(original: &str) -> Option<String> {
	let trimmed = original.trim();
	if trimmed.is_empty() || trimmed.contains('\n') {
		return None;
	}
	let terminal = trimmed
		.chars()
		.last()
		.filter(|c| matches!(c, '.' | '!' | '?'))
		.unwrap_or('.');
	let words: Vec<String> = trimmed
		.split(|c: char| !c.is_alphanumeric())
		.filter(|w| !w.is_empty())
		.map(|w| w.to_lowercase())
		.collect();
	let words: Vec<&str> = words.iter().map(String::as_str).collect();
	let quality = |word: &str| matches!(word, "good" | "better" | "correct" | "proper" | "nice" | "perfect");
	let reply = match words.as_slice() {
		["help", "me", adj, "english"] if quality(adj) => "Help me improve my English",
		["help", "me", "to", adj, "english"] if quality(adj) => "Help me improve my English",
		["make", "me", "better", "english"] => "Make my English better",
		["make", "me", adj, "english"] if quality(adj) => "Help me improve my English",
		_ => return None,
	};
	Some(format!("{reply}{terminal}"))
}

/// Fix's final cleanup: dashed and emoji guards apply only where Iris applies them.
pub fn finalize_fix(original: &str, restored: &str) -> Verdict {
	let fixed = short_english_request(original).unwrap_or_else(|| replacing_added_dashes(restored, original));
	evaluate(original, &fixed)
}

pub fn finalize_tone(original: &str, restored: &str) -> String {
	let without_emoji = removing_added_emoji(restored, original);
	let without_dashes = replacing_added_dashes(&without_emoji, original);
	preserving_outer_whitespace(original, &without_dashes)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn cleans_model_wrappers() {
		assert_eq!(clean("<message>\nhelo\n</message>", "helo"), "helo");
		assert_eq!(clean("\"hello\"", "hello"), "hello");
		assert_eq!(clean("Corrected: hello", "helo"), "hello");
		assert_eq!(clean("```\nhello\n```", "helo"), "hello");
	}

	#[test]
	fn removes_tone_labels_unless_the_writer_used_one() {
		assert_eq!(
			removing_label("Professional: hello there", "Professional", "hey"),
			"hello there"
		);
		assert_eq!(
			removing_label("Professional: hello", "Professional", "Professional: draft"),
			"Professional: hello"
		);
	}

	#[test]
	fn strips_thinking_blocks() {
		assert_eq!(strip_thinking(" reasoning</think>hello"), "hello");
		assert_eq!(strip_thinking("only reasoning"), "only reasoning");
		assert_eq!(strip_thinking("reasoning"), "reasoning");
	}

	#[test]
	fn capitalizes_standalone_i() {
		assert_eq!(
			capitalizing_i("hey, i have an idea. i'm sure"),
			"hey, I have an idea. I'm sure"
		);
		assert_eq!(capitalizing_i("option i: keep i.e. as is"), "option i: keep i.e. as is");
	}

	#[test]
	fn replaces_added_dashes() {
		assert_eq!(replacing_added_dashes("one — two", "one two"), "one, two");
		assert_eq!(replacing_added_dashes("one — two", "one — two"), "one — two");
		assert_eq!(replacing_added_dashes("9–5", "9-5"), "9–5");
	}

	#[test]
	fn evaluates_unchanged_minor_and_heavy() {
		assert_eq!(evaluate("hello world", "hello world").kind, VerdictKind::Unchanged);
		let minor = evaluate(
			"hey team, i has a error in the deploy script and it dont work today",
			"hey team, I have an error in the deploy script and it doesn't work today",
		);
		assert_eq!(minor.kind, VerdictKind::Minor);
		let heavy = evaluate(
			"one two three four five six seven",
			"totally different words here now today",
		);
		assert_eq!(heavy.kind, VerdictKind::Heavy);
	}

	#[test]
	fn repairs_terse_english_requests() {
		assert_eq!(
			finalize_fix("help me good english", "Help me with good English.").text,
			"Help me improve my English."
		);
		assert_eq!(
			finalize_fix("help me better english!", "Help me with better English!").text,
			"Help me improve my English!"
		);
		assert_eq!(
			finalize_fix("help me to proper english?", "Help me to proper English?").text,
			"Help me improve my English?"
		);
		assert_eq!(
			finalize_fix("make me better english", "Make my English better.").text,
			"Make my English better."
		);
		assert_eq!(
			finalize_fix("make me good english", "Make me good English.").text,
			"Help me improve my English."
		);
		assert_eq!(
			finalize_fix("help me write an email", "Help me write an email.").text,
			"Help me write an email."
		);
	}

	#[test]
	fn detects_off_task_answers() {
		assert!(!is_off_task(
			"hey team, I have an error",
			"hey team, i has a error",
			true
		));
		assert!(is_off_task(
			"Thinking Process: The user wants me to fix this",
			"hey team, i has a error",
			true
		));
		assert!(is_off_task("I'm doing great", "you're doing great", false));
		assert!(is_off_task("(here is a note)", "fix my grammar", true));
		assert!(indicates_no_change("Nothing to correct. The text is already fine."));
	}
}
