//! Masks text the model must not change: mentions, links, code, emails, emoji shortcodes,
//! and the user's glossary. Ported from Iris `Sources/IrisCore/Protector.swift` and
//! `Sources/IrisCore/Rewriter.swift` (MIT License, Copyright (c) 2026 the Iris authors).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[0-9]+\}\}").unwrap());

static BUILTIN_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
	vec![
		Regex::new(r"\{\{[0-9]+\}\}").unwrap(),
		Regex::new(r"```[\s\S]*?```").unwrap(),
		Regex::new(r"`[^`\n]+`").unwrap(),
		Regex::new(r"<[^>\s]+>").unwrap(),
		Regex::new(r#"https?://[^\s<>]*[^\s<>.,!?;:)\]'"]"#).unwrap(),
		Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap(),
		Regex::new(r"@\w(?:[\w.\-]*\w)?").unwrap(),
		Regex::new(r"#[\w\-]+").unwrap(),
		Regex::new(r":[a-z0-9_+\-]+:").unwrap(),
	]
});

static EDIT_MARKER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:[✓✔✅]\u{FE0F}?|§)+").unwrap());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
	None,
	Mention,
	Channel,
	Glossary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masked {
	pub text: String,
	/// Original text for placeholder `{{1}}` at index 0, `{{2}}` at index 1, and so on.
	pub originals: Vec<String>,
	pub shown: HashSet<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreError {
	pub missing: Vec<usize>,
	pub duplicated: Vec<usize>,
}

fn is_word_char(c: char) -> bool {
	c.is_alphanumeric() || c == '_'
}

fn parse_placeholder(s: &str) -> Option<usize> {
	let inner = s.strip_prefix("{{")?.strip_suffix("}}")?;
	if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
		return None;
	}
	inner.parse::<usize>().ok()
}

fn placeholder(n: usize) -> String {
	format!("{{{{{n}}}}}")
}

fn is_our_placeholder(found: &str, count: usize) -> bool {
	parse_placeholder(found).is_some_and(|n| n >= 1 && n <= count)
}

fn placeholder_ranges(text: &str, max_index: usize) -> Vec<(usize, usize)> {
	PLACEHOLDER_RE
		.find_iter(text)
		.filter_map(|m| {
			let n = parse_placeholder(m.as_str())?;
			(n >= 1 && n <= max_index).then_some((m.start(), m.end()))
		})
		.collect()
}

fn placeholder_indices(text: &str, max_index: usize) -> HashSet<usize> {
	PLACEHOLDER_RE
		.find_iter(text)
		.filter_map(|m| parse_placeholder(m.as_str()))
		.filter(|n| *n >= 1 && *n <= max_index)
		.collect()
}

fn prev_char(text: &str, byte: usize) -> Option<char> {
	text[..byte].chars().next_back()
}

fn next_char(text: &str, byte: usize) -> Option<char> {
	text[byte..].chars().next()
}

fn boundary_ok(boundary: Boundary, text: &str, start: usize, end: usize) -> bool {
	match boundary {
		Boundary::None => true,
		Boundary::Mention => prev_char(text, start).is_none_or(|c| !is_word_char(c) && c != '@'),
		Boundary::Channel => prev_char(text, start).is_none_or(|c| !is_word_char(c) && c != '&'),
		Boundary::Glossary => {
			prev_char(text, start).is_none_or(|c| !is_word_char(c))
				&& next_char(text, end).is_none_or(|c| !is_word_char(c))
		}
	}
}

fn substitute(text: &str, originals: &[String], max_index: usize, allowed: Option<&HashSet<usize>>) -> String {
	if originals.is_empty() {
		return text.to_string();
	}
	let mut out = String::with_capacity(text.len());
	let mut cursor = 0;
	for m in PLACEHOLDER_RE.find_iter(text) {
		let Some(n) = parse_placeholder(m.as_str()) else {
			continue;
		};
		if n < 1 || n > max_index {
			continue;
		}
		if allowed.is_some_and(|set| !set.contains(&n)) {
			continue;
		}
		out.push_str(&text[cursor..m.start()]);
		out.push_str(&originals[n - 1]);
		cursor = m.end();
	}
	out.push_str(&text[cursor..]);
	out
}

