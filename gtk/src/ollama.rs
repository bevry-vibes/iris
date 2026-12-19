//! Minimal Ollama HTTP client: model listing and streaming chat completions.

use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustls::pki_types::CertificateDer;

use serde_json::{Value, json};

use crate::prompts::PromptTurn;
use crate::settings::{Settings, normalize_url};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OllamaModel {
	pub name: String,
	pub size: u64,
	pub family: String,
	pub parameter_size: String,
}

impl OllamaModel {
	pub fn label(&self) -> String {
		let mut detail = Vec::new();
		if !self.parameter_size.is_empty() {
			detail.push(self.parameter_size.clone());
		}
		if !self.family.is_empty() {
			detail.push(self.family.clone());
		}
		if detail.is_empty() {
			self.name.clone()
		} else {
			format!("{} ({})", self.name, detail.join(", "))
		}
	}
}

#[derive(Clone, Debug)]
pub struct ChatOptions {
	pub temperature: f64,
	pub max_tokens: usize,
	pub think: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatResult {
	pub content: String,
	pub thinking: String,
	pub eval_count: Option<u64>,
	pub total_duration_ns: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TlsPaths {
	pub ca_cert: String,
	pub client_cert: String,
	pub client_key: String,
}

impl TlsPaths {
	pub fn from_settings(settings: &Settings) -> Self {
		Self {
			ca_cert: settings.ollama_ca_cert.clone(),
			client_cert: settings.ollama_client_cert.clone(),
			client_key: settings.ollama_client_key.clone(),
		}
	}

	pub fn is_empty(&self) -> bool {
		self.ca_cert.trim().is_empty() && self.client_cert.trim().is_empty() && self.client_key.trim().is_empty()
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OllamaError {
	Unreachable(String),
	Http(u16, String),
	Api(String),
	Parse(String),
	Tls(String),
	Cancelled,
	NotConfigured,
}

impl fmt::Display for OllamaError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			OllamaError::Unreachable(message) => {
				write!(
					f,
					"Cannot reach Ollama. Is it running? Start it with: ollama serve ({message})"
				)
			}
			OllamaError::Http(code, message) => write!(f, "Ollama returned HTTP {code}: {message}"),
			OllamaError::Api(message) => write!(f, "Ollama error: {message}"),
			OllamaError::Parse(message) => write!(f, "Invalid Ollama response: {message}"),
			OllamaError::Tls(message) => write!(f, "Ollama TLS error: {message}"),
			OllamaError::Cancelled => write!(f, "Cancelled"),
			OllamaError::NotConfigured => write!(f, "No Ollama model is selected. Choose one in Settings."),
		}
	}
}

impl std::error::Error for OllamaError {}

fn read_pem_certs(path: &str, label: &str) -> Result<Vec<CertificateDer<'static>>, OllamaError> {
	let file = File::open(path).map_err(|error| OllamaError::Tls(format!("cannot open {label} {path}: {error}")))?;
	let certs = rustls_pemfile::certs(&mut BufReader::new(file))
		.collect::<Result<Vec<_>, _>>()
		.map_err(|error| OllamaError::Tls(format!("cannot parse {label} {path}: {error}")))?;
	if certs.is_empty() {
		return Err(OllamaError::Tls(format!("{label} {path} has no PEM certificates")));
	}
	Ok(certs)
}

