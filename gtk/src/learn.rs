//! Learn words the writer puts back after a Replace, matching Iris `WordWatch`.

use crate::diff::{self, Seg};

/// The result Iris put in the editor, kept so later edits can detect a reverted word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedEdit {
	pub result: String,
	pub candidates: Vec<(String, String)>,
}

/// True when `word` stands alone in `text` (no letter or digit either side).
pub fn contains_word(text: &str, word: &str) -> bool {
	if word.is_empty() {
		return false;
	}
	let mut from = 0;
	while let Some(offset) = text[from..].find(word) {
		let start = from + offset;
		let end = start + word.len();
		let before = text[..start].chars().next_back();
		let after = text[end..].chars().next();
		if !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric) {
			return true;
		}
		let Some(first) = text[start..].chars().next() else {
			break;
		};
		from = start + first.len_utf8();
		if from >= text.len() {
			break;
		}
	}
	false
}

/// Extracts the changed word pairs worth watching from a check's diff segments.
pub fn candidates(segments: &[Seg]) -> Vec<(String, String)> {
	diff::changed_word_pairs(segments)
		.into_iter()
		.filter(|(from, to)| !from.is_empty() && !to.is_empty() && from.to_lowercase() != to.to_lowercase())
		.collect()
}

/// Returns the original words the writer put back into `current` after applying `edit`.
pub fn detect_reverted_words(edit: &AppliedEdit, current: &str) -> Vec<String> {
	if current.trim() == edit.result.trim() {
		return Vec::new();
	}
	let mut out = Vec::new();
	for (from, to) in &edit.candidates {
		if contains_word(current, from) && !contains_word(current, to) && !out.contains(from) {
			out.push(from.clone());
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn finds_standalone_words_only() {
		assert!(contains_word("hello Northwind team", "Northwind"));
		assert!(!contains_word("Northwindish team", "Northwind"));
		assert!(!contains_word("xNorthwind", "Northwind"));
		assert!(contains_word("I said \"Northwind\".", "Northwind"));
		assert!(!contains_word("any text", ""));
	}

	#[test]
	fn detects_a_word_the_writer_put_back() {
		let segments = diff::diff("at Northwind we has a plan", "at Northwind we have a plan");
		let edit = AppliedEdit {
			result: "at Northwind we have a plan".into(),
			candidates: candidates(&segments),
		};
		assert_eq!(edit.candidates, vec![("has".to_string(), "have".to_string())]);
		assert!(detect_reverted_words(&edit, "at Northwind we have a plan").is_empty());
		assert_eq!(
			detect_reverted_words(&edit, "at Northwind we has a plan"),
			vec!["has".to_string()]
		);
	}
}
