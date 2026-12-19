//! The check pipeline: protect, generate with Ollama, restore, guard, and diff.

use std::fmt;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::diff::{self, Seg};
use crate::fix_guard::{self, VerdictKind};
use crate::language;
use crate::ollama::{ChatOptions, OllamaClient, OllamaError};
use crate::prompts::{Mode, PromptTurn, Prompts};
use crate::protector::Protector;
use crate::settings::Settings;

pub const MAX_INPUT_CHARACTERS: usize = 6000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckError {
	EmptyInput,
	EmptyWord,
	TooLong(usize),
	LostProtectedText,
	EmptyOutput,
	OffTask,
	Cancelled,
	Ollama(OllamaError),
}

impl fmt::Display for CheckError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			CheckError::EmptyInput => write!(f, "Type or paste some text first."),
			CheckError::EmptyWord => write!(f, "Type a word or phrase to look up."),
			CheckError::TooLong(limit) => write!(f, "That is too long. The limit is {limit} characters."),
			CheckError::LostProtectedText => write!(f, "The model changed a protected word. Iris kept your text."),
			CheckError::EmptyOutput => write!(f, "The model returned an empty answer. Try again."),
			CheckError::OffTask => write!(
				f,
				"The model answered about the text instead of rewriting it. Try again."
			),
			CheckError::Cancelled => write!(f, "Cancelled."),
			CheckError::Ollama(error) => write!(f, "{error}"),
		}
	}
}

impl std::error::Error for CheckError {}

impl From<OllamaError> for CheckError {
	fn from(error: OllamaError) -> Self {
		match error {
			OllamaError::Cancelled => CheckError::Cancelled,
			other => CheckError::Ollama(other),
		}
	}
}

#[derive(Clone, Debug)]
pub struct CheckResult {
	pub mode: Mode,
	pub original: String,
	pub text: String,
	pub segments: Vec<Seg>,
	pub verdict: Option<VerdictKind>,
	pub changed_words: usize,
	pub latency_ms: u64,
	pub model: String,
	pub translated: bool,
}

impl CheckResult {
	pub fn unchanged(&self) -> bool {
		self.matches_original_ignoring_outer_whitespace()
	}

	fn matches_original_ignoring_outer_whitespace(&self) -> bool {
		self.verdict == Some(VerdictKind::Unchanged)
			|| (self.verdict.is_none() && self.original.trim() == self.text.trim())
	}

	pub fn changes(&self) -> Vec<(String, String)> {
		diff::changed_word_pairs(&self.segments)
	}
}

fn finish_result(
	client: &OllamaClient,
	mode: &Mode,
	text: &str,
	restored: &str,
	latency_ms: u64,
	translated: bool,
) -> CheckResult {
	if mode.is_fix() && !translated {
		let verdict = fix_guard::finalize_fix(text, restored);
		let changed_words = verdict.changed_words();
		CheckResult {
			mode: mode.clone(),
			original: text.to_string(),
			text: verdict.text.clone(),
			segments: verdict.segments,
			verdict: Some(verdict.kind),
			changed_words,
			latency_ms,
			model: client.model.clone(),
			translated: false,
		}
	} else {
		let final_text = fix_guard::finalize_tone(text, restored);
		let segments = diff::diff(text, &final_text);
		let changed_words = diff::changed_words(&segments);
		CheckResult {
			mode: mode.clone(),
			original: text.to_string(),
			text: final_text,
			segments,
			verdict: None,
			changed_words,
			latency_ms,
			model: client.model.clone(),
			translated,
		}
	}
}

fn unchanged_result(client: &OllamaClient, mode: &Mode, text: &str, latency_ms: u64) -> CheckResult {
	let segments = if text.is_empty() {
		vec![]
	} else {
		vec![Seg::Same(text.to_string())]
	};
	CheckResult {
		mode: mode.clone(),
		original: text.to_string(),
		text: text.to_string(),
		segments,
		verdict: if mode.is_fix() {
			Some(VerdictKind::Unchanged)
		} else {
			None
		},
		changed_words: 0,
		latency_ms,
		model: client.model.clone(),
		translated: false,
	}
}