#[allow(deprecated)]
fn build_tls_config(tls: &TlsPaths) -> Result<rustls::ClientConfig, OllamaError> {
	let mut roots = rustls::RootCertStore {
		roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
	};
	if !tls.ca_cert.trim().is_empty() {
		let path = tls.ca_cert.trim();
		let certs = read_pem_certs(path, "CA certificate")?;
		let (added, ignored) = roots.add_parsable_certificates(certs);
		if added == 0 {
			return Err(OllamaError::Tls(format!(
				"CA certificate {path} has no valid certificates ({ignored} ignored)"
			)));
		}
	}
	let builder = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
		.with_protocol_versions(&[&rustls::version::TLS12, &rustls::version::TLS13])
		.map_err(|error| OllamaError::Tls(error.to_string()))?
		.with_root_certificates(roots);
	let has_cert = !tls.client_cert.trim().is_empty();
	let has_key = !tls.client_key.trim().is_empty();
	match (has_cert, has_key) {
		(false, false) => Ok(builder.with_no_client_auth()),
		(true, true) => {
			let cert_path = tls.client_cert.trim();
			let key_path = tls.client_key.trim();
			let certs = read_pem_certs(cert_path, "client certificate")?;
			let key_file = File::open(key_path)
				.map_err(|error| OllamaError::Tls(format!("cannot open client private key {key_path}: {error}")))?;
			let key = rustls_pemfile::private_key(&mut BufReader::new(key_file))
				.map_err(|error| OllamaError::Tls(format!("cannot parse client private key {key_path}: {error}")))?
				.ok_or_else(|| OllamaError::Tls(format!("client private key {key_path} has no private key")))?;
			builder
				.with_client_auth_cert(certs, key)
				.map_err(|error| OllamaError::Tls(error.to_string()))
		}
		(true, false) => Err(OllamaError::Tls(
			"a client certificate requires a client private key".into(),
		)),
		(false, true) => Err(OllamaError::Tls(
			"a client private key requires a client certificate".into(),
		)),
	}
}

fn agent(tls: &TlsPaths) -> Result<ureq::Agent, OllamaError> {
	let builder = ureq::AgentBuilder::new()
		.timeout_connect(Duration::from_secs(3))
		.timeout_read(Duration::from_secs(120));
	if tls.is_empty() {
		return Ok(builder.build());
	}
	let config = build_tls_config(tls)?;
	Ok(builder.tls_config(Arc::new(config)).build())
}

fn map_ureq_error(error: ureq::Error) -> OllamaError {
	match error {
		ureq::Error::Status(code, response) => {
			let body = response.into_string().unwrap_or_default();
			let message = serde_json::from_str::<Value>(&body)
				.ok()
				.and_then(|value| value.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()))
				.unwrap_or_else(|| body.trim().to_string());
			OllamaError::Http(
				code,
				if message.is_empty() {
					"request failed".into()
				} else {
					message
				},
			)
		}
		ureq::Error::Transport(transport) => OllamaError::Unreachable(transport.to_string()),
	}
}

pub struct OllamaClient {
	pub base_url: String,
	pub model: String,
	pub tls: TlsPaths,
}

impl OllamaClient {
	pub fn new(base_url: &str, model: &str) -> Self {
		Self {
			base_url: normalize_url(base_url),
			model: model.trim().to_string(),
			tls: TlsPaths::default(),
		}
	}

	pub fn with_tls(mut self, tls: TlsPaths) -> Self {
		self.tls = tls;
		self
	}

	pub fn configured(base_url: &str, model: &str, settings: &Settings) -> Self {
		Self::new(base_url, model).with_tls(TlsPaths::from_settings(settings))
	}

	fn agent(&self) -> Result<ureq::Agent, OllamaError> {
		agent(&self.tls)
	}

	pub fn list_models(&self) -> Result<Vec<OllamaModel>, OllamaError> {
		let url = format!("{}/api/tags", self.base_url);
		let response = self.agent()?.get(&url).call().map_err(map_ureq_error)?;
		let value: Value = response.into_json().map_err(|e| OllamaError::Parse(e.to_string()))?;
		let models = value
			.get("models")
			.and_then(|m| m.as_array())
			.cloned()
			.unwrap_or_default();
		let mut out: Vec<OllamaModel> = models
			.into_iter()
			.filter_map(|m| {
				let name = m
					.get("name")
					.or_else(|| m.get("model"))
					.and_then(|n| n.as_str())?
					.to_string();
				let details = m.get("details");
				let family = details
					.and_then(|d| d.get("family"))
					.and_then(|v| v.as_str())
					.unwrap_or("")
					.to_string();
				let parameter_size = details
					.and_then(|d| d.get("parameter_size"))
					.and_then(|v| v.as_str())
					.unwrap_or("")
					.to_string();
				let size = m.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
				Some(OllamaModel {
					name,
					size,
					family,
					parameter_size,
				})
			})
			.collect();
		out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
		Ok(out)
	}

