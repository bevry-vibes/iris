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

const PREAMBLES: [&str; 29] = [
	"corrected message:",
	"corrected text:",
	"corrected:",
	"here is the corrected message:",
	"here's the corrected message:",
	"output:",
	"rewritten message:",
	"here is the rewritten message:",
	"here's the rewritten message:",
	"here is a rewritten message:",
	"here's a rewritten message:",
	"rewritten text:",
	"clearer version:",
	"here is a clearer version:",
	"here's a clearer version:",
	"friendlier version:",
	"here is a friendlier version:",
	"here's a friendlier version:",
	"funnier version:",
	"here is a funnier version:",
	"here's a funnier version:",
	"sure! here is the rewritten message:",
	"sure! here's the rewritten message:",
	"sure, here is the rewritten message:",
	"sure, here's the rewritten message:",
	"sure! here is the rewritten:",
	"sure! here's the rewritten:",
	"sure! here is the corrected:",
	"sure! here's the corrected:",
];

const WRAPPER_TAGS: [&str; 7] = [
	"message",
	"response",
	"rewritten",
	"rewrite",
	"result",
	"output",
	"answer",
];

static WRAPPER_TOKEN_RE: LazyLock<Regex> =
	LazyLock::new(|| Regex::new(r"(?i)</?(?:message|response|rewritten|rewrite|result|output|answer)\s*>").unwrap());

static TRAILING_CHAT_RE: LazyLock<Regex> = LazyLock::new(|| {
	Regex::new(r"(?i)\s*(?:hope (?:you're|you are) doing (?:well|great|good)|thanks for the update)\s*[.!]*\s*$")
		.unwrap()
});