fn apply_pass(
	text: &mut String,
	originals: &mut Vec<String>,
	pass_index: usize,
	is_glossary_or_later: bool,
	regex: &Regex,
	boundary: Boundary,
) {
	let before = originals.len();
	let spans: Vec<(usize, usize, String)> = regex
		.find_iter(text)
		.filter(|m| boundary_ok(boundary, text, m.start(), m.end()))
		.map(|m| (m.start(), m.end(), m.as_str().to_string()))
		.collect();
	if spans.is_empty() {
		return;
	}
	let protected = if before > 0 {
		placeholder_ranges(text, before)
	} else {
		Vec::new()
	};
	let mut rebuilt = String::with_capacity(text.len());
	let mut cursor = 0;
	let mut changed = false;
	for (start, end, found) in spans {
		if start < cursor {
			continue;
		}
		if is_our_placeholder(&found, before) {
			continue;
		}
		if !protected.is_empty() {
			let touches = protected.iter().any(|&(ps, pe)| {
				let overlaps = start < pe && ps < end;
				if !overlaps {
					return false;
				}
				if is_glossary_or_later {
					return true;
				}
				let encloses = start <= ps && end >= pe;
				!encloses
			});
			if touches {
				continue;
			}
		}
		rebuilt.push_str(&text[cursor..start]);
		let original = if pass_index > 0 && before > 0 {
			substitute(&found, originals, before, None)
		} else {
			found
		};
		originals.push(original);
		rebuilt.push_str(&placeholder(originals.len()));
		cursor = end;
		changed = true;
	}
	if changed {
		rebuilt.push_str(&text[cursor..]);
		*text = rebuilt;
	}
}

fn glossary_regex(glossary: &[String]) -> Option<Regex> {
	let mut seen = HashSet::new();
	let mut terms: Vec<&str> = Vec::new();
	for raw in glossary {
		let trimmed = raw.trim();
		if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
			terms.push(trimmed);
		}
	}
	if terms.is_empty() {
		return None;
	}
	terms.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then_with(|| a.cmp(b)));
	let alternation = terms.iter().map(|t| regex::escape(t)).collect::<Vec<_>>().join("|");
	Regex::new(&format!("(?:{alternation})")).ok()
}

/// Drops placeholder tokens the model invented that do not correspond to masked input spans.
fn removing_unknown_placeholders(output: &str, masked: &Masked) -> String {
	if !output.contains("{{") {
		return output.to_string();
	}
	let mut marked = String::with_capacity(output.len());
	let mut cursor = 0;
	let mut removed = false;
	for m in PLACEHOLDER_RE.find_iter(output) {
		let Some(n) = parse_placeholder(m.as_str()) else {
			continue;
		};
		if masked.shown.contains(&n) {
			continue;
		}
		marked.push_str(&output[cursor..m.start()]);
		marked.push('\u{1}');
		cursor = m.end();
		removed = true;
	}
	if !removed {
		return output.to_string();
	}
	marked.push_str(&output[cursor..]);
	let chars: Vec<char> = marked.chars().collect();
	let mut out = String::with_capacity(marked.len());
	let mut i = 0;
	while i < chars.len() {
		if chars[i] != '\u{1}' {
			out.push(chars[i]);
			i += 1;
			continue;
		}
		while i < chars.len() && chars[i] == '\u{1}' {
			i += 1;
		}
		let mut j = i;
		while matches!(chars.get(j), Some(' ' | '\t')) {
			j += 1;
		}
		let next = chars.get(j).copied();
		let line_start = out.is_empty()
			|| out
				.rsplit('\n')
				.next()
				.is_some_and(|line| line.chars().all(|c| c == ' ' || c == '\t'));
		match next {
			None => {
				while out.ends_with(' ') || out.ends_with('\t') {
					out.pop();
				}
				if line_start && out.ends_with('\n') {
					out.pop();
					if out.ends_with('\r') {
						out.pop();
					}
				}
				i = j;
			}
			Some('\n') | Some('\r') => {
				while out.ends_with(' ') || out.ends_with('\t') {
					out.pop();
				}
				i = j;
				if line_start {
					if chars.get(i) == Some(&'\r') {
						i += 1;
					}
					if chars.get(i) == Some(&'\n') {
						i += 1;
					}
				}
			}
			Some(c) => {
				if line_start {
					while out.ends_with(' ') || out.ends_with('\t') {
						out.pop();
					}
				}
				if j > i || line_start {
					i = j;
					if !line_start
						&& !matches!(out.chars().next_back(), Some(' ' | '\t' | '\n' | '\r'))
						&& !".,!?;:".contains(c)
					{
						out.push(' ');
					}
				} else if out.ends_with(' ') || out.ends_with('\t') {
					if ".,!?;:".contains(c) {
						while out.ends_with(' ') || out.ends_with('\t') {
							out.pop();
						}
					}
				} else if out.chars().next_back().is_some_and(|p| p.is_alphanumeric()) && c.is_alphanumeric() {
					out.push(' ');
				}
			}
		}
	}
	out
}