	pub fn version(&self) -> Result<String, OllamaError> {
		let url = format!("{}/api/version", self.base_url);
		let response = self.agent()?.get(&url).call().map_err(map_ureq_error)?;
		let value: Value = response.into_json().map_err(|e| OllamaError::Parse(e.to_string()))?;
		Ok(value
			.get("version")
			.and_then(|v| v.as_str())
			.unwrap_or("unknown")
			.to_string())
	}

	/// Asks Ollama to unload the model from memory.
	pub fn unload_model(&self) -> Result<(), OllamaError> {
		if self.model.trim().is_empty() {
			return Err(OllamaError::NotConfigured);
		}
		let url = format!("{}/api/generate", self.base_url);
		let body = json!({"model": self.model, "keep_alive": 0});
		let response = self
			.agent()?
			.post(&url)
			.set("Content-Type", "application/json")
			.send_string(&body.to_string())
			.map_err(map_ureq_error)?;
		let value: Value = response.into_json().map_err(|e| OllamaError::Parse(e.to_string()))?;
		if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
			return Err(OllamaError::Api(error.to_string()));
		}
		Ok(())
	}

	/// Lists models currently loaded in Ollama memory.
	pub fn running_models(&self) -> Result<Vec<String>, OllamaError> {
		let url = format!("{}/api/ps", self.base_url);
		let response = self.agent()?.get(&url).call().map_err(map_ureq_error)?;
		let value: Value = response.into_json().map_err(|e| OllamaError::Parse(e.to_string()))?;
		let mut out = Vec::new();
		if let Some(models) = value.get("models").and_then(|v| v.as_array()) {
			for model in models {
				if let Some(name) = model
					.get("name")
					.or_else(|| model.get("model"))
					.and_then(|v| v.as_str())
				{
					out.push(name.to_string());
				}
			}
		}
		Ok(out)
	}

	/// Pulls a model through Ollama's streaming `/api/pull` endpoint.
	pub fn pull_model<F: FnMut(&str)>(
		&self,
		model: &str,
		cancel: Option<&AtomicBool>,
		mut on_progress: F,
	) -> Result<(), OllamaError> {
		let model = model.trim();
		if model.is_empty() {
			return Err(OllamaError::NotConfigured);
		}
		let url = format!("{}/api/pull", self.base_url);
		let body = json!({"model": model, "stream": true});
		let response = self
			.agent()?
			.post(&url)
			.set("Content-Type", "application/json")
			.send_string(&body.to_string())
			.map_err(map_ureq_error)?;
		let reader = BufReader::new(response.into_reader());
		for line in reader.lines() {
			if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
				return Err(OllamaError::Cancelled);
			}
			let line = line.map_err(|e| OllamaError::Unreachable(e.to_string()))?;
			let line = line.trim();
			if line.is_empty() {
				continue;
			}
			let value: Value = serde_json::from_str(line).map_err(|e| OllamaError::Parse(format!("{e}: {line}")))?;
			if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
				return Err(OllamaError::Api(error.to_string()));
			}
			let mut status = value
				.get("status")
				.and_then(|v| v.as_str())
				.unwrap_or("pulling")
				.to_string();
			if let (Some(total), Some(completed)) = (
				value.get("total").and_then(|v| v.as_u64()),
				value.get("completed").and_then(|v| v.as_u64()),
			) && total > 0
			{
				status.push_str(&format!(" {:.0}%", (completed as f64 / total as f64) * 100.0));
			}
			on_progress(&status);
			if value.get("status").and_then(|v| v.as_str()) == Some("success") {
				break;
			}
		}
		Ok(())
	}

	/// Streams a chat completion. `on_delta` receives content deltas; thinking deltas are kept
	/// in the result but not passed to `on_delta`.
	pub fn chat_stream<F: FnMut(&str)>(
		&self,
		turns: &[PromptTurn],
		options: &ChatOptions,
		cancel: Option<&AtomicBool>,
		mut on_delta: F,
	) -> Result<ChatResult, OllamaError> {
		if self.model.trim().is_empty() {
			return Err(OllamaError::NotConfigured);
		}
		let url = format!("{}/api/chat", self.base_url);
		let mut body = json!({
			"model": self.model,
			"messages": turns.iter().map(|t| json!({"role": t.role, "content": t.content})).collect::<Vec<_>>(),
			"stream": true,
			"options": {
				"temperature": options.temperature,
				"num_predict": options.max_tokens,
			}
		});
		if let Some(think) = options.think {
			body["think"] = json!(think);
		}
		let agent = self.agent()?;
		let response = match agent
			.post(&url)
			.set("Content-Type", "application/json")
			.send_string(&body.to_string())
		{
			Ok(response) => response,
			Err(error) => {
				let mapped = map_ureq_error(error);
				// Older Ollama versions reject the `think` field. Retry once without it.
				if options.think.is_some() {
					if let OllamaError::Http(_, message) = &mapped
						&& message.to_lowercase().contains("think")
					{
						if let Some(obj) = body.as_object_mut() {
							obj.remove("think");
						}
						agent
							.post(&url)
							.set("Content-Type", "application/json")
							.send_string(&body.to_string())
							.map_err(map_ureq_error)?
					} else {
						return Err(mapped);
					}
				} else {
					return Err(mapped);
				}
			}
		};

		let mut result = ChatResult::default();
		let reader = BufReader::new(response.into_reader());
		let mut saw_done = false;
		for line in reader.lines() {
			if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
				return Err(OllamaError::Cancelled);
			}
			let line = line.map_err(|e| OllamaError::Unreachable(e.to_string()))?;
			let line = line.trim();
			if line.is_empty() {
				continue;
			}
			let value: Value = serde_json::from_str(line).map_err(|e| OllamaError::Parse(format!("{e}: {line}")))?;
			if let Some(error) = value.get("error").and_then(|e| e.as_str()) {
				return Err(OllamaError::Api(error.to_string()));
			}
			if let Some(message) = value.get("message") {
				if let Some(thinking) = message.get("thinking").and_then(|v| v.as_str()) {
					result.thinking.push_str(thinking);
				}
				if let Some(content) = message.get("content").and_then(|v| v.as_str())
					&& !content.is_empty()
				{
					result.content.push_str(content);
					on_delta(content);
				}
			}
			if value.get("done").and_then(|v| v.as_bool()) == Some(true) {
				saw_done = true;
				result.eval_count = value.get("eval_count").and_then(|v| v.as_u64());
				result.total_duration_ns = value.get("total_duration").and_then(|v| v.as_u64());
				break;
			}
		}
		if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
			return Err(OllamaError::Cancelled);
		}
		if !saw_done && result.content.is_empty() && result.thinking.is_empty() {
			return Err(OllamaError::Parse("stream ended without a response".into()));
		}
		Ok(result)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::io::{Read, Write};
	use std::net::TcpListener;
	use std::sync::mpsc;
	use std::thread;

	fn fake_server(response_body: String, status: &str) -> (String, mpsc::Receiver<String>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let addr = listener.local_addr().unwrap();
		let (tx, rx) = mpsc::channel();
		let status = status.to_string();
		thread::spawn(move || {
			let (mut stream, _) = listener.accept().unwrap();
			let mut buf = Vec::new();
			let mut tmp = [0u8; 4096];
			let mut header_end = None;
			loop {
				let n = stream.read(&mut tmp).unwrap_or(0);
				if n == 0 {
					break;
				}
				buf.extend_from_slice(&tmp[..n]);
				if header_end.is_none() {
					header_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
				}
				if let Some(end) = header_end {
					let headers = String::from_utf8_lossy(&buf[..end]);
					let length: usize = headers
						.lines()
						.find_map(|l| {
							l.to_lowercase()
								.strip_prefix("content-length:")
								.map(|v| v.trim().parse().unwrap_or(0))
						})
						.unwrap_or(0);
					if buf.len() >= end + length {
						break;
					}
				}
			}
			let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
			let response = format!(
				"HTTP/1.1 {status}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
				response_body.len(),
				response_body
			);
			let _ = stream.write_all(response.as_bytes());
		});
		(format!("http://{addr}"), rx)
	}

	#[test]
	fn lists_models() {
		let body = r#"{"models":[{"name":"qwen3:1.7b","size":1470000000,"details":{"family":"qwen3","parameter_size":"1.7B"}},{"name":"granite3.3:2b","size":1500000000,"details":{"family":"granite","parameter_size":"2B"}}]}"#;
		let (url, rx) = fake_server(body.into(), "200 OK");
		let client = OllamaClient::new(&url, "");
		let models = client.list_models().unwrap();
		assert_eq!(models.len(), 2);
		assert_eq!(models[0].name, "granite3.3:2b");
		assert_eq!(models[1].parameter_size, "1.7B");
		let request = rx.recv().unwrap();
		assert!(request.starts_with("GET /api/tags "));
	}

	#[test]
	fn streams_chat_deltas_and_sends_options() {
		let ndjson = [
			r#"{"message":{"role":"assistant","content":"Hello"},"done":false}"#,
			r#"{"message":{"role":"assistant","content":" team","thinking":"ignored"},"done":false}"#,
			r#"{"done":true,"eval_count":12,"total_duration":1000}"#,
		]
		.join("\n");
		let (url, rx) = fake_server(format!("{ndjson}\n"), "200 OK");
		let client = OllamaClient::new(&url, "test-model");
		let mut deltas = String::new();
		let result = client
			.chat_stream(
				&[PromptTurn::system("sys"), PromptTurn::user("hi")],
				&ChatOptions {
					temperature: 0.0,
					max_tokens: 64,
					think: Some(false),
				},
				None,
				|delta| deltas.push_str(delta),
			)
			.unwrap();
		assert_eq!(result.content, "Hello team");
		assert_eq!(result.thinking, "ignored");
		assert_eq!(result.eval_count, Some(12));
		assert_eq!(deltas, "Hello team");
		let request = rx.recv().unwrap();
		assert!(request.starts_with("POST /api/chat "));
		let body = request.split("\r\n\r\n").nth(1).unwrap();
		let json: Value = serde_json::from_str(body).unwrap();
		assert_eq!(json["model"], "test-model");
		assert_eq!(json["stream"], true);
		assert_eq!(json["think"], false);
		assert_eq!(json["options"]["num_predict"], 64);
		assert_eq!(json["messages"][0]["role"], "system");
	}

	#[test]
	fn reports_api_errors() {
		let (url, _rx) = fake_server(r#"{"error":"model 'missing' not found"}"#.into(), "404 Not Found");
		let client = OllamaClient::new(&url, "missing");
		let error = client
			.chat_stream(
				&[PromptTurn::user("hi")],
				&ChatOptions {
					temperature: 0.0,
					max_tokens: 16,
					think: None,
				},
				None,
				|_| {},
			)
			.unwrap_err();
		assert!(matches!(error, OllamaError::Http(404, ref message) if message.contains("not found")));
	}

	#[test]
	fn requires_a_model() {
		let client = OllamaClient::new("http://127.0.0.1:1", "");
		let error = client
			.chat_stream(
				&[PromptTurn::user("hi")],
				&ChatOptions {
					temperature: 0.0,
					max_tokens: 16,
					think: None,
				},
				None,
				|_| {},
			)
			.unwrap_err();
		assert_eq!(error, OllamaError::NotConfigured);
	}

	#[test]
	fn unloads_a_model() {
		let (url, rx) = fake_server(r#"{"model":"test-model","done":true}"#.into(), "200 OK");
		let client = OllamaClient::new(&url, "test-model");
		client.unload_model().unwrap();
		let request = rx.recv().unwrap();
		assert!(request.starts_with("POST /api/generate "));
		let body = request.split("\r\n\r\n").nth(1).unwrap();
		let json: Value = serde_json::from_str(body).unwrap();
		assert_eq!(json["model"], "test-model");
		assert_eq!(json["keep_alive"], 0);
	}

	#[test]
	fn lists_running_models() {
		let (url, rx) = fake_server(
			r#"{"models":[{"name":"granite3.3:2b"},{"name":"qwen3:1.7b"}]}"#.into(),
			"200 OK",
		);
		let client = OllamaClient::new(&url, "");
		assert_eq!(client.running_models().unwrap(), vec!["granite3.3:2b", "qwen3:1.7b"]);
		assert!(rx.recv().unwrap().starts_with("GET /api/ps "));
	}

	#[test]
	fn loads_custom_ca_and_client_certificate_files() {
		let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tls");
		let ca = dir.join("ca-cert.pem").display().to_string();
		let cert = dir.join("client-cert.pem").display().to_string();
		let key = dir.join("client-key.pem").display().to_string();

		let ca_only = TlsPaths {
			ca_cert: ca.clone(),
			..Default::default()
		};
		assert!(build_tls_config(&ca_only).is_ok());

		let mtls = TlsPaths {
			ca_cert: ca.clone(),
			client_cert: cert.clone(),
			client_key: key.clone(),
		};
		assert!(build_tls_config(&mtls).is_ok());

		let client_only = TlsPaths {
			client_cert: cert.clone(),
			client_key: key.clone(),
			..Default::default()
		};
		assert!(build_tls_config(&client_only).is_ok());
	}

	#[test]
	fn rejects_incomplete_and_invalid_tls_files() {
		let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tls");
		let cert = dir.join("client-cert.pem").display().to_string();
		let key = dir.join("client-key.pem").display().to_string();
		let missing = TlsPaths {
			ca_cert: "/nonexistent/iris-ca.pem".into(),
			..Default::default()
		};
		assert!(
			matches!(build_tls_config(&missing), Err(OllamaError::Tls(ref m)) if m.contains("cannot open CA certificate"))
		);
		let cert_without_key = TlsPaths {
			client_cert: cert.clone(),
			..Default::default()
		};
		assert!(
			matches!(build_tls_config(&cert_without_key), Err(OllamaError::Tls(ref m)) if m.contains("requires a client private key"))
		);
		let key_without_cert = TlsPaths {
			client_key: key,
			..Default::default()
		};
		assert!(
			matches!(build_tls_config(&key_without_cert), Err(OllamaError::Tls(ref m)) if m.contains("requires a client certificate"))
		);

		let bad_path = std::env::temp_dir().join(format!("iris-tls-test-{}.pem", std::process::id()));
		std::fs::write(&bad_path, "not a pem").unwrap();
		let bad = TlsPaths {
			ca_cert: bad_path.display().to_string(),
			..Default::default()
		};
		assert!(
			matches!(build_tls_config(&bad), Err(OllamaError::Tls(ref m)) if m.contains("has no PEM certificates"))
		);
		let _ = std::fs::remove_file(&bad_path);
	}

	#[test]
	fn configured_client_carries_tls_paths() {
		let mut settings = Settings::default();
		settings.ollama_url = "http://127.0.0.1:9".into();
		settings.ollama_ca_cert = "/tmp/ca.pem".into();
		settings.ollama_client_cert = "/tmp/cert.pem".into();
		settings.ollama_client_key = "/tmp/key.pem".into();
		let client = OllamaClient::configured("https://ollama.example.test:11434", "model", &settings);
		assert_eq!(client.base_url, "https://ollama.example.test:11434");
		assert_eq!(client.tls, TlsPaths::from_settings(&settings));
		assert!(!client.tls.is_empty());
	}

	#[test]
	fn pulls_a_model_with_progress() {
		let body = [
			r#"{"status":"pulling manifest"}"#,
			r#"{"status":"downloading","total":100,"completed":50}"#,
			r#"{"status":"success"}"#,
		]
		.join("\n")
			+ "\n";
		let (url, rx) = fake_server(body, "200 OK");
		let client = OllamaClient::new(&url, "");
		let mut statuses = Vec::new();
		client
			.pull_model("granite3.3:2b", None, |status| statuses.push(status.to_string()))
			.unwrap();
		assert_eq!(statuses, vec!["pulling manifest", "downloading 50%", "success"]);
		let request = rx.recv().unwrap();
		assert!(request.starts_with("POST /api/pull "));
		assert!(request.contains("granite3.3:2b"));
	}
}
