//! Word diff and word count, ported from Iris `gpui/src/model.rs` and `Sources/IrisCore/WordDiff.swift`
//! (MIT License, Copyright (c) 2026 the Iris authors).

use unicode_segmentation::UnicodeSegmentation;

/// One piece of the fixed text compared with the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seg {
	Same(String),
	Removed(String),
	Added(String),
}

fn is_word_cluster(g: &str) -> bool {
	g.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn is_space_cluster(g: &str) -> bool {
	!g.is_empty() && g.chars().all(char::is_whitespace)
}

fn placeholder_len(c: &[&str]) -> Option<usize> {
	if c.len() < 5 || c[0] != "{" || c[1] != "{" {
		return None;
	}
	let mut i = 2;
	while i < c.len() && c[i].len() == 1 && c[i].as_bytes()[0].is_ascii_digit() {
		i += 1;
	}
	(i > 2 && i + 1 < c.len() && c[i] == "}" && c[i + 1] == "}").then_some(i + 2)
}

/// Splits text into whitespace runs, words, `{{n}}` placeholders, and single grapheme clusters.
pub fn tokenize(text: &str) -> Vec<String> {
	let clusters: Vec<&str> = text.graphemes(true).collect();
	let mut out = Vec::new();
	let mut i = 0;
	while i < clusters.len() {
		let g = clusters[i];
		let start = i;
		if is_space_cluster(g) {
			while i < clusters.len() && is_space_cluster(clusters[i]) {
				i += 1;
			}
		} else if is_word_cluster(g) {
			loop {
				while i < clusters.len() && is_word_cluster(clusters[i]) {
					i += 1;
				}
				if i + 1 < clusters.len()
					&& (clusters[i] == "'" || clusters[i] == "’")
					&& is_word_cluster(clusters[i + 1])
				{
					i += 1;
					continue;
				}
				break;
			}
		} else if g == "{" && placeholder_len(&clusters[i..]).is_some() {
			i += placeholder_len(&clusters[i..]).unwrap();
		} else {
			i += 1;
		}
		out.push(clusters[start..i].concat());
	}
	out
}

fn myers_diff(a: &[String], b: &[String], max_d: usize) -> Option<Vec<Seg>> {
	let (n, m) = (a.len(), b.len());
	let limit = max_d.min(n + m);
	let offset = limit as isize;
	let width = 2 * limit + 1;
	let mut v = vec![0usize; width];
	let mut trace: Vec<Vec<usize>> = Vec::new();
	let mut found_d: Option<usize> = None;

	'outer: for d in 0..=limit {
		trace.push(v.clone());
		let d_i = d as isize;
		let mut k = -d_i;
		while k <= d_i {
			let idx = (k + offset) as usize;
			let mut x = if k == -d_i || (k != d_i && v[idx - 1] < v[idx + 1]) {
				v[idx + 1]
			} else {
				v[idx - 1] + 1
			};
			let mut y = (x as isize - k) as usize;
			while x < n && y < m && a[x] == b[y] {
				x += 1;
				y += 1;
			}
			v[idx] = x;
			if x == n && y == m {
				found_d = Some(d);
				break 'outer;
			}
			k += 2;
		}
	}

	let d_final = found_d?;
	let mut out = Vec::with_capacity(n + m);
	let (mut x, mut y) = (n, m);
	for d in (1..=d_final).rev() {
		let prev = &trace[d];
		let k = x as isize - y as isize;
		let d_i = d as isize;
		let prev_k = if k == -d_i || (k != d_i && prev[(k - 1 + offset) as usize] < prev[(k + 1 + offset) as usize]) {
			k + 1
		} else {
			k - 1
		};
		let prev_x = prev[(prev_k + offset) as usize];
		let prev_y = (prev_x as isize - prev_k) as usize;
		while x > prev_x && y > prev_y {
			x -= 1;
			y -= 1;
			out.push(Seg::Same(a[x].clone()));
		}
		if x == prev_x {
			y -= 1;
			out.push(Seg::Added(b[y].clone()));
		} else {
			x -= 1;
			out.push(Seg::Removed(a[x].clone()));
		}
	}
	while x > 0 && y > 0 {
		x -= 1;
		y -= 1;
		out.push(Seg::Same(a[x].clone()));
	}
	out.reverse();
	Some(out)
}