pub struct Protector {
	pub glossary: Vec<String>,
}

impl Protector {
	pub fn new(glossary: &[String]) -> Self {
		Self {
			glossary: glossary.to_vec(),
		}
	}

	pub fn mask(&self, input: &str, mask_edit_markers: bool) -> Masked {
		let mut text = input.to_string();
		let mut originals: Vec<String> = Vec::new();
		let boundaries = [
			Boundary::None,
			Boundary::None,
			Boundary::None,
			Boundary::None,
			Boundary::None,
			Boundary::None,
			Boundary::Mention,
			Boundary::Channel,
			Boundary::None,
		];
		for (pass_index, regex) in BUILTIN_PATTERNS.iter().enumerate() {
			apply_pass(
				&mut text,
				&mut originals,
				pass_index,
				false,
				regex,
				boundaries[pass_index],
			);
		}
		if let Some(regex) = glossary_regex(&self.glossary) {
			apply_pass(
				&mut text,
				&mut originals,
				BUILTIN_PATTERNS.len(),
				true,
				&regex,
				Boundary::Glossary,
			);
		}
		if mask_edit_markers {
			apply_pass(
				&mut text,
				&mut originals,
				BUILTIN_PATTERNS.len() + 1,
				true,
				&EDIT_MARKER_RE,
				Boundary::None,
			);
		}
		let shown = if originals.is_empty() {
			HashSet::new()
		} else {
			placeholder_indices(&text, originals.len())
		};
		Masked { text, originals, shown }
	}

	pub fn restore(&self, output: &str, masked: &Masked) -> Result<String, RestoreError> {
		let cleaned = removing_unknown_placeholders(output, masked);
		let output = cleaned.as_str();
		if masked.originals.is_empty() {
			return Ok(output.to_string());
		}
		let max_index = masked.originals.len();
		let mut counts: HashMap<usize, usize> = HashMap::new();
		let mut rebuilt = String::with_capacity(output.len());
		let mut cursor = 0;
		let mut did_substitute = false;
		for m in PLACEHOLDER_RE.find_iter(output) {
			let Some(n) = parse_placeholder(m.as_str()) else {
				continue;
			};
			if n < 1 || n > max_index {
				continue;
			}
			*counts.entry(n).or_default() += 1;
			if masked.shown.contains(&n) {
				rebuilt.push_str(&output[cursor..m.start()]);
				rebuilt.push_str(&masked.originals[n - 1]);
				cursor = m.end();
				did_substitute = true;
			}
		}
		let mut missing = Vec::new();
		let mut duplicated = Vec::new();
		for index in 1..=max_index {
			if !masked.shown.contains(&index) {
				continue;
			}
			let count = counts.get(&index).copied().unwrap_or(0);
			if count == 0 {
				missing.push(index);
			}
			if count > 1 {
				duplicated.push(index);
			}
		}
		if !missing.is_empty() || !duplicated.is_empty() {
			missing.sort_unstable();
			duplicated.sort_unstable();
			return Err(RestoreError { missing, duplicated });
		}
		if !did_substitute {
			return Ok(output.to_string());
		}
		rebuilt.push_str(&output[cursor..]);
		Ok(rebuilt)
	}

