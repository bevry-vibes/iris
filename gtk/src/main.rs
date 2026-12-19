//! Iris for Fedora Linux: GTK4 interface and Ollama backend.
//!
//! GUI: run `iris` with no arguments.
//! Headless: `--check`, `--list-models`, `--smoke-test`, `--version`, `--help`.

mod accessibility;
mod app;
mod checker;
mod clipboard;
mod diff;
mod fix_guard;
mod focus;
mod language;
mod learn;
mod ollama;
mod prompts;
mod protector;
mod settings;
mod settings_ui;
mod setup_ui;
mod shortcuts;
mod tones;
mod tray;
mod updates;
mod window_state;

use std::io::Read;
use std::process::ExitCode;

use gtk::gio::prelude::{ApplicationExt, ApplicationExtManual};
use ollama::OllamaClient;
use prompts::Mode;
use settings::Settings;

const USAGE: &str = "\
Iris for Fedora Linux

Usage:
  iris                              Open the GTK window
  iris --open                       Open or focus the Iris window
  iris --quick-fix                  Fix the focused text box or clipboard text with Ollama
  iris --install-shortcuts          Install the GNOME shortcuts and Iris Quick Fix extension
  iris --check-update               Check GitHub for a newer Linux release
  iris --install-update             Download, verify, and install the latest Linux release
  iris --check [TEXT] [options]     Check text with Ollama (reads stdin when TEXT is omitted or -)
  iris --lookup <word> [options]    Show definition, usage guide, and etymology for a word
  iris --list-models [options]      List installed Ollama models
  iris --smoke-test [options]       Check the Ollama connection and print a summary
  iris --version                    Print the version
  iris --help                       Print this help