fn is_change(s: &Seg) -> bool {
	!matches!(s, Seg::Same(_))
}

fn absorbing_spaces(segments: Vec<Seg>) -> Vec<Seg> {
	let mut out = Vec::new();
	for (index, seg) in segments.iter().enumerate() {
		match seg {
			Seg::Same(s)
				if s.chars().all(char::is_whitespace)
					&& index > 0 && index < segments.len() - 1
					&& is_change(&segments[index - 1])
					&& is_change(&segments[index + 1]) =>
			{
				out.push(Seg::Removed(s.clone()));
				out.push(Seg::Added(s.clone()));
			}
			_ => out.push(seg.clone()),
		}
	}
	let mut grouped = Vec::new();
	let mut removed = Vec::new();
	let mut added = Vec::new();
	for seg in out {
		match seg {
			Seg::Removed(_) => removed.push(seg),
			Seg::Added(_) => added.push(seg),
			Seg::Same(_) => {
				grouped.append(&mut removed);
				grouped.append(&mut added);
				grouped.push(seg);
			}
		}
	}
	grouped.append(&mut removed);
	grouped.append(&mut added);
	grouped
}

fn merge(segments: Vec<Seg>) -> Vec<Seg> {
	let mut out: Vec<Seg> = Vec::new();
	for seg in segments {
		match (out.last_mut(), &seg) {
			(Some(Seg::Same(x)), Seg::Same(y))
			| (Some(Seg::Removed(x)), Seg::Removed(y))
			| (Some(Seg::Added(x)), Seg::Added(y)) => x.push_str(y),
			_ => out.push(seg),
		}
	}
	out
}

/// Computes the word diff between the draft and the answer.
pub fn diff(old: &str, new: &str) -> Vec<Seg> {
	const MAX_DP_CELLS: usize = 4_000_000;
	if old == new {
		return if old.is_empty() {
			vec![]
		} else {
			vec![Seg::Same(old.into())]
		};
	}
	let a = tokenize(old);
	let b = tokenize(new);
	let min_len = a.len().min(b.len());
	let mut prefix = 0;
	while prefix < min_len && a[prefix] == b[prefix] {
		prefix += 1;
	}
	let mut suffix = 0;
	while suffix < (min_len - prefix) && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
		suffix += 1;
	}
	let a_mid = &a[prefix..a.len() - suffix];
	let b_mid = &b[prefix..b.len() - suffix];
	let (n, m) = (a_mid.len(), b_mid.len());

	let mut raw = Vec::with_capacity(a.len() + b.len());
	raw.extend(a[..prefix].iter().map(|s| Seg::Same(s.clone())));
	if n == 0 {
		raw.extend(b_mid.iter().map(|s| Seg::Added(s.clone())));
	} else if m == 0 {
		raw.extend(a_mid.iter().map(|s| Seg::Removed(s.clone())));
	} else if (n + 1) > MAX_DP_CELLS / (m + 1) {
		if let Some(myers) = myers_diff(a_mid, b_mid, 256) {
			raw.extend(myers);
		} else {
			raw.extend(a_mid.iter().map(|s| Seg::Removed(s.clone())));
			raw.extend(b_mid.iter().map(|s| Seg::Added(s.clone())));
		}
	} else {
		let stride = m + 1;
		let mut lcs = vec![0u32; (n + 1) * stride];
		for i in (0..n).rev() {
			let row = i * stride;
			let next = row + stride;
			for j in (0..m).rev() {
				lcs[row + j] = if a_mid[i] == b_mid[j] {
					lcs[next + j + 1] + 1
				} else {
					lcs[next + j].max(lcs[row + j + 1])
				};
			}
		}
		let (mut i, mut j) = (0, 0);
		while i < n && j < m {
			if a_mid[i] == b_mid[j] {
				raw.push(Seg::Same(a_mid[i].clone()));
				i += 1;
				j += 1;
			} else if lcs[(i + 1) * stride + j] >= lcs[i * stride + j + 1] {
				raw.push(Seg::Removed(a_mid[i].clone()));
				i += 1;
			} else {
				raw.push(Seg::Added(b_mid[j].clone()));
				j += 1;
			}
		}
		raw.extend(a_mid[i..].iter().map(|s| Seg::Removed(s.clone())));
		raw.extend(b_mid[j..].iter().map(|s| Seg::Added(s.clone())));
	}
	raw.extend(a[a.len() - suffix..].iter().map(|s| Seg::Same(s.clone())));
	merge(absorbing_spaces(raw))
}