fn starts_with_ci(s: &str, prefix: &str) -> bool {
	s.get(..prefix.len())
		.is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn normalize_ws_ci(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Extracts text inside model wrapper elements such as `<response>...</response>`.
/// When a model repeats its rewrite both outside and inside the element, or wraps the same
/// answer in multiple elements, only one copy survives.
fn stripping_wrapped_blocks(text: &str) -> String {
	let lower = text.to_ascii_lowercase();
	let mut blocks: Vec<String> = Vec::new();
	let mut cursor = 0usize;
	let mut found = false;
	while cursor < text.len() {
		let mut next: Option<(usize, usize, &'static str)> = None;
		for tag in WRAPPER_TAGS {
			let open = format!("<{tag}>");
			if let Some(rel) = lower[cursor..].find(&open) {
				let open_start = cursor + rel;
				if next.is_none_or(|(best, _, _)| open_start < best) {
					next = Some((open_start, open_start + open.len(), tag));
				}
			}
		}
		let Some((_, open_end, tag)) = next else {
			break;
		};
		let close = format!("</{tag}>");
		let Some(rel_close) = lower[open_end..].find(&close) else {
			cursor = open_end;
			continue;
		};
		let close_start = open_end + rel_close;
		let inside = fast_trim_whitespace(&text[open_end..close_start]);
		found = true;
		if !inside.is_empty() {
			let inner = stripping_wrapped_blocks(&inside);
			let value = fast_trim_whitespace(&inner);
			let key = normalize_ws_ci(&value);
			if !key.is_empty() && !blocks.iter().any(|block| normalize_ws_ci(block) == key) {
				blocks.push(value);
			}
		}
		cursor = close_start + close.len();
	}
	if found { blocks.join("\n\n") } else { text.to_string() }
}

fn removing_slash_think(text: &str) -> String {
	if !text.contains('/') {
		return text.to_string();
	}
	let lower = text.to_ascii_lowercase();
	let mut out = String::with_capacity(text.len());
	let mut pos = 0;
	while pos < text.len() {
		if let Some(rel) = lower[pos..].find("/think") {
			let start = pos + rel;
			let end = start + "/think".len();
			if text[end..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
				out.push_str(&text[pos..end]);
				pos = end;
				continue;
			}
			out.push_str(&text[pos..start]);
			pos = end;
		} else {
			out.push_str(&text[pos..]);
			break;
		}
	}
	out
}

/// Removes an accidental repeat of the whole answer. A repetition the writer wrote themselves
/// is kept untouched.
pub fn removing_duplicated_text(text: &str, original: &str) -> String {
	let t = text.trim();
	if t.is_empty() || normalize_ws_ci(original) == normalize_ws_ci(t) {
		return t.to_string();
	}
	let mut splits: Vec<usize> = t.match_indices('\n').map(|(i, _)| i + 1).collect();
	for sep in [". ", "! ", "? "] {
		splits.extend(t.match_indices(sep).map(|(i, _)| i + sep.len()));
	}
	splits.sort_unstable();
	splits.dedup();
	for split in splits {
		if split >= t.len() {
			continue;
		}
		let left = t[..split].trim();
		let right = t[split..].trim();
		if !left.is_empty() && normalize_ws_ci(left) == normalize_ws_ci(right) {
			return left.to_string();
		}
	}
	t.to_string()
}

/// Trims a chatty sign-off the model added when the writer did not use one.
pub fn trimming_trailing_chat_filler(text: &str, original: &str) -> String {
	let draft = fast_trim_whitespace(original);
	if TRAILING_CHAT_RE.is_match(&draft) {
		return text.to_string();
	}
	let trimmed = TRAILING_CHAT_RE.replace(text, "");
	let trimmed = fast_trim_whitespace(&trimmed);
	if trimmed.is_empty() { text.to_string() } else { trimmed }
}

/// Strips wrappers small models add: preambles, `<message>`/`<response>` tags, code fences,
/// quotes, stray `/think` markers, and duplicate copies of the whole answer.
pub fn clean(text: &str, draft: &str) -> String {
	let mut t = fast_trim_whitespace(&removing_slash_think(text));
	let trimmed_draft = fast_trim_whitespace(draft);
	if t.contains('<') {
		for _ in 0..4 {
			let extracted = stripping_wrapped_blocks(&t);
			let stripped = WRAPPER_TOKEN_RE.replace_all(&extracted, "");
			let next = fast_trim_whitespace(&stripped);
			if next == t {
				break;
			}
			t = next;
		}
	}
	if let Some(first) = t.chars().next()
		&& matches!(first.to_ascii_lowercase(), 'c' | 'h' | 'o' | 'r' | 'f' | 's')
	{
		for preamble in PREAMBLES {
			if starts_with_ci(&t, preamble) && !starts_with_ci(&trimmed_draft, preamble) {
				t = fast_trim_whitespace(&t[preamble.len()..]).to_string();
			}
		}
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
	t = trimming_trailing_chat_filler(&t, &trimmed_draft);
	removing_duplicated_text(&t, &trimmed_draft)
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

fn flips_i_to_you_lower(output_lower: &str, input_lower: &str) -> bool {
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
	let count =
		|words: &HashSet<String>, set: &HashSet<&str>| words.iter().filter(|w| set.contains(w.as_str())).count();
	let in_me = count(&in_words, &me);
	let in_you = count(&in_words, &you);
	let out_me = count(&out_words, &me);
	let out_you = count(&out_words, &you);
	in_me > 0 && in_you == 0 && out_you > 0 && out_you >= out_me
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

/// Phrases that mean the model is chatting with the writer, explaining its output, or adding
/// assistant boilerplate instead of returning the rewritten draft. They are rejected even when
/// the answer quotes some of the draft's words.
const HARD_CHAT_MARKERS: &[&str] = &[
	"here is the rewritten",
	"here's the rewritten",
	"here is a rewritten",
	"here's a rewritten",
	"here is a clearer",
	"here's a clearer",
	"here is the clearer",
	"here's the clearer",
	"here is a friendlier",
	"here's a friendlier",
	"here is the friendlier",
	"here's the friendlier",
	"here is a funnier",
	"here's a funnier",
	"here is the funnier",
	"here's the funnier",
	"rewritten message:",
	"rewritten text:",
	"rewritten version:",
	"clearer version:",
	"friendlier version:",
	"funnier version:",
	"sure! here",
	"sure, here",
	"certainly! here",
	"of course! here",
	"here you go",
	"as requested",
	"note: this is a",
	"this structure ensures",
	"the rewritten message",
	"the rewritten text",
	"here's what you should do",
	"here is what you should do",
	"**step",
	"hope this helps",
	"i hope this helps",
	"i hope that helps",
	"would you like me to",
	"do you want me to",
	"i'm here to help",
	"i'm here to fix",
	"i am here to help",
	"i can help with that",
	"i can help you",
	"i can assist",
	"how can i help",
	"is there anything else",
	"anything else i can help",
	"anything else i can do",
	"sorry to hear",
	"i'm sorry to hear",
	"i understand you're",
	"i understand you are",
	"i understand that you",
	"i see you're",
	"i see you are",
	"don't worry",
	"no worries",
	"let's see if",
	"oh, wait",
	"oh wait",
	"wait, did i",
	"did i say",
	"did i do something",
	"something wrong?",
	"anything i can fix",
	"anything else i can fix",
	"do you need help with",
	"thank you for reaching out",
	"i can rewrite it",
	"i can provide",
	"please provide more details",
	"could you please provide",
	"can you please provide",
	"exclamation mark",
	"no filler",
	"keep every point",
	"add no new facts",
	"keep who does what",
	"placeholder token",
	"em dash",
	"friendly tone",
	"funnier tone",
	"clearer tone",
	"tone instruction",
	"hope you're doing well",
	"hope you are doing well",
	"thanks for sharing",
	"great to hear",
	"what can i do",
	"could you elaborate",
	"can you elaborate",
	"could you share more",
	"could you tell me more",
	"keep your chin up",
	"i'm here to listen",
	"here to listen",
	"friendly ear",
	"i'm here for you",
	"here for you",
	"feel free to reach out",
	"reach out if",
	"if there's anything you'd like",
	"how can i assist",
	"how may i assist",
	"assist you",
	"need advice on",
	"happy to chat",
	"happy to talk",
];

/// Friendly offers and assistant sign-offs that are fine beside a real rewrite, but look like a
/// chat reply when they replace the draft's content.
const SOFT_CHAT_MARKERS: &[&str] = &[
	"let me know if you need further",
	"let me know if you need any further",
	"let me know if you need anything else",
	"let me know if you need help",
	"let me know if there's anything else",
	"let me know if there is anything else",
	"let me know if you have any questions",
	"let me know if you have questions",
	"let me know if i can",
	"let me know what steps",
	"let me know if there are any specific",
	"let me know if you'd like",
	"let me know if you would like",
	"if you need further assistance",
	"if you need any further assistance",
	"feel free to ask",
	"don't hesitate to",
	"do not hesitate to",
	"i'd be happy to help",
	"i would be happy to help",
	"i'm happy to help",
	"i am happy to help",
	"happy to help",
	"i'd be glad to",
	"i would be glad to",
	"glad to help",
	"pleasure to help",
	"happy to rewrite",
	"if you'd like i can",
	"if you would like i can",
	"i appreciate",
	"i hope you",
];

fn marker_added(output_lower: &str, input_lower: &str, marker: &str) -> bool {
	if !output_lower.contains(marker) || input_lower.contains(marker) {
		return false;
	}
	if marker.contains("provide") && input_lower.contains("provide") {
		return false;
	}
	true
}

fn adds_chatty_reply(output_lower: &str, input_lower: &str, keeps_draft: bool) -> bool {
	let input_has_let_me_know = ["let me know", "let me kno", "let me now", "lmk"]
		.iter()
		.any(|phrase| input_lower.contains(phrase));
	for marker in HARD_CHAT_MARKERS {
		if marker_added(output_lower, input_lower, marker) {
			return true;
		}
	}
	if output_lower.contains("glad") && !input_lower.contains("glad") {
		return true;
	}
	if output_lower.contains("excited") && !input_lower.contains("excit") {
		return true;
	}
	if keeps_draft {
		return false;
	}
	if output_lower.contains("let me know") && !input_has_let_me_know {
		return true;
	}
	for marker in SOFT_CHAT_MARKERS {
		if marker.starts_with("let me know") && input_has_let_me_know {
			continue;
		}
		if marker_added(output_lower, input_lower, marker) {
			return true;
		}
	}
	false
}

/// Checks whether the model answered about the text instead of returning the text.
pub fn is_off_task(output: &str, input: &str, is_fix: bool) -> bool {
	let lower = output.to_lowercase();
	let input_lower = input.to_lowercase();
	let keeps_draft = keeps_the_draft_lower(&lower, &input_lower, is_fix);
	if adds_chatty_reply(&lower, &input_lower, keeps_draft) {
		return true;
	}
	if !keeps_draft {
		for marker in OFF_TASK_MARKERS {
			if lower.contains(marker) && !input_lower.contains(marker) {
				return true;
			}
		}
	}
	if flips_you_to_i_lower(&lower, &input_lower) || flips_i_to_you_lower(&lower, &input_lower) {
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
	let fixed = removing_duplicated_text(&fixed, original);
	evaluate(original, &fixed)
}

pub fn finalize_tone(original: &str, restored: &str) -> String {
	let without_emoji = removing_added_emoji(restored, original);
	let without_filler = trimming_trailing_chat_filler(&without_emoji, original);
	let deduplicated = removing_duplicated_text(&without_filler, original);
	let without_dashes = replacing_added_dashes(&deduplicated, original);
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
	fn strips_response_elements_and_duplicate_answers() {
		assert_eq!(
			clean(
				"<response>Hey team, the report is ready.</response>",
				"hey team report ready"
			),
			"Hey team, the report is ready."
		);
		assert_eq!(
			clean(
				"Hey team, the report is ready.\n\n<response>Hey team, the report is ready.</response>",
				"hey team report ready"
			),
			"Hey team, the report is ready."
		);
		assert_eq!(
			clean(
				"<response>Hey team, the report is ready.</response><response>Hey team, the report is ready.</response>",
				"hey team report ready"
			),
			"Hey team, the report is ready."
		);
		assert_eq!(
			clean(
				"Hey team, the report is ready.\n\nHey team, the report is ready.",
				"hey team report ready"
			),
			"Hey team, the report is ready."
		);
		assert_eq!(
			clean("No. No.", "No. No."),
			"No. No.",
			"the writer's own repetition stays"
		);
		assert_eq!(clean("Hey. Hello. Hey. Hello.", "hey hello"), "Hey. Hello.");
		assert_eq!(clean("<message>\nhello\n</message> /think", "helo"), "hello");
		assert_eq!(clean("Sure! Here is the rewritten message: hello", "helo"), "hello");
		assert_eq!(clean("Hello team. Hope you're doing great!", "hey team"), "Hello team.");
		assert_eq!(clean("Hello team. Thanks for the update.", "hey team"), "Hello team.");
		assert_eq!(
			clean(
				"Hello team. Hope you're doing great!",
				"Hello team. Hope you're doing great!"
			),
			"Hello team. Hope you're doing great!"
		);
		assert_eq!(
			clean("Hope you're doing great!", "hey team"),
			"Hope you're doing great!"
		);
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
	fn trims_added_chat_signoffs_after_emoji_cleanup() {
		assert_eq!(
			finalize_tone("hey team", "Hello team. Hope you're doing great! 😊"),
			"Hello team."
		);
		assert_eq!(
			finalize_tone(
				"Hello team. Hope you're doing great!",
				"Hello team. Hope you're doing great!"
			),
			"Hello team. Hope you're doing great!"
		);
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
		assert!(is_off_task(
			"Hey, I'm sorry to hear that. Let me know if there's anything else I can help with!",
			"hey team, i has a error in the deploy script",
			false
		));
		assert!(is_off_task(
			"Sure! Here's a clearer version: Hey team, I have an error in the deploy script.",
			"hey team, i has a error in the deploy script",
			false
		));
		assert!(is_off_task(
			"Hey team, I've got a bug! Don't worry, I'm here to fix it!",
			"hey team, i has a error",
			false
		));
		assert!(is_off_task(
			"Please review this PR and let me know if there are any issues.\n\n**Step 1:** Review the PR.",
			"please review this PR and let me know if there are any issues",
			false
		));
		assert!(!is_off_task(
			"Please review this PR and let me know if there are any issues.",
			"pls review this PR and let me know if there are any issues",
			false
		));
		assert!(!is_off_task(
			"Let me know if you have any questions.",
			"lmk if u has any questions",
			false
		));
		assert!(is_off_task(
			"Hey, let me know if you can help fix it.",
			"hey, i has a error in the deploy script",
			false
		));
		assert!(is_off_task(
			"Hey there, it's great to hear you've made the big move! You're not alone, keep your chin up!",
			"i am indonesian who just moved in Australia. i hate my home country because of the racism",
			false
		));
		assert!(!is_off_task(
			"Hey, I'm Indonesian and just moved to Australia. I don't want to go back home because of the racism.",
			"i am indonesian who just moved in Australia. i don't want to go back home because of the racism",
			false
		));
		assert!(is_off_task(
			"Hey, I'm Indonesian and just moved to Australia. Thanks for sharing your thoughts, hope you're doing well.",
			"i am indonesian who just moved in Australia. i hate my home country",
			false
		));
		assert!(is_off_task(
			"Hey, can you send me the report by tomorrow? Oh, I'm so glad you're on time!",
			"hey can u send me the report by tomorrow",
			false
		));
		assert!(!is_off_task(
			"Please send me the report by tomorrow.",
			"hey can u send me the report by tomorrow",
			false
		));
		assert!(is_off_task("(here is a note)", "fix my grammar", true));
		assert!(indicates_no_change("Nothing to correct. The text is already fine."));
	}
}
