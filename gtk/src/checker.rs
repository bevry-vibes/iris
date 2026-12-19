//! The check pipeline: protect, generate with Ollama, restore, guard, and diff.

use std::fmt;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::diff::{self, Seg};
use crate::fix_guard::{self, VerdictKind};
use crate::ollama::{ChatOptions, OllamaClient, OllamaError};
use crate::prompts::{Mode, Prompts};
use crate::protector::Protector;
use crate::settings::Settings;

pub const MAX_INPUT_CHARACTERS: usize = 6000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckError {
	EmptyInput,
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
			CheckError::TooLong(limit) => write!(f, "That is too long. The limit is {limit} characters."),
			CheckError::LostProtectedText => write!(f, "The model changed a protected word. Iris kept your text."),
			CheckError::EmptyOutput => write!(f, "The model returned an empty answer. Try again."),
			CheckError::OffTask => write!(f, "The model answered about the text instead of fixing it. Try again."),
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
}

impl CheckResult {
	pub fn unchanged(&self) -> bool {
		self.matches_original_ignoring_outer_whitespace()
	}

	fn matches_original_ignoring_outer_whitespace(&self) -> bool {
		self.verdict == Some(VerdictKind::Unchanged)
			|| (self.verdict.is_none() && self.original.trim() == self.text.trim())
	}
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
	let turns = Prompts::turns_for(&body, mode, &settings.style_rules);
	let temperature = match (mode.is_fix(), retry) {
		(true, false) => 0.0,
		(true, true) => 0.6,
		(false, false) => 0.0,
		(false, true) => 0.95,
	};
	let base_max_tokens = Prompts::max_tokens(&body, mode);
	let max_tokens = if settings.think == Some(false) {
		base_max_tokens
	} else {
		(base_max_tokens + 1024).min(4096)
	};
	let options = ChatOptions {
		temperature,
		max_tokens,
		think: settings.think,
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
		return Err(CheckError::EmptyOutput);
	}
	let mut cleaned = fix_guard::answer(&response.content, mode, text);
	if cleaned.is_empty() {
		return Err(CheckError::EmptyOutput);
	}
	if mode.is_fix() {
		cleaned = fix_guard::capitalizing_i(&cleaned);
	}
	if fix_guard::is_off_task(&cleaned, &body, mode.is_fix()) {
		return Err(CheckError::OffTask);
	}
	let restored = protector
		.restore(&cleaned, &masked)
		.map_err(|_| CheckError::LostProtectedText)?;

	let latency_ms = started.elapsed().as_millis() as u64;
	if mode.is_fix() {
		let verdict = fix_guard::finalize_fix(text, &restored);
		let changed_words = verdict.changed_words();
		Ok(CheckResult {
			mode: mode.clone(),
			original: text.to_string(),
			text: verdict.text.clone(),
			segments: verdict.segments,
			verdict: Some(verdict.kind),
			changed_words,
			latency_ms,
			model: client.model.clone(),
		})
	} else {
		let toned = fix_guard::finalize_tone(text, &restored);
		let segments = diff::diff(text, &toned);
		let changed_words = diff::changed_words(&segments);
		Ok(CheckResult {
			mode: mode.clone(),
			original: text.to_string(),
			text: toned,
			segments,
			verdict: None,
			changed_words,
			latency_ms,
			model: client.model.clone(),
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::io::{Read, Write};
	use std::net::TcpListener;
	use std::thread;

	fn fake_ollama(content: &str) -> (OllamaClient, thread::JoinHandle<String>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let addr = listener.local_addr().unwrap();
		let content = content.to_string();
		let handle = thread::spawn(move || {
			let (mut stream, _) = listener.accept().unwrap();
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
			let request = String::from_utf8_lossy(&buf).to_string();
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
			request
		});
		(OllamaClient::new(&format!("http://{addr}"), "fake-model"), handle)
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
		let (client, _handle) = fake_ollama("Hey, I fixed it.");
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
	}

	#[test]
	fn rejects_off_task_model_answers() {
		let (client, _handle) =
			fake_ollama("Thinking Process: The user wants me to fix this sentence about a deploy script.");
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
}