fn stream_assistant<F: FnMut(&str)>(
	client: &OllamaClient,
	settings: &Settings,
	turns: &[PromptTurn],
	max_tokens: usize,
	cancel: Option<&AtomicBool>,
	mut on_partial: F,
) -> Result<String, CheckError> {
	let budget = if settings.think == Some(false) {
		max_tokens
	} else {
		max_tokens + 1024
	};
	let options = ChatOptions {
		temperature: 0.2,
		max_tokens: budget.min(4096),
		think: settings.think,
	};
	let mut raw = String::new();
	let response = client.chat_stream(turns, &options, cancel, |delta| {
		raw.push_str(delta);
		let partial = fix_guard::strip_thinking(&raw);
		let partial = partial.trim();
		if !partial.is_empty() {
			on_partial(partial);
		}
	})?;
	let cleaned = fix_guard::strip_thinking(&response.content).trim().to_string();
	if cleaned.is_empty() {
		return Err(CheckError::EmptyOutput);
	}
	Ok(cleaned)
}

struct ChatAttempt {
	turns: Vec<PromptTurn>,
	temperature: f64,
	think: Option<bool>,
	guard_fix: bool,
}

/// Sensitive topics where the Funny mode must only tidy the draft instead of adding humor.
fn humor_does_not_fit(text: &str) -> bool {
	let lower = text.to_lowercase();
	[
		"racism",
		"racist",
		"discrimination",
		"sexism",
		"sexist",
		"harassment",
		"abuse",
		"assault",
		"cancer",
		"death",
		"died",
		"funeral",
		"grief",
		"passed away",
		"laid off",
		"fired",
		"bankrupt",
		"emergency",
		"apolog",
		"sorry",
		"complaint",
		"complain",
		"lawsuit",
		"divorce",
		"suicide",
		"depression",
		"diagnosis",
		"hospital",
		"illness",
		"injury",
		"accident",
	]
	.iter()
	.any(|term| lower.contains(term))
}

pub fn check_text<F: FnMut(&str)>(
	client: &OllamaClient,
	settings: &Settings,
	text: &str,
	mode: &Mode,
	retry: bool,
	cancel: Option<&AtomicBool>,
	mut on_partial: F,
) -> Result<CheckResult, CheckError> {
	if text.trim().is_empty() {
		return Err(CheckError::EmptyInput);
	}
	if text.chars().count() > MAX_INPUT_CHARACTERS {
		return Err(CheckError::TooLong(MAX_INPUT_CHARACTERS));
	}
	let started = Instant::now();
	let protector = Protector::new(&settings.glossary);
	let masked = protector.mask(text, false);
	let body = masked.text.trim().to_string();
	let translating = mode.is_fix() && language::looks_non_english(&body);
	let tidy_funny = mode.id == "funny" && humor_does_not_fit(&body);
	let base_max_tokens = Prompts::max_tokens(&body, mode);
	let mut attempts: Vec<ChatAttempt> = Vec::new();
	let fix_temps: [f64; 2] = if retry { [0.6, 0.6] } else { [0.0, 0.3] };
	if translating {
		for temperature in fix_temps {
			attempts.push(ChatAttempt {
				turns: Prompts::translate_turns(&body),
				temperature,
				think: settings.think,
				guard_fix: true,
			});
		}
	} else if mode.is_fix() {
		for (index, temperature) in fix_temps.into_iter().enumerate() {
			let turns = if index == 0 {
				Prompts::fix_turns(&body)
			} else {
				Prompts::strict_fix_turns(&body)
			};
			attempts.push(ChatAttempt {
				turns,
				temperature,
				think: settings.think,
				guard_fix: true,
			});
		}
	} else if tidy_funny {
		for (index, temperature) in fix_temps.into_iter().enumerate() {
			let turns = if index == 0 {
				Prompts::tidy_turns(&body)
			} else {
				Prompts::strict_fix_turns(&body)
			};
			attempts.push(ChatAttempt {
				turns,
				temperature,
				think: settings.think,
				guard_fix: true,
			});
		}
	} else {
		let primary_temperature = if retry { 0.8 } else { 0.0 };
		let strict_temperature = if retry { 0.95 } else { 0.3 };
		attempts.push(ChatAttempt {
			turns: Prompts::tone_rewrite_turns(&body, mode, &settings.style_rules),
			temperature: primary_temperature,
			think: settings.think.or(Some(false)),
			guard_fix: false,
		});
		attempts.push(ChatAttempt {
			turns: Prompts::strict_turns(&body, mode, &settings.style_rules),
			temperature: strict_temperature,
			think: settings.think.or(Some(false)),
			guard_fix: false,
		});
		if settings.think != Some(false) {
			attempts.push(ChatAttempt {
				turns: Prompts::tone_rewrite_turns(&body, mode, &settings.style_rules),
				temperature: primary_temperature,
				think: Some(true),
				guard_fix: false,
			});
		}
		attempts.push(ChatAttempt {
			turns: Prompts::turns_for(&body, mode, &settings.style_rules),
			temperature: strict_temperature,
			think: settings.think,
			guard_fix: false,
		});
		// Last resort for a tone that the model refuses to rewrite: return a tidy version
		// instead of surfacing a chat reply or an off-task error.
		attempts.push(ChatAttempt {
			turns: Prompts::fix_turns(&body),
			temperature: if retry { 0.5 } else { 0.2 },
			think: settings.think,
			guard_fix: true,
		});
	}
	let mut last_error = CheckError::EmptyOutput;
	for attempt in attempts {
		if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
			return Err(CheckError::Cancelled);
		}
		let ChatAttempt {
			turns,
			temperature,
			think,
			guard_fix,
		} = attempt;
		let max_tokens = if think == Some(false) {
			base_max_tokens
		} else {
			(base_max_tokens + 1024).min(4096)
		};
		let options = ChatOptions {
			temperature,
			max_tokens,
			think,
		};
		let mut raw_partial = String::new();
		let response = client.chat_stream(&turns, &options, cancel, |delta| {
			raw_partial.push_str(delta);
			let cleaned = fix_guard::answer(&raw_partial, mode, text);
			if cleaned.is_empty() {
				return;
			}
			let restored = protector.restoring_whats_there(&cleaned, &masked);
			if !restored.is_empty() {
				on_partial(&restored);
			}
		})?;
		if response.content.trim().is_empty() {
			last_error = CheckError::EmptyOutput;
			continue;
		}
		let mut cleaned = fix_guard::answer(&response.content, mode, text);
		if cleaned.is_empty() {
			last_error = CheckError::EmptyOutput;
			continue;
		}
		let fix_like = mode.is_fix() || guard_fix;
		if fix_like && !translating {
			cleaned = fix_guard::capitalizing_i(&cleaned);
		}
		let guess_without_thinking = !fix_like && think == Some(false) && settings.think != Some(false);
		let same_wording = cleaned.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
			== body.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
		if guess_without_thinking && same_wording {
			// A thinking model with thinking disabled may return the draft untouched; retry with
			// thinking enabled before accepting an unchanged tone result.
			last_error = CheckError::OffTask;
			continue;
		}
		if !translating && fix_guard::is_off_task(&cleaned, &body, fix_like) {
			if fix_guard::indicates_no_change(&cleaned) {
				let latency_ms = started.elapsed().as_millis() as u64;
				return Ok(unchanged_result(client, mode, text, latency_ms));
			}
			last_error = CheckError::OffTask;
			continue;
		}
		match protector.restore(&cleaned, &masked) {
			Ok(restored) => {
				let latency_ms = started.elapsed().as_millis() as u64;
				return Ok(finish_result(client, mode, text, &restored, latency_ms, translating));
			}
			Err(_) => {
				last_error = CheckError::LostProtectedText;
				continue;
			}
		}
	}
	Err(last_error)
}