	/// Restores placeholders that are present, for partial streamed text.
	pub fn restoring_whats_there(&self, output: &str, masked: &Masked) -> String {
		let cleaned = removing_unknown_placeholders(output, masked);
		if masked.originals.is_empty() {
			return cleaned;
		}
		substitute(&cleaned, &masked.originals, masked.originals.len(), Some(&masked.shown))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn masks_and_restores_protected_spans() {
		let p = Protector::new(&["Kubernetes".into(), "ACME-2041".into()]);
		let masked = p.mask(
			"Hey @alice check https://example.com/x and `code` for Kubernetes (ACME-2041) :tada:!",
			true,
		);
		assert!(!masked.text.contains("@alice"));
		assert!(!masked.text.contains("https://example.com"));
		assert!(!masked.text.contains("Kubernetes"));
		assert!(masked.text.contains("{{1}}"));
		let output = format!("{} and extra", masked.text);
		let restored = p.restore(&output, &masked).unwrap();
		assert!(restored.contains("@alice"));
		assert!(restored.contains("https://example.com/x"));
		assert!(restored.contains("Kubernetes"));
		assert!(restored.contains("ACME-2041"));
		assert!(restored.contains(":tada:"));
	}

	#[test]
	fn errors_when_placeholder_is_lost_or_duplicated() {
		let p = Protector::new(&[]);
		let masked = p.mask("hey @alice", true);
		let lost = p.restore("hey", &masked).unwrap_err();
		assert_eq!(lost.missing, vec![1]);
		let duplicated = p.restore("hey {{1}} {{1}}", &masked).unwrap_err();
		assert_eq!(duplicated.duplicated, vec![1]);
	}

	#[test]
	fn external_placeholders_survive() {
		let p = Protector::new(&[]);
		let masked = p.mask("keep {{3}} here", true);
		assert_eq!(p.restore(&masked.text, &masked).unwrap(), "keep {{3}} here");
	}

	#[test]
	fn glossary_word_boundaries_hold() {
		let p = Protector::new(&["Go".into()]);
		let masked = p.mask("Google Go go", true);
		assert_eq!(masked.text, "Google {{1}} go");
	}

	#[test]
	fn strips_invented_placeholders() {
		let p = Protector::new(&[]);
		let masked = p.mask("hey team", true);
		assert!(masked.originals.is_empty());
		assert_eq!(
			p.restore("Hey team, the deploy is broke! {{1}}", &masked).unwrap(),
			"Hey team, the deploy is broke!"
		);
		assert_eq!(p.restore("{{1}}  \nHey team", &masked).unwrap(), "Hey team");
		assert_eq!(p.restore("Hey team {{1}} there", &masked).unwrap(), "Hey team there");
		let masked = p.mask("hey @alice", true);
		assert_eq!(
			p.restore("Hey {{1}}, extra {{2}} {{3}}", &masked).unwrap(),
			"Hey @alice, extra"
		);
		assert_eq!(p.restoring_whats_there("{{1}} hi {{9}}", &masked), "@alice hi");
	}

	#[test]
	fn streaming_restore_is_lenient() {
		let p = Protector::new(&[]);
		let masked = p.mask("@alice hi", true);
		assert_eq!(p.restoring_whats_there("{{1}} hi there", &masked), "@alice hi there");
	}
}