fn word_tokens(s: &str) -> Vec<String> {
	tokenize(s)
		.into_iter()
		.filter(|token| token.chars().any(char::is_alphanumeric))
		.collect()
}

/// Pairs the removed and added words in each change run, for explanation and word guidance.
pub fn changed_word_pairs(segments: &[Seg]) -> Vec<(String, String)> {
	fn flush(removed: &mut Vec<String>, added: &mut Vec<String>, out: &mut Vec<(String, String)>) {
		let count = removed.len().max(added.len());
		for index in 0..count {
			let from = removed.get(index).cloned().unwrap_or_default();
			let to = added.get(index).cloned().unwrap_or_default();
			if !from.is_empty() || !to.is_empty() {
				out.push((from, to));
			}
		}
		removed.clear();
		added.clear();
	}
	let mut out = Vec::new();
	let mut removed = Vec::new();
	let mut added = Vec::new();
	for segment in segments {
		match segment {
			Seg::Removed(s) => removed.extend(word_tokens(s)),
			Seg::Added(s) => added.extend(word_tokens(s)),
			Seg::Same(_) => flush(&mut removed, &mut added, &mut out),
		}
	}
	flush(&mut removed, &mut added, &mut out);
	out
}

/// Counts words the same way as the Iris `FixGuard.wordCount` helper.
pub fn word_count(s: &str) -> usize {
	let mut count = 0usize;
	let mut in_word = false;
	let mut has_alnum = false;
	let chars: Vec<char> = s.chars().collect();
	for (i, &c) in chars.iter().enumerate() {
		if c.is_alphanumeric() {
			in_word = true;
			has_alnum = true;
		} else if (c == '\'' || c == '\u{2019}') && in_word && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric()) {
			continue;
		} else {
			if in_word && has_alnum {
				count += 1;
			}
			in_word = false;
			has_alnum = false;
		}
	}
	if in_word && has_alnum {
		count += 1;
	}
	count
}

/// Counts changed words: each run of changes counts the larger of removed and added words.
pub fn changed_words(segments: &[Seg]) -> usize {
	let (mut changed, mut removed, mut added) = (0usize, 0usize, 0usize);
	for seg in segments {
		match seg {
			Seg::Removed(s) => removed += word_count(s),
			Seg::Added(s) => added += word_count(s),
			Seg::Same(_) => {
				changed += removed.max(added);
				removed = 0;
				added = 0;
			}
		}
	}
	changed + removed.max(added)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn unchanged_text_is_one_same_segment() {
		assert_eq!(
			diff("hello world", "hello world"),
			vec![Seg::Same("hello world".into())]
		);
	}

	#[test]
	fn reports_removed_and_added_words() {
		let segments = diff("i has a error", "I have an error");
		assert_eq!(changed_words(&segments), 3);
		assert!(segments.iter().any(|s| matches!(s, Seg::Removed(_))));
		assert!(segments.iter().any(|s| matches!(s, Seg::Added(_))));
	}

	#[test]
	fn keeps_placeholders_whole() {
		assert_eq!(tokenize("hi {{1}}!"), vec!["hi", " ", "{{1}}", "!"]);
		let segments = diff("hi {{1}}", "hello {{1}}");
		assert!(
			segments
				.iter()
				.any(|s| matches!(s, Seg::Same(t) if t.contains("{{1}}")))
		);
	}

	#[test]
	fn counts_words() {
		assert_eq!(word_count("hey team, don't stop"), 4);
		assert_eq!(word_count(""), 0);
	}

	#[test]
	fn pairs_changed_words() {
		let segments = diff("i has a error", "I have an error");
		assert_eq!(
			changed_word_pairs(&segments),
			vec![
				("i".to_string(), "I".to_string()),
				("has".to_string(), "have".to_string()),
				("a".to_string(), "an".to_string()),
			]
		);
		let removed = changed_word_pairs(&[Seg::Removed("very ".into()), Seg::Same("good".into())]);
		assert_eq!(removed, vec![("very".to_string(), String::new())]);
	}
}