fn explanation_tokens(text: &str) -> std::collections::HashSet<String> {
	text.split(|c: char| !c.is_alphanumeric())
		.filter(|token| !token.is_empty())
		.map(|token| token.to_lowercase())
		.collect()
}

fn explanation_claims_unlisted_change(text: &str, changes: &[(String, String)]) -> bool {
	static REMOVED_AFTER: LazyLock<regex::Regex> = LazyLock::new(|| {
		regex::Regex::new(r#"(?i)(?:removed|deleted|dropped|omitted)\s+["'“”‘’*`]*([a-z0-9]+)"#)
			.expect("valid removal regex")
	});
	static REMOVED_BEFORE: LazyLock<regex::Regex> = LazyLock::new(|| {
		regex::Regex::new(
			r#"(?i)["'“”‘’*`]*([a-z0-9]+)["'“”‘’*`]*\s+(?:was|were|is|are|has been|had been|got|gets)?\s*(?:removed|deleted|dropped|omitted)"#,
		)
		.expect("valid removal-before regex")
	});
	static ADDED: LazyLock<regex::Regex> = LazyLock::new(|| {
		regex::Regex::new(r#"(?i)(?:added|inserted)\s+["'“”‘’*`]*([a-z0-9]+)"#).expect("valid added regex")
	});
	let removed: std::collections::HashSet<String> = changes
		.iter()
		.filter(|(_, to)| to.is_empty())
		.map(|(from, _)| from.to_lowercase())
		.collect();
	let added: std::collections::HashSet<String> = changes
		.iter()
		.filter(|(from, _)| from.is_empty())
		.map(|(_, to)| to.to_lowercase())
		.collect();
	// Words that are merely common filler in claims like "removed a word" do not count as the
	// changed word; only literal token claims are checked.
	for capture in REMOVED_AFTER
		.captures_iter(text)
		.chain(REMOVED_BEFORE.captures_iter(text))
	{
		let word = capture.get(1).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
		if !word.is_empty() && !removed.contains(&word) {
			return true;
		}
	}
	for capture in ADDED.captures_iter(text) {
		let word = capture.get(1).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
		if !word.is_empty() && !added.contains(&word) {
			return true;
		}
	}
	false
}

/// The model explanations are useful only when they match the actual diff. Any mention of an
/// unlisted addition or removal triggers a deterministic explanation instead. When a selection
/// is focused, every change touching that selection must be explained, while unrelated changes
/// are optional context.
fn explanation_is_grounded(
	text: &str,
	all_changes: &[(String, String)],
	required_changes: &[(String, String)],
) -> bool {
	if text.trim().is_empty() || explanation_claims_unlisted_change(text, all_changes) {
		return false;
	}
	let tokens = explanation_tokens(text);
	for (from, to) in required_changes {
		if !from.is_empty() && !tokens.contains(&from.to_lowercase()) {
			return false;
		}
		if !to.is_empty() && !tokens.contains(&to.to_lowercase()) {
			return false;
		}
	}
	true
}

fn changes_touching_selection(changes: &[(String, String)], selection: &str) -> Vec<(String, String)> {
	let tokens = explanation_tokens(selection);
	changes
		.iter()
		.filter(|(from, to)| {
			(!from.is_empty() && tokens.contains(&from.to_lowercase()))
				|| (!to.is_empty() && tokens.contains(&to.to_lowercase()))
		})
		.cloned()
		.collect()
}

fn deterministic_explanation(changes: &[(String, String)], focused: bool) -> String {
	let mut out = String::from(if focused {
		"Changes in the selected sentence:\n"
	} else {
		"Changes made:\n"
	});
	for (from, to) in changes {
		match (from.is_empty(), to.is_empty()) {
			(true, false) => out.push_str(&format!("- Added \"{to}\".\n")),
			(false, true) => out.push_str(&format!("- Removed \"{from}\".\n")),
			(false, false) if from.to_lowercase() == to.to_lowercase() && from != to => {
				out.push_str(&format!("- Changed \"{from}\" to \"{to}\" for capitalization.\n"));
			}
			(false, false) => out.push_str(&format!("- Changed \"{from}\" to \"{to}\".\n")),
			(true, true) => {}
		}
	}
	out.push_str("\nUse Word guide on a changed word for definitions, usage, and etymology.");
	out
}

/// Asks Ollama to explain the changes between the draft and the result, including word usage notes.
/// Falls back to an exact deterministic change list when the model invents changes.
pub fn explain_changes<F: FnMut(&str)>(
	client: &OllamaClient,
	settings: &Settings,
	original: &str,
	result: &str,
	changes: &[(String, String)],
	cancel: Option<&AtomicBool>,
	on_partial: F,
) -> Result<String, CheckError> {
	explain_changes_in_context(client, settings, original, result, changes, None, cancel, on_partial)
}

/// Explains changes with optional selected result text. The whole draft and result are sent for
/// context, while the prompt, validation, and fallback focus on the selection.
pub fn explain_changes_in_context<F: FnMut(&str)>(
	client: &OllamaClient,
	settings: &Settings,
	original: &str,
	result: &str,
	changes: &[(String, String)],
	focus: Option<&str>,
	cancel: Option<&AtomicBool>,
	on_partial: F,
) -> Result<String, CheckError> {
	if changes.is_empty() {
		return Ok("No changes to explain.".to_string());
	}
	let focus = focus.map(str::trim).filter(|selection| !selection.is_empty());
	let turns = match focus {
		Some(selection) => Prompts::explain_turns_focused(original, result, changes, Some(selection)),
		None => Prompts::explain_turns(original, result, changes),
	};
	let explanation = stream_assistant(client, settings, &turns, 900, cancel, on_partial)?;
	let focused_changes = focus.map(|selection| changes_touching_selection(changes, selection));
	let required = match &focused_changes {
		Some(focused) if !focused.is_empty() => focused.as_slice(),
		_ => changes,
	};
	if explanation_is_grounded(&explanation, changes, required) {
		Ok(explanation)
	} else {
		Ok(deterministic_explanation(required, focus.is_some()))
	}
}

/// Asks Ollama for a definition, usage guide, and etymology of a word or phrase.
pub fn lookup_word<F: FnMut(&str)>(
	client: &OllamaClient,
	settings: &Settings,
	word: &str,
	cancel: Option<&AtomicBool>,
	on_partial: F,
) -> Result<String, CheckError> {
	let word = word.trim();
	if word.is_empty() {
		return Err(CheckError::EmptyWord);
	}
	let turns = Prompts::lookup_turns(word);
	stream_assistant(client, settings, &turns, 700, cancel, on_partial)
}

/// Builds a completed check result without contacting Ollama, for automated UI tests.
pub fn result_with_fixed_text(original: &str, fixed: &str, mode: &Mode) -> CheckResult {
	finish_result(
		&OllamaClient::new("http://127.0.0.1:1", "ui-test-model"),
		mode,
		original,
		fixed,
		0,
		false,
	)
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::io::{Read, Write};
	use std::net::TcpListener;
	use std::thread;

	fn read_request(stream: &mut std::net::TcpStream) -> String {
		let mut buf = Vec::new();
		let mut tmp = [0u8; 4096];
		loop {
			let n = stream.read(&mut tmp).unwrap_or(0);
			if n == 0 {
				break;
			}
			buf.extend_from_slice(&tmp[..n]);
			if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
				let headers = String::from_utf8_lossy(&buf[..pos + 4]).to_lowercase();
				let length: usize = headers
					.lines()
					.find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
					.unwrap_or(0);
				if buf.len() >= pos + 4 + length {
					break;
				}
			}
		}
		String::from_utf8_lossy(&buf).to_string()
	}

	fn write_response(stream: &mut std::net::TcpStream, content: &str) {
		let chunk = serde_json::json!({
			"message": {"role": "assistant", "content": content},
			"done": true,
			"eval_count": 10
		});
		let body = format!("{chunk}\n");
		let response = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
			body.len(),
			body
		);
		let _ = stream.write_all(response.as_bytes());
	}

	fn fake_ollama_sequence(responses: Vec<&str>) -> (OllamaClient, thread::JoinHandle<Vec<String>>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let addr = listener.local_addr().unwrap();
		let responses: Vec<String> = responses.into_iter().map(|s| s.to_string()).collect();
		let handle = thread::spawn(move || {
			let mut requests = Vec::new();
			for content in responses {
				let (mut stream, _) = listener.accept().unwrap();
				requests.push(read_request(&mut stream));
				write_response(&mut stream, &content);
			}
			requests
		});
		(OllamaClient::new(&format!("http://{addr}"), "fake-model"), handle)
	}

	fn fake_ollama(content: &str) -> (OllamaClient, thread::JoinHandle<String>) {
		let (client, handle) = fake_ollama_sequence(vec![content]);
		let joined = thread::spawn(move || handle.join().unwrap().into_iter().next().unwrap_or_default());
		(client, joined)
	}

	#[test]
	fn runs_fix_and_restores_protected_text() {
		let (client, handle) = fake_ollama("Hey {{1}}, I have an error in the deploy script.");
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(
			&client,
			&settings,
			"Hey @alice, i has a error in the deploy script.",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		assert_eq!(result.text, "Hey @alice, I have an error in the deploy script.");
		assert_eq!(result.verdict, Some(VerdictKind::Minor));
		assert!(result.changed_words > 0);
		let request = handle.join().unwrap();
		assert!(request.contains("\"model\":\"fake-model\""));
		assert!(request.contains("<message>"));
		assert!(request.contains("{{1}}"));
	}

	#[test]
	fn rejects_empty_and_long_input() {
		let client = OllamaClient::new("http://127.0.0.1:1", "m");
		let settings = Settings::default();
		let mode = Mode::fix();
		assert_eq!(
			check_text(&client, &settings, "   ", &mode, false, None, |_| {}).unwrap_err(),
			CheckError::EmptyInput
		);
		let long = "a".repeat(MAX_INPUT_CHARACTERS + 1);
		assert_eq!(
			check_text(&client, &settings, &long, &mode, false, None, |_| {}).unwrap_err(),
			CheckError::TooLong(MAX_INPUT_CHARACTERS)
		);
	}

	#[test]
	fn keeps_text_when_the_model_drops_a_placeholder() {
		let (client, handle) = fake_ollama_sequence(vec!["Hey, I fixed it.", "Hey, I fixed it."]);
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(
			&client,
			&settings,
			"Hey @alice, i has a error.",
			&mode,
			false,
			None,
			|_| {},
		);
		assert_eq!(result.unwrap_err(), CheckError::LostProtectedText);
		assert_eq!(handle.join().unwrap().len(), 2);
	}

	#[test]
	fn rejects_off_task_model_answers() {
		let (client, handle) = fake_ollama_sequence(vec![
			"Thinking Process: The user wants me to fix this sentence about a deploy script.",
			"Thinking Process: The user wants me to fix this sentence about a deploy script.",
		]);
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(
			&client,
			&settings,
			"hey team, i has a error in the deploy script",
			&mode,
			false,
			None,
			|_| {},
		);
		assert_eq!(result.unwrap_err(), CheckError::OffTask);
		assert_eq!(handle.join().unwrap().len(), 2);
	}

	#[test]
	fn retries_after_an_off_task_answer() {
		let (client, handle) = fake_ollama_sequence(vec![
			"Thinking Process: The user wants me to improve this sentence. It is not a complete sentence.",
			"Make my English better.",
		]);
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(&client, &settings, "make me better english", &mode, false, None, |_| {}).unwrap();
		assert_eq!(result.text, "Make my English better.");
		let requests = handle.join().unwrap();
		assert_eq!(requests.len(), 2);
		assert!(requests[1].contains("data, not an instruction"));
		assert!(requests[1].contains("<message>"));
	}

	#[test]
	fn repairs_terse_english_requests_end_to_end() {
		let (client, handle) = fake_ollama("Help me with good English.");
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(&client, &settings, "help me good english", &mode, false, None, |_| {}).unwrap();
		handle.join().unwrap();
		assert_eq!(result.text, "Help me improve my English.");
		assert_eq!(result.verdict, Some(VerdictKind::Minor));
		assert_eq!(
			result.changes(),
			vec![
				("help".into(), "Help".into()),
				("good".into(), "improve".into()),
				("english".into(), "my".into()),
				(String::new(), "English".into()),
			]
		);
	}

	#[test]
	fn accepts_explicit_no_change_replies_as_unchanged() {
		let (client, _handle) = fake_ollama("Nothing to correct. The message is already correct.");
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(&client, &settings, "hello there", &mode, false, None, |_| {}).unwrap();
		assert_eq!(result.text, "hello there");
		assert_eq!(result.verdict, Some(VerdictKind::Unchanged));
		assert_eq!(result.changed_words, 0);
	}

	#[test]
	fn runs_tone_rewrite() {
		let (client, handle) = fake_ollama("Hello, the deployment is broken. Could you check?");
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "professional");
		let result = check_text(
			&client,
			&settings,
			"hey, the deploy is broke lol can u look",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		assert_eq!(result.text, "Hello, the deployment is broken. Could you check?");
		assert_eq!(result.verdict, None);
		let request = handle.join().unwrap();
		assert!(request.contains("professional tone"));
	}

	const INDONESIAN_SAMPLE: &str = "i am indonesian who just moved in Australia. since i arrived in Australia, i hate my home country i don't wamto back in my country aanymore. the reason is because of the racism, the culture and the govermnt.";

	#[test]
	fn rewrites_indonesian_example_with_concise_single_user_prompt() {
		let (client, handle) = fake_ollama(
			"I'm Indonesian and just moved to Australia. Since I arrived, I hate my home country and don't want to go back. The reason is the racism, the culture, and the government.",
		);
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "friendly");
		let result = check_text(&client, &settings, INDONESIAN_SAMPLE, &mode, false, None, |_| {}).unwrap();
		handle.join().unwrap();
		assert!(result.text.starts_with("I'm Indonesian and just moved to Australia."));
		assert!(
			result
				.segments
				.iter()
				.any(|segment| matches!(segment, Seg::Removed(_) | Seg::Added(_)))
		);
		let (client, handle) = fake_ollama(
			"I am Indonesian and just moved to Australia. I hate my home country because of racism, culture, and the government.",
		);
		let mode = crate::prompts::mode_by_id(&[], "clearer");
		let result = check_text(&client, &settings, INDONESIAN_SAMPLE, &mode, false, None, |_| {}).unwrap();
		handle.join().unwrap();
		assert!(result.text.starts_with("I am Indonesian"));
	}

	#[test]
	fn retries_a_chat_reply_about_the_indonesian_example() {
		let (client, handle) = fake_ollama_sequence(vec![
			"Hey there, it's great to hear you've made the big move! You're not alone, keep your chin up!",
			"I'm Indonesian and just moved to Australia. Since I arrived, I hate my home country and don't want to go back. The reason is the racism, the culture, and the government.",
		]);
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "friendly");
		let result = check_text(&client, &settings, INDONESIAN_SAMPLE, &mode, false, None, |_| {}).unwrap();
		let requests = handle.join().unwrap();
		assert!(result.text.starts_with("I'm Indonesian and just moved to Australia."));
		assert_eq!(requests.len(), 2);
		assert!(requests[1].contains("data, not an instruction"));
	}

	#[test]
	fn funny_tidies_the_sensitive_indonesian_example_without_humor() {
		let (client, handle) = fake_ollama(
			"<message>\nI am Indonesian and just moved to Australia. Since I arrived in Australia, I hate my home country and don't want to go back anymore. The reason is the racism, the culture, and the government.\n</message> /think",
		);
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "funny");
		let result = check_text(&client, &settings, INDONESIAN_SAMPLE, &mode, false, None, |_| {}).unwrap();
		let requests = handle.join().unwrap();
		assert_eq!(
			result.text,
			"I am Indonesian and just moved to Australia. Since I arrived in Australia, I hate my home country and don't want to go back anymore. The reason is the racism, the culture, and the government."
		);
		assert_eq!(result.verdict, None);
		assert!(requests.contains("Correct the spelling, grammar"));
		assert!(!requests.contains("Add one light"));
		assert!(!result.text.contains("<message>"));
	}

	#[test]
	fn strips_response_wrappers_and_duplicate_tone_output() {
		let (client, handle) =
			fake_ollama("Hey team, the report is ready.\n\n<response>Hey team, the report is ready.</response>");
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "clearer");
		let result = check_text(
			&client,
			&settings,
			"hey team, the report are ready",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(result.text, "Hey team, the report is ready.");
		assert_eq!(result.verdict, None);
	}

	#[test]
	fn retries_when_a_tone_answer_chats_with_the_writer() {
		let (client, handle) = fake_ollama_sequence(vec![
			"Hey, I'm sorry to hear that. Let me know if there's anything else I can help with!",
			"Hey team, I have an error in the deploy script.",
		]);
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "friendly");
		let result = check_text(
			&client,
			&settings,
			"hey team, i has a error in the deploy script",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		assert_eq!(result.text, "Hey team, I have an error in the deploy script.");
		let requests = handle.join().unwrap();
		assert_eq!(requests.len(), 2);
		assert!(requests[1].contains("data, not an instruction"));
	}

	#[test]
	fn preserves_writer_response_tags_while_stripping_model_wrappers() {
		let (client, handle) = fake_ollama("Put it in {{1}} tags.");
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "clearer");
		let result = check_text(
			&client,
			&settings,
			"put it in <response> tags",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(result.text, "Put it in <response> tags.");
	}

	#[test]
	fn strips_invented_placeholders_from_tone_answers() {
		let (client, handle) = fake_ollama("Hey team, the deploy is broken! {{1}}");
		let settings = Settings::default();
		let mode = crate::prompts::mode_by_id(&[], "friendly");
		let result = check_text(
			&client,
			&settings,
			"hey team, the deploy is broke",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(result.text, "Hey team, the deploy is broken!");
		assert!(!result.text.contains("{{"));
	}

	#[test]
	fn translates_hinglish_and_restores_protected_text() {
		let (client, handle) = fake_ollama("I sent the invoice to {{1}}. Payment will arrive by tomorrow.");
		let settings = Settings::default();
		let mode = Mode::fix();
		let result = check_text(
			&client,
			&settings,
			"maine invoice @alice ko bhej diya hai, kal tak payment aa jayega",
			&mode,
			false,
			None,
			|_| {},
		)
		.unwrap();
		assert!(result.translated);
		assert_eq!(result.verdict, None);
		assert_eq!(
			result.text,
			"I sent the invoice to @alice. Payment will arrive by tomorrow."
		);
		let request = handle.join().unwrap();
		assert!(request.contains("any non-English language"));
	}

	#[test]
	fn explains_changes_and_streams_partials() {
		let (client, handle) = fake_ollama_sequence(vec![
			"i -> I: capitalize the pronoun I.\n\nhas -> have: subject-verb agreement.\n\nEtymology: I is from Old English ic.",
		]);
		let settings = Settings::default();
		let mut partials = Vec::new();
		let explanation = explain_changes(
			&client,
			&settings,
			"i has a error",
			"I have an error",
			&[("i".into(), "I".into()), ("has".into(), "have".into())],
			None,
			|piece| partials.push(piece.to_string()),
		)
		.unwrap();
		assert!(explanation.contains("capitalize the pronoun"));
		assert!(!partials.is_empty());
		let requests = handle.join().unwrap();
		assert!(requests.iter().any(|r| r.contains("English usage guide")));
		assert!(requests.iter().any(|r| r.contains("<draft>")));
	}

	#[test]
	fn focused_explanations_send_context_but_only_require_selected_changes() {
		let changes = vec![
			("i".to_string(), "I".to_string()),
			("has".to_string(), "have".to_string()),
			("a".to_string(), "an".to_string()),
		];
		let (client, handle) = fake_ollama_sequence(vec!["i -> I: capitalize the pronoun I."]);
		let settings = Settings::default();
		let explanation = explain_changes_in_context(
			&client,
			&settings,
			"i has an error",
			"I have an error",
			&changes,
			Some("I"),
			None,
			|_| {},
		)
		.unwrap();
		let requests = handle.join().unwrap();
		assert!(requests[0].contains("<focus>\\nI\\n</focus>"));
		assert!(requests[0].contains("<draft>"));
		assert!(requests[0].contains("- a -> an"));
		assert!(explanation.contains("capitalize the pronoun I"));
		assert!(!explanation.contains("Changes in the selected sentence"));

		let (client, handle) = fake_ollama_sequence(vec!["Here is an explanation that ignores the diff."]);
		let explanation = explain_changes_in_context(
			&client,
			&settings,
			"i has an error",
			"I have an error",
			&changes,
			Some("I"),
			None,
			|_| {},
		)
		.unwrap();
		handle.join().unwrap();
		assert!(explanation.starts_with("Changes in the selected sentence:"));
		assert!(explanation.contains("Changed \"i\" to \"I\""));
		assert!(!explanation.contains("has"));
	}

	#[test]
	fn replaces_ungrounded_explanations_with_the_exact_diff() {
		let changes = vec![
			("help".to_string(), "Help".to_string()),
			(String::new(), "with".to_string()),
			("english".to_string(), "English".to_string()),
		];
		let (client, handle) = fake_ollama_sequence(vec![
			"1. \"help\" was changed to \"Help\". This is a capitalization rule. The pronoun \"help\" is capitalized.\n2. \"good\" was removed as it's redundant.\n3. \"english\" was changed to \"English\".\nWord notes: help: Subject pronoun.",
		]);
		let settings = Settings::default();
		let explanation = explain_changes(
			&client,
			&settings,
			"help me good english",
			"Help me with good English",
			&changes,
			None,
			|_| {},
		)
		.unwrap();
		handle.join().unwrap();
		assert!(explanation.contains("Changed \"help\" to \"Help\" for capitalization."));
		assert!(explanation.contains("Added \"with\"."));
		assert!(explanation.contains("Changed \"english\" to \"English\" for capitalization."));
		assert!(!explanation.contains("pronoun"));
		assert!(!explanation.contains("removed"));
		assert!(!explanation.contains("good"));
	}

	#[test]
	fn rejects_incomplete_explanations_and_keeps_complete_ones() {
		let changes = vec![
			("i".to_string(), "I".to_string()),
			("has".to_string(), "have".to_string()),
		];
		let settings = Settings::default();
		let (client, handle) = fake_ollama_sequence(vec!["i was capitalized."]);
		let explanation = explain_changes(&client, &settings, "i has", "I have", &changes, None, |_| {}).unwrap();
		handle.join().unwrap();
		assert!(explanation.contains("Changed \"i\" to \"I\" for capitalization."));
		assert!(explanation.contains("Changed \"has\" to \"have\"."));

		let (client, handle) = fake_ollama_sequence(vec![
			"i -> I: capitalize the subject pronoun.\nhas -> have: subject-verb agreement.",
		]);
		let explanation = explain_changes(&client, &settings, "i has", "I have", &changes, None, |_| {}).unwrap();
		handle.join().unwrap();
		assert!(explanation.contains("capitalize the subject pronoun"));
	}

	#[test]
	fn looks_up_a_word() {
		let (client, handle) = fake_ollama_sequence(vec![
			"Definition: a test.\nUsage guide: use it carefully.\nEtymology: from Latin.",
		]);
		let settings = Settings::default();
		let guide = lookup_word(&client, &settings, "serendipity", None, |_| {}).unwrap();
		assert!(guide.contains("Etymology"));
		let requests = handle.join().unwrap();
		assert!(requests.iter().any(|r| r.contains("serendipity")));
		assert!(requests.iter().any(|r| r.contains("Usage guide")));
	}

	#[test]
	fn lookup_rejects_an_empty_word() {
		let client = OllamaClient::new("http://127.0.0.1:1", "m");
		let settings = Settings::default();
		assert_eq!(
			lookup_word(&client, &settings, "  ", None, |_| {}).unwrap_err(),
			CheckError::EmptyWord
		);
	}
}