Options:
  --mode <id>          fix, professional, friendly, concise, clearer, funny, or a custom tone id
  --model <name>       Ollama model (default: settings.json, then the first installed model)
  --ollama-url <url>   Ollama server (default: settings.json, then http://127.0.0.1:11434)
  --ollama-ca <path>   PEM CA certificate for a private or self-signed HTTPS Ollama server
  --ollama-client-cert <path>  PEM client certificate chain for Ollama mTLS
  --ollama-client-key <path>   PEM client private key for Ollama mTLS
  --explain            With --check, explain each change and changed word
  --json               Print machine-readable JSON for --check, --lookup, --list-models, and update commands

Environment:
  OLLAMA_HOST          Default Ollama server when settings.json has no URL
  IRIS_OLLAMA_MODEL    Default model when settings.json has no model
  IRIS_HOME        Directory that holds settings.json (tests)
";

struct Args {
	open: bool,
	quick_fix: bool,
	install_shortcuts: bool,
	check_update: bool,
	install_update: bool,
	check: Option<String>,
	check_set: bool,
	explain: bool,
	lookup: Option<String>,
	list_models: bool,
	smoke_test: bool,
	version: bool,
	help: bool,
	mode: Option<String>,
	model: Option<String>,
	ollama_url: Option<String>,
	ollama_ca: Option<String>,
	ollama_client_cert: Option<String>,
	ollama_client_key: Option<String>,
	json: bool,
}

fn parse_args() -> Result<Args, String> {
	let mut args = Args {
		open: false,
		quick_fix: false,
		install_shortcuts: false,
		check_update: false,
		install_update: false,
		check: None,
		check_set: false,
		explain: false,
		lookup: None,
		list_models: false,
		smoke_test: false,
		version: false,
		help: false,
		mode: None,
		model: None,
		ollama_url: None,
		ollama_ca: None,
		ollama_client_cert: None,
		ollama_client_key: None,
		json: false,
	};
	let mut raw = std::env::args().skip(1);
	let mut iter = raw.by_ref().peekable();
	while let Some(arg) = iter.next() {
		match arg.as_str() {
			"--open" => args.open = true,
			"--quick-fix" => args.quick_fix = true,
			"--install-shortcuts" => args.install_shortcuts = true,
			"--check-update" => args.check_update = true,
			"--install-update" => args.install_update = true,
			"--check" => {
				args.check_set = true;
				if iter.peek().is_some_and(|next| !next.starts_with("--")) {
					args.check = Some(iter.next().unwrap());
				}
			}
			"--explain" => args.explain = true,
			"--lookup" => args.lookup = Some(iter.next().ok_or("missing value for --lookup")?),
			"--list-models" => args.list_models = true,
			"--smoke-test" => args.smoke_test = true,
			"--version" | "-V" => args.version = true,
			"--help" | "-h" => args.help = true,
			"--json" => args.json = true,
			"--mode" => args.mode = Some(iter.next().ok_or("missing value for --mode")?),
			"--model" => args.model = Some(iter.next().ok_or("missing value for --model")?),
			"--ollama-url" => args.ollama_url = Some(iter.next().ok_or("missing value for --ollama-url")?),
			"--ollama-ca" => args.ollama_ca = Some(iter.next().ok_or("missing value for --ollama-ca")?),
			"--ollama-client-cert" => {
				args.ollama_client_cert = Some(iter.next().ok_or("missing value for --ollama-client-cert")?)
			}
			"--ollama-client-key" => {
				args.ollama_client_key = Some(iter.next().ok_or("missing value for --ollama-client-key")?)
			}
			other if other.starts_with("--") => return Err(format!("unknown option: {other}")),
			other if args.check_set && args.check.is_none() => args.check = Some(other.to_string()),
			other => return Err(format!("unexpected argument: {other}")),
		}
	}
	Ok(args)
}

fn read_stdin() -> Result<String, String> {
	let mut text = String::new();
	std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
	Ok(text)
}

fn read_check_text(args: &Args) -> Result<String, String> {
	match &args.check {
		Some(text) if text != "-" => Ok(text.clone()),
		_ => read_stdin(),
	}
}

fn tls_paths(settings: &Settings, args: &Args) -> ollama::TlsPaths {
	let mut tls = ollama::TlsPaths::from_settings(settings);
	if let Some(value) = &args.ollama_ca {
		tls.ca_cert = value.clone();
	}
	if let Some(value) = &args.ollama_client_cert {
		tls.client_cert = value.clone();
	}
	if let Some(value) = &args.ollama_client_key {
		tls.client_key = value.clone();
	}
	tls
}

fn resolve_client(settings: &Settings, args: &Args) -> Result<(OllamaClient, Vec<ollama::OllamaModel>), String> {
	let url = args.ollama_url.clone().unwrap_or_else(|| settings.ollama_url.clone());
	let tls = tls_paths(settings, args);
	let client = OllamaClient::new(&url, "").with_tls(tls.clone());
	let models = client.list_models().map_err(|e| e.to_string())?;
	let model = args
		.model
		.clone()
		.or_else(|| settings.resolved_model(&models.iter().map(|m| m.name.clone()).collect::<Vec<_>>()))
		.ok_or_else(|| "No Ollama models are installed. Run: ollama pull nemotron-3-nano:4b".to_string())?;
	Ok((OllamaClient::new(&url, &model).with_tls(tls), models))
}

fn run_cli(args: Args) -> Result<ExitCode, String> {
	if args.help || (!args.check_set && args.lookup.is_none() && !args.list_models && !args.smoke_test && !args.version)
	{
		if args.help {
			print!("{USAGE}");
			return Ok(ExitCode::SUCCESS);
		}
		return Err("not a cli command".into());
	}
	if args.version {
		println!("iris {}", env!("CARGO_PKG_VERSION"));
		return Ok(ExitCode::SUCCESS);
	}
	if args.explain && !args.check_set {
		return Err("--explain needs --check".into());
	}
	let settings = Settings::load();
	let url = args.ollama_url.clone().unwrap_or_else(|| settings.ollama_url.clone());
	if args.list_models {
		let client = OllamaClient::new(&url, "").with_tls(tls_paths(&settings, &args));
		let models = client.list_models().map_err(|e| e.to_string())?;
		if args.json {
			let items: Vec<serde_json::Value> = models
				.iter()
				.map(|m| {
					serde_json::json!({
						"name": m.name,
						"size": m.size,
						"family": m.family,
						"parameterSize": m.parameter_size,
					})
				})
				.collect();
			println!("{}", serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?);
		} else {
			for model in models {
				if model.parameter_size.is_empty() && model.family.is_empty() {
					println!("{}", model.name);
				} else {
					println!("{}\t{}\t{}", model.name, model.parameter_size, model.family);
				}
			}
		}
		return Ok(ExitCode::SUCCESS);
	}
	if args.smoke_test {
		let client = OllamaClient::new(&url, "").with_tls(tls_paths(&settings, &args));
		let version = client.version().map_err(|e| e.to_string())?;
		let models = client.list_models().map_err(|e| e.to_string())?;
		let selected = args
			.model
			.clone()
			.or_else(|| settings.resolved_model(&models.iter().map(|m| m.name.clone()).collect::<Vec<_>>()));
		if args.json {
			let value = serde_json::json!({
				"ok": true,
				"ollamaUrl": client.base_url,
				"ollamaVersion": version,
				"models": models.iter().map(|m| &m.name).collect::<Vec<_>>(),
				"selectedModel": selected,
			});
			println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
		} else {
			println!("Ollama {} at {}: {} models", version, client.base_url, models.len());
			for model in &models {
				println!("  {}", model.label());
			}
			if let Some(model) = selected {
				println!("selected: {model}");
			} else {
				println!("selected: none (run: ollama pull nemotron-3-nano:4b)");
			}
		}
		return Ok(ExitCode::SUCCESS);
	}
	// --lookup
	if let Some(word) = args.lookup.clone() {
		let (client, _models) = resolve_client(&settings, &args)?;
		let guide = checker::lookup_word(&client, &settings, &word, None, |_| {}).map_err(|error| error.to_string())?;
		if args.json {
			let value = serde_json::json!({
				"ok": true,
				"word": word,
				"model": client.model,
				"guide": guide,
			});
			println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
		} else {
			println!("{guide}");
		}
		return Ok(ExitCode::SUCCESS);
	}
	// --check
	let text = read_check_text(&args)?;
	let (client, _models) = resolve_client(&settings, &args)?;
	let mode_id = args.mode.clone().unwrap_or_else(|| "fix".into());
	let mode: Mode = prompts::mode_by_id(&settings.custom_tones, &mode_id);
	if mode.id != mode_id {
		return Err(format!("unknown mode: {mode_id}"));
	}
	let result =
		checker::check_text(&client, &settings, &text, &mode, false, None, |_| {}).map_err(|e| e.to_string())?;
	let explanation = if args.explain {
		let changes = result.changes();
		Some(
			checker::explain_changes(
				&client,
				&settings,
				&result.original,
				&result.text,
				&changes,
				None,
				|_| {},
			)
			.map_err(|e| e.to_string())?,
		)
	} else {
		None
	};
	if args.json {
		let segments: Vec<serde_json::Value> = result
			.segments
			.iter()
			.map(|seg| match seg {
				diff::Seg::Same(s) => serde_json::json!({"kind": "same", "text": s}),
				diff::Seg::Removed(s) => serde_json::json!({"kind": "removed", "text": s}),
				diff::Seg::Added(s) => serde_json::json!({"kind": "added", "text": s}),
			})
			.collect();
		let verdict = result.verdict.map(|v| match v {
			fix_guard::VerdictKind::Unchanged => "unchanged",
			fix_guard::VerdictKind::Minor => "minor",
			fix_guard::VerdictKind::Heavy => "heavy",
		});
		let mut value = serde_json::json!({
			"ok": true,
			"mode": result.mode.id,
			"model": result.model,
			"original": result.original,
			"text": result.text,
			"changedWords": result.changed_words,
			"translated": result.translated,
			"verdict": verdict,
			"latencyMs": result.latency_ms,
			"segments": segments,
		});
		if let Some(explanation) = explanation {
			value["explanation"] = serde_json::Value::String(explanation);
		}
		println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
	} else if let Some(explanation) = explanation {
		println!("{}\n\n{}", result.text, explanation);
	} else {
		println!("{}", result.text);
	}
	Ok(ExitCode::SUCCESS)
}

fn update_asset_json(asset: Option<&updates::UpdateAsset>) -> serde_json::Value {
	match asset {
		Some(asset) => serde_json::json!({
			"name": asset.name,
			"url": asset.url,
			"checksumUrl": asset.checksum_url,
			"signatureUrl": asset.signature_url,
		}),
		None => serde_json::Value::Null,
	}
}

fn run_update_cli(args: &Args) -> Result<ExitCode, String> {
	if args.check_update && args.install_update {
		return Err("Use either --check-update or --install-update, not both.".into());
	}
	if args.install_update
		&& let Some(message) = updates::flatpak_update_message()
	{
		return Err(message);
	}
	let status = updates::check_for_update(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())?;
	let (current, latest, url, available) = match &status {
		updates::UpdateStatus::UpToDate { current, latest, .. } => (current.as_str(), latest.as_str(), "", false),
		updates::UpdateStatus::Available {
			current, latest, url, ..
		} => (current.as_str(), latest.as_str(), url.as_str(), true),
	};
	let asset = match &status {
		updates::UpdateStatus::UpToDate { asset, .. } | updates::UpdateStatus::Available { asset, .. } => asset.clone(),
	};
	if args.check_update {
		if args.json {
			let value = serde_json::json!({
				"ok": true,
				"upToDate": !available,
				"current": current,
				"latest": latest,
				"url": url,
				"asset": update_asset_json(asset.as_ref()),
			});
			println!(
				"{}",
				serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?
			);
		} else if available {
			println!("Iris {latest} is available (you have {current}).");
			if !url.is_empty() {
				println!("Release: {url}");
			}
			if let Some(asset) = &asset {
				println!("Linux package: {}", asset.url);
			}
		} else {
			println!("Iris {latest} is up to date (you have {current}).");
		}
		return Ok(ExitCode::SUCCESS);
	}
	let asset = asset.ok_or_else(|| {
		format!(
			"The latest release ({latest}) has no Linux package for {}.",
			std::env::consts::ARCH
		)
	})?;
	let path = updates::install_update(&asset).map_err(|error| error.to_string())?;
	if args.json {
		let value = serde_json::json!({
			"ok": true,
			"installed": true,
			"version": latest,
			"path": path,
		});
		println!(
			"{}",
			serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?
		);
	} else {
		println!("Installed Iris {latest} at {}", path.display());
	}
	Ok(ExitCode::SUCCESS)
}

pub(crate) struct QuickFixOutcome {
	pub message: String,
	pub text: String,
}

pub(crate) fn run_quick_fix() -> Result<QuickFixOutcome, String> {
	let settings = Settings::load();
	let active_app = crate::window_state::active_app_id();
	if let Some(app) = active_app.as_deref()
		&& settings.is_excluded_app(app)
	{
		return Err(format!("Iris is turned off in {app}."));
	}
	let captured = match crate::focus::capture_active_app(&settings, active_app.as_deref()) {
		Ok(captured) => Some(captured),
		Err(crate::focus::FocusError::Unavailable(error)) => {
			if std::env::var_os("IRIS_DEBUG").is_some() {
				eprintln!("iris: focus capture failed: {error}");
			}
			None
		}
		Err(error) => return Err(error.to_string()),
	};
	let text = match &captured {
		Some(captured) => captured.text.clone(),
		None => {
			let text = clipboard::read_clipboard()?;
			if text.trim().is_empty() {
				return Err("The clipboard has no text.".into());
			}
			text
		}
	};
	if text.trim().is_empty() {
		return Err("The focused text box is empty.".into());
	}
	let tls = ollama::TlsPaths::from_settings(&settings);
	let client = OllamaClient::new(&settings.ollama_url, "").with_tls(tls.clone());
	let models = client.list_models().map_err(|error| error.to_string())?;
	let model = settings
		.resolved_model(&models.iter().map(|m| m.name.clone()).collect::<Vec<_>>())
		.ok_or_else(|| "No Ollama models are installed. Run: ollama pull nemotron-3-nano:4b".to_string())?;
	let client = OllamaClient::new(&settings.ollama_url, &model).with_tls(tls);
	let mode = Mode::fix();
	let result = checker::check_text(&client, &settings, &text, &mode, false, None, |_| {})
		.map_err(|error| error.to_string())?;
	if result.unchanged() || result.changed_words == 0 && result.original == result.text {
		return Ok(QuickFixOutcome {
			message: "No changes needed.".into(),
			text: result.text,
		});
	}
	let change = if result.translated {
		"Translated to English".to_string()
	} else if result.changed_words == 0 {
		"Fixed the text".to_string()
	} else {
		format!(
			"Fixed {} word{}",
			result.changed_words,
			if result.changed_words == 1 { "" } else { "s" }
		)
	};
	// Like upstream Iris, a translation or a big rewrite is never pasted in place without review.
	let needs_review = result.translated || result.verdict == Some(fix_guard::VerdictKind::Heavy);
	if captured.is_some() && needs_review {
		clipboard::write_clipboard(&result.text)?;
		return Ok(QuickFixOutcome {
			message: format!("{change}. Review before replacing; result copied to the clipboard."),
			text: result.text,
		});
	}
	if let Some(captured) = &captured {
		match crate::focus::replace_in_active_app(&captured.session, &result.text) {
			Ok(crate::focus::ReplaceOutcome::Replaced) => {
				return Ok(QuickFixOutcome {
					message: format!("{change} in the focused app."),
					text: result.text,
				});
			}
			Ok(crate::focus::ReplaceOutcome::FocusChanged) => {
				clipboard::write_clipboard(&result.text)?;
				return Ok(QuickFixOutcome {
					message: format!("{change}. Focus or text changed. Result copied to the clipboard."),
					text: result.text,
				});
			}
			Err(error) => {
				if std::env::var_os("IRIS_DEBUG").is_some() {
					eprintln!("iris: direct replace failed: {error}");
				}
				clipboard::write_clipboard(&result.text)?;
				return Ok(QuickFixOutcome {
					message: format!("{change}. Could not replace directly. Result copied to the clipboard."),
					text: result.text,
				});
			}
		}
	}
	clipboard::write_clipboard(&result.text)?;
	Ok(QuickFixOutcome {
		message: format!("{change}. Paste to replace."),
		text: result.text,
	})
}

fn main() -> ExitCode {
	gtk::glib::set_application_name("Iris");
	let args = match parse_args() {
		Ok(args) => args,
		Err(error) => {
			eprintln!("iris: {error}\n\n{USAGE}");
			return ExitCode::from(2);
		}
	};
	if args.check_update || args.install_update {
		return match run_update_cli(&args) {
			Ok(code) => code,
			Err(error) => {
				eprintln!("iris: {error}");
				ExitCode::from(1)
			}
		};
	}
	if args.install_shortcuts {
		let settings = Settings::load();
		return match crate::shortcuts::install_gnome_shortcuts(&settings) {
			Ok(message) => {
				println!("{message}");
				ExitCode::SUCCESS
			}
			Err(error) => {
				eprintln!("iris: {error}");
				ExitCode::from(1)
			}
		};
	}
	if args.quick_fix {
		return match run_quick_fix() {
			Ok(outcome) => {
				clipboard::notify("Iris", &outcome.message);
				println!("{}", outcome.text);
				ExitCode::SUCCESS
			}
			Err(error) => {
				clipboard::notify("Iris Quick Fix", &error);
				eprintln!("iris: {error}");
				ExitCode::from(1)
			}
		};
	}
	let cli_requested =
		args.check_set || args.lookup.is_some() || args.list_models || args.smoke_test || args.version || args.help;
	if cli_requested {
		match run_cli(args) {
			Ok(code) => return code,
			Err(error) => {
				eprintln!("iris: {error}");
				return ExitCode::from(1);
			}
		}
	}
	if std::env::var("IRIS_HEADLESS").is_ok() {
		eprintln!("iris: no display requested");
		return ExitCode::from(1);
	}
	// GNOME on Wayland places new windows under the pointer and does not let clients choose
	// their position. Use XWayland when it is available so the window geometry is restored.
	if std::env::var_os("GDK_BACKEND").is_none()
		&& std::env::var_os("DISPLAY").is_some()
		&& !std::env::var("IRIS_BACKEND").is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
	{
		// SAFETY: this runs before GTK starts and before any other thread is created.
		unsafe {
			std::env::set_var("GDK_BACKEND", "x11");
		}
	}
	let application = gtk::Application::builder().application_id("com.bevry.iris").build();
	application.connect_activate(|app| app::build_ui(app));
	let _ = application.run_with_args::<&str>(&["iris"]);
	ExitCode::SUCCESS
}
