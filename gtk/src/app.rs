//! GTK4 interface for Iris on Fedora Linux.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{
	Align, Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, DropDown, Entry, HeaderBar, Label,
	Orientation, ScrolledWindow, Spinner, TextView, ToggleButton, Window, WrapMode, gio, glib,
};

use crate::checker::{self, CheckResult};
use crate::diff::Seg;
use crate::fix_guard::VerdictKind;
use crate::learn::{self, AppliedEdit};
use crate::ollama::{OllamaClient, OllamaModel};
use crate::prompts::{self, Mode};
use crate::settings::{self, Settings};

const CSS: &str = include_str!("style.css");

struct State {
	settings: Settings,
	models: Vec<OllamaModel>,
	mode: Mode,
	result: Option<CheckResult>,
	last_applied: Option<AppliedEdit>,
	keep_offered: Option<String>,
	generation: u64,
	cancel: Option<Arc<AtomicBool>>,
	busy: bool,
	retry: bool,
}

struct Shared {
	state: RefCell<State>,
}

enum UiEvent {
	Partial {
		generation: u64,
		text: String,
	},
	Done {
		generation: u64,
		result: Result<CheckResult, String>,
	},
}

fn escape_markup(s: &str) -> String {
	glib::markup_escape_text(s).to_string()
}

fn diff_markup(segments: &[Seg]) -> String {
	let mut out = String::new();
	for seg in segments {
		match seg {
			Seg::Same(s) => out.push_str(&escape_markup(s)),
			Seg::Removed(s) => out.push_str(&format!(
				"<span strikethrough=\"true\" foreground=\"#a8324a\">{}</span>",
				escape_markup(s)
			)),
			Seg::Added(s) => out.push_str(&format!(
				"<span weight=\"bold\" foreground=\"#8a1c4a\" background=\"#ffd9e6\">{}</span>",
				escape_markup(s)
			)),
		}
	}
	out
}

fn text_of(view: &TextView) -> String {
	let buffer = view.buffer();
	buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
}

fn lines(text: &str) -> Vec<String> {
	text.lines()
		.map(|line| line.trim().to_string())
		.filter(|line| !line.is_empty())
		.collect()
}

fn model_names(models: &[OllamaModel]) -> Vec<String> {
	models.iter().map(|m| m.name.clone()).collect()
}

fn model_summary(shared: &Shared) -> String {
	let state = shared.state.borrow();
	let model = state.settings.resolved_model(&model_names(&state.models));
	match (model, state.models.len()) {
		(Some(model), 1) => format!("Ollama · {model}"),
		(Some(model), count) => format!("Ollama · {model} · {count} models"),
		(None, 0) => "Ollama · no models".to_string(),
		(None, _) => "Ollama · choose a model".to_string(),
	}
}

fn set_status(status: &Label, text: &str, error: bool) {
	status.remove_css_class("error");
	status.remove_css_class("muted");
	if error {
		status.add_css_class("error");
	} else {
		status.add_css_class("muted");
	}
	status.set_text(text);
}

fn populate_modes(modes_box: &GtkBox, shared: &Rc<Shared>, current_id: &str) {
	while let Some(child) = modes_box.first_child() {
		modes_box.remove(&child);
	}
	let custom = shared.state.borrow().settings.custom_tones.clone();
	let mut modes = vec![Mode::fix()];
	modes.extend(prompts::modes(&custom));
	let mut first: Option<ToggleButton> = None;
	let mut active_set = false;
	for mode in modes {
		let button = ToggleButton::with_label(&mode.label);
		button.add_css_class("mode-button");
		if let Some(first_button) = &first {
			button.set_group(Some(first_button));
		} else {
			first = Some(button.clone());
		}
		if mode.id == current_id || (!active_set && mode.is_fix()) {
			button.set_active(true);
			active_set = true;
			let shared = shared.clone();
			let mode_clone = mode.clone();
			shared.state.borrow_mut().mode = mode_clone;
		}
		let shared_toggle = shared.clone();
		let mode_toggle = mode.clone();
		button.connect_toggled(move |button| {
			if button.is_active() {
				shared_toggle.state.borrow_mut().mode = mode_toggle.clone();
			}
		});
		modes_box.append(&button);
	}
}

fn start_check(
	shared: &Rc<Shared>,
	input: &TextView,
	result_label: &Label,
	status_label: &Label,
	spinner: &Spinner,
	check_button: &Button,
	retry_button: &Button,
	copy_button: &Button,
	use_button: &Button,
	tx: &Sender<UiEvent>,
	retry: bool,
) {
	let text = text_of(input);
	if text.trim().is_empty() {
		set_status(status_label, "Type or paste some text first.", true);
		return;
	}
	let (settings, mode, url, model) = {
		let state = shared.state.borrow();
		let model = state
			.settings
			.resolved_model(&model_names(&state.models))
			.unwrap_or_default();
		(
			state.settings.clone(),
			state.mode.clone(),
			state.settings.ollama_url.clone(),
			model,
		)
	};
	if model.is_empty() {
		set_status(
			status_label,
			"No Ollama model found. Open Settings, start Ollama, and refresh the model list.",
			true,
		);
		return;
	}
	let generation = {
		let mut state = shared.state.borrow_mut();
		if let Some(cancel) = state.cancel.take() {
			cancel.store(true, Ordering::Relaxed);
		}
		let cancel = Arc::new(AtomicBool::new(false));
		state.cancel = Some(cancel);
		state.generation += 1;
		state.busy = true;
		state.retry = retry;
		state.result = None;
		state.generation
	};
	spinner.start();
	spinner.set_visible(true);
	check_button.set_sensitive(false);
	retry_button.set_sensitive(false);
	copy_button.set_sensitive(false);
	use_button.set_sensitive(false);
	set_status(status_label, &format!("Checking with {model}…"), false);
	result_label.set_markup(&format!("<span foreground=\"#7a6d62\">Waiting for Ollama…</span>"));

	let cancel = shared.state.borrow().cancel.clone().unwrap();
	let tx_partial = tx.clone();
	let tx_done = tx.clone();
	let settings_clone = settings.clone();
	let mode_clone = mode.clone();
	let input_text = text.clone();
	std::thread::spawn(move || {
		let client = OllamaClient::new(&url, &model);
		let result = checker::check_text(
			&client,
			&settings_clone,
			&input_text,
			&mode_clone,
			retry,
			Some(cancel.as_ref()),
			move |partial| {
				let _ = tx_partial.send(UiEvent::Partial {
					generation,
					text: partial.to_string(),
				});
			},
		)
		.map_err(|error| error.to_string());
		let _ = tx_done.send(UiEvent::Done { generation, result });
	});
}

fn show_result(
	shared: &Rc<Shared>,
	result: &CheckResult,
	result_label: &Label,
	status_label: &Label,
	retry_button: &Button,
	copy_button: &Button,
	use_button: &Button,
) {
	let markup = if result.translated {
		format!(
			"<span weight=\"bold\" foreground=\"#8a1c4a\">Translated to English</span>\n{}\n\n<span foreground=\"#6b5f55\">Original:</span> {}",
			escape_markup(&result.text),
			escape_markup(&result.original)
		)
	} else {
		diff_markup(&result.segments)
	};
	result_label.set_markup(&markup);
	let seconds = result.latency_ms as f64 / 1000.0;
	let summary = if result.translated {
		format!("Translated to English · {seconds:.1}s · {}", result.model)
	} else {
		match result.verdict {
			Some(VerdictKind::Unchanged) => format!("No mistakes found. · {seconds:.1}s · {}", result.model),
			Some(VerdictKind::Minor) => format!(
				"Fixed {} word{} · {seconds:.1}s · {}",
				result.changed_words,
				if result.changed_words == 1 { "" } else { "s" },
				result.model
			),
			Some(VerdictKind::Heavy) => format!(
				"Changed {} words. Check that this is still your voice. · {seconds:.1}s · {}",
				result.changed_words, result.model
			),
			None => {
				if result.unchanged() {
					format!("{}: no changes. · {seconds:.1}s · {}", result.mode.label, result.model)
				} else {
					format!(
						"{} · {} word{} changed · {seconds:.1}s · {}",
						result.mode.label,
						result.changed_words,
						if result.changed_words == 1 { "" } else { "s" },
						result.model
					)
				}
			}
		}
	};
	set_status(status_label, &summary, false);
	shared.state.borrow_mut().result = Some(result.clone());
	retry_button.set_sensitive(true);
	copy_button.set_sensitive(true);
	use_button.set_sensitive(true);
}

fn handle_event(
	shared: &Rc<Shared>,
	event: UiEvent,
	result_label: &Label,
	status_label: &Label,
	spinner: &Spinner,
	check_button: &Button,
	retry_button: &Button,
	copy_button: &Button,
	use_button: &Button,
) {
	match event {
		UiEvent::Partial { generation, text } => {
			if shared.state.borrow().generation != generation {
				return;
			}
			result_label.set_markup(&escape_markup(&text));
		}
		UiEvent::Done { generation, result } => {
			if shared.state.borrow().generation != generation {
				return;
			}
			{
				let mut state = shared.state.borrow_mut();
				state.busy = false;
				state.cancel = None;
			}
			spinner.stop();
			spinner.set_visible(false);
			check_button.set_sensitive(true);
			match result {
				Ok(result) => {
					show_result(
						shared,
						&result,
						result_label,
						status_label,
						retry_button,
						copy_button,
						use_button,
					);
				}
				Err(error) => {
					shared.state.borrow_mut().result = None;
					result_label.set_markup(&format!(
						"<span foreground=\"#a8324a\">{}</span>",
						escape_markup(&error)
					));
					set_status(status_label, &error, true);
					retry_button.set_sensitive(true);
					copy_button.set_sensitive(false);
					use_button.set_sensitive(false);
				}
			}
		}
	}
}

fn refresh_model_label(shared: &Rc<Shared>, model_label: &Label) {
	model_label.set_text(&model_summary(shared));
}

fn rebuild_tones_list(working: &Rc<RefCell<Settings>>, tones_list: &GtkBox) {
	while let Some(child) = tones_list.first_child() {
		tones_list.remove(&child);
	}
	let tones = working.borrow().custom_tones.clone();
	if tones.is_empty() {
		let empty = Label::new(Some("No custom tones yet."));
		empty.set_xalign(0.0);
		empty.add_css_class("muted");
		tones_list.append(&empty);
		return;
	}
	for tone in tones {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let text = if tone.instruction.is_empty() {
			tone.label.clone()
		} else {
			format!("{} - {}", tone.label, tone.instruction)
		};
		let label = Label::new(Some(&text));
		label.set_xalign(0.0);
		label.set_hexpand(true);
		label.set_wrap(true);
		let remove = Button::with_label("Remove");
		let working = working.clone();
		let list_handle = tones_list.clone();
		let tone_id = tone.id.clone();
		remove.connect_clicked(move |_| {
			working.borrow_mut().custom_tones.retain(|t| t.id != tone_id);
			rebuild_tones_list(&working, &list_handle);
		});
		row.append(&label);
		row.append(&remove);
		tones_list.append(&row);
	}
}

fn open_settings(
	parent: &ApplicationWindow,
	shared: &Rc<Shared>,
	modes_box: &GtkBox,
	model_label: &Label,
	main_status: &Label,
) {
	let window = Window::builder()
		.title("Iris Settings")
		.transient_for(parent)
		.modal(true)
		.default_width(660)
		.default_height(720)
		.build();
	window.add_css_class("iris-settings");
	let header = HeaderBar::new();
	header.set_title_widget(Some(&Label::new(Some("Settings"))));
	window.set_titlebar(Some(&header));

	let outer = GtkBox::new(Orientation::Vertical, 0);
	let content = GtkBox::new(Orientation::Vertical, 14);
	content.set_margin_top(18);
	content.set_margin_bottom(18);
	content.set_margin_start(20);
	content.set_margin_end(20);

	let working = Rc::new(RefCell::new(shared.state.borrow().settings.clone()));
	let initial_models = shared.state.borrow().models.clone();

	let heading = |text: &str| {
		let label = Label::new(Some(text));
		label.add_css_class("section-title");
		label.set_xalign(0.0);
		label
	};

	// Ollama settings.
	content.append(&heading("Ollama"));
	let url_label = Label::new(Some("Server URL"));
	url_label.set_xalign(0.0);
	url_label.add_css_class("field-label");
	content.append(&url_label);
	let url_entry = Entry::new();
	url_entry.set_text(&working.borrow().ollama_url);
	url_entry.set_hexpand(true);
	content.append(&url_entry);

	let model_row = GtkBox::new(Orientation::Horizontal, 8);
	let mut model_names_initial = model_names(&initial_models);
	if model_names_initial.is_empty() {
		model_names_initial.push("No models loaded".to_string());
	}
	let name_refs: Vec<&str> = model_names_initial.iter().map(|s| s.as_str()).collect();
	let model_dropdown = DropDown::from_strings(&name_refs);
	model_dropdown.set_hexpand(true);
	model_dropdown.add_css_class("model-dropdown");
	let selected_index = initial_models
		.iter()
		.position(|m| m.name == working.borrow().model)
		.or_else(|| {
			if working.borrow().model.is_empty() {
				Some(0)
			} else {
				None
			}
		})
		.unwrap_or(0) as u32;
	if !initial_models.is_empty() {
		model_dropdown.set_selected(selected_index.min((initial_models.len() - 1) as u32));
	}
	let refresh_button = Button::with_label("Refresh models");
	model_row.append(&model_dropdown);
	model_row.append(&refresh_button);
	content.append(&model_row);
	let connection_label = Label::new(None);
	connection_label.set_xalign(0.0);
	connection_label.set_wrap(true);
	connection_label.add_css_class("muted");
	if initial_models.is_empty() {
		connection_label.set_text("No models found. Check the URL and start Ollama.");
	} else {
		connection_label.set_text(&format!("{} models found.", initial_models.len()));
	}
	content.append(&connection_label);

	let think_check = CheckButton::with_label("Disable model thinking (faster replies)");
	think_check.set_active(working.borrow().think == Some(false));
	content.append(&think_check);

	// Protected words.
	content.append(&heading("Words to never change"));
	let glossary_hint = Label::new(Some(
		"One word or phrase per line. Iris keeps these exactly as written.",
	));
	glossary_hint.set_xalign(0.0);
	glossary_hint.set_wrap(true);
	glossary_hint.add_css_class("muted");
	content.append(&glossary_hint);
	let glossary_view = TextView::new();
	glossary_view.set_wrap_mode(WrapMode::WordChar);
	glossary_view.buffer().set_text(&working.borrow().glossary.join("\n"));
	let glossary_scroll = ScrolledWindow::builder()
		.min_content_height(84)
		.child(&glossary_view)
		.build();
	glossary_scroll.add_css_class("field-box");
	content.append(&glossary_scroll);

	// Style rules.
	content.append(&heading("Your style"));
	let style_hint = Label::new(Some("One rule per line, for example: never use exclamation marks."));
	style_hint.set_xalign(0.0);
	style_hint.set_wrap(true);
	style_hint.add_css_class("muted");
	content.append(&style_hint);
	let style_view = TextView::new();
	style_view.set_wrap_mode(WrapMode::WordChar);
	style_view.buffer().set_text(&working.borrow().style_rules.join("\n"));
	let style_scroll = ScrolledWindow::builder()
		.min_content_height(84)
		.child(&style_view)
		.build();
	style_scroll.add_css_class("field-box");
	content.append(&style_scroll);

	// Custom tones.
	content.append(&heading("Custom tones"));
	let tones_list = GtkBox::new(Orientation::Vertical, 4);
	content.append(&tones_list);
	let tone_row = GtkBox::new(Orientation::Horizontal, 8);
	let tone_label = Entry::new();
	tone_label.set_placeholder_text(Some("Tone name"));
	tone_label.set_width_chars(14);
	let tone_instruction = Entry::new();
	tone_instruction.set_placeholder_text(Some("What the tone does"));
	tone_instruction.set_hexpand(true);
	let add_tone_button = Button::with_label("Add tone");
	tone_row.append(&tone_label);
	tone_row.append(&tone_instruction);
	tone_row.append(&add_tone_button);
	content.append(&tone_row);

	let rebuild = rebuild_tones_list;
	rebuild(&working, &tones_list);
	{
		let working = working.clone();
		let label_entry = tone_label.clone();
		let instruction_entry = tone_instruction.clone();
		let tones_list = tones_list.clone();
		add_tone_button.connect_clicked(move |_| {
			let label = label_entry.text().to_string();
			let instruction = instruction_entry.text().to_string();
			if working.borrow_mut().add_custom_tone(&label, &instruction) {
				label_entry.set_text("");
				instruction_entry.set_text("");
				rebuild_tones_list(&working, &tones_list);
			}
		});
	}

	// Refresh models.
	{
		let url_entry = url_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let connection_label = connection_label.clone();
		let working = working.clone();
		let shared = shared.clone();
		refresh_button.connect_clicked(move |_| {
			let url = settings::normalize_url(&url_entry.text());
			let client = OllamaClient::new(&url, "");
			match client.list_models() {
				Ok(models) => {
					let names: Vec<String> = models.iter().map(|m| m.name.clone()).collect();
					connection_label.remove_css_class("error");
					connection_label.set_text(&format!("Connected. {} models found.", names.len()));
					if names.is_empty() {
						model_dropdown.set_model(Some(&gtk::StringList::new(&["No models loaded"])));
					} else {
						let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
						model_dropdown.set_model(Some(&gtk::StringList::new(&refs)));
						let chosen = working.borrow().model.clone();
						let index = names.iter().position(|n| n == &chosen).unwrap_or(0) as u32;
						model_dropdown.set_selected(index);
					}
					let mut state = shared.state.borrow_mut();
					state.models = models;
				}
				Err(error) => {
					connection_label.add_css_class("error");
					connection_label.set_text(&error.to_string());
				}
			}
		});
	}

	// Footer buttons.
	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_halign(Align::End);
	footer.set_margin_top(8);
	footer.set_margin_bottom(16);
	footer.set_margin_start(20);
	footer.set_margin_end(20);
	let cancel_button = Button::with_label("Cancel");
	let save_button = Button::with_label("Save");
	save_button.add_css_class("suggested-action");
	footer.append(&cancel_button);
	footer.append(&save_button);

	let scroll = ScrolledWindow::builder()
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&content)
		.build();
	outer.append(&scroll);
	outer.append(&footer);
	window.set_child(Some(&outer));

	{
		let window = window.clone();
		cancel_button.connect_clicked(move |_| {
			window.close();
		});
	}
	{
		let window = window.clone();
		let url_entry = url_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let think_check = think_check.clone();
		let glossary_view = glossary_view.clone();
		let style_view = style_view.clone();
		let working = working.clone();
		let shared = shared.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let main_status = main_status.clone();
		save_button.connect_clicked(move |_| {
			let selected_model = {
				let state = shared.state.borrow();
				let names = model_names(&state.models);
				let index = model_dropdown.selected() as usize;
				names.get(index).cloned()
			};
			let mut settings = working.borrow().clone();
			settings.ollama_url = settings::normalize_url(&url_entry.text());
			if let Some(model) = selected_model {
				settings.model = model;
			}
			settings.glossary = lines(&text_of(&glossary_view));
			settings.style_rules = lines(&text_of(&style_view));
			settings.think = if think_check.is_active() { Some(false) } else { None };
			settings.custom_tones.retain(|t| !t.label.trim().is_empty());
			match settings.save() {
				Ok(()) => {
					let current_mode = shared.state.borrow().mode.id.clone();
					{
						let mut state = shared.state.borrow_mut();
						state.settings = settings;
						if current_mode != "fix"
							&& !prompts::modes(&state.settings.custom_tones)
								.iter()
								.any(|m| m.id == current_mode)
						{
							state.mode = Mode::fix();
						}
					}
					populate_modes(&modes_box, &shared, &shared.state.borrow().mode.id.clone());
					refresh_model_label(&shared, &model_label);
					set_status(&main_status, "Settings saved.", false);
					window.close();
				}
				Err(error) => {
					set_status(&main_status, &error, true);
				}
			}
		});
	}

	window.present();
}

enum DialogEvent {
	Partial(u64, String),
	Done(u64, Result<String, String>),
}

fn dialog_settings_client(shared: &Rc<Shared>) -> Result<(OllamaClient, Settings), String> {
	let state = shared.state.borrow();
	let settings = state.settings.clone();
	let model = settings.resolved_model(&model_names(&state.models)).unwrap_or_default();
	if model.is_empty() {
		return Err("No Ollama model is selected. Open Settings and choose a model.".into());
	}
	Ok((OllamaClient::new(&settings.ollama_url, &model), settings))
}

fn dialog_window(parent: &ApplicationWindow, title: &str, width: i32, height: i32) -> Window {
	let window = Window::builder()
		.title(title)
		.transient_for(parent)
		.default_width(width)
		.default_height(height)
		.build();
	window.add_css_class("iris-settings");
	let header = HeaderBar::new();
	header.set_title_widget(Some(&Label::new(Some(title))));
	window.set_titlebar(Some(&header));
	window
}

fn dialog_label() -> Label {
	let label = Label::new(None);
	label.set_wrap(true);
	label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
	label.set_xalign(0.0);
	label.set_yalign(0.0);
	label.set_selectable(true);
	label.set_hexpand(true);
	label.set_margin_top(12);
	label.set_margin_bottom(12);
	label.set_margin_start(14);
	label.set_margin_end(14);
	label
}

fn open_explain_dialog(parent: &ApplicationWindow, shared: &Rc<Shared>) {
	let Some(result) = shared.state.borrow().result.clone() else {
		return;
	};
	if result.changed_words == 0 {
		return;
	}
	let Ok((client, settings)) = dialog_settings_client(shared) else {
		return;
	};
	let window = dialog_window(parent, "Explain changes", 680, 560);
	let root = GtkBox::new(Orientation::Vertical, 10);
	root.set_margin_top(14);
	root.set_margin_bottom(14);
	root.set_margin_start(16);
	root.set_margin_end(16);
	let status = Label::new(Some(&format!("Asking {}...", client.model)));
	status.set_xalign(0.0);
	status.add_css_class("muted");
	status.set_wrap(true);
	let header_row = GtkBox::new(Orientation::Horizontal, 8);
	let spinner = Spinner::new();
	let spinner_clone = spinner.clone();
	header_row.append(&spinner);
	header_row.append(&status);
	root.append(&header_row);
	let answer = dialog_label();
	answer.set_text("Reading the changes...");
	let scroll = ScrolledWindow::builder()
		.min_content_height(300)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&answer)
		.build();
	scroll.add_css_class("result-card");
	root.append(&scroll);
	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_halign(Align::End);
	let close = Button::with_label("Close");
	footer.append(&close);
	root.append(&footer);
	window.set_child(Some(&root));

	let (tx, rx) = mpsc::channel::<DialogEvent>();
	let rx = Rc::new(RefCell::new(rx));
	let closed = Rc::new(Cell::new(false));
	let cancel = Arc::new(AtomicBool::new(false));
	{
		let window = window.clone();
		close.connect_clicked(move |_| window.close());
	}
	{
		let closed = closed.clone();
		let cancel = cancel.clone();
		window.connect_close_request(move |_| {
			closed.set(true);
			cancel.store(true, Ordering::Relaxed);
			glib::Propagation::Proceed
		});
	}
	{
		let tx_partial = tx.clone();
		let tx_done = tx.clone();
		let cancel = cancel.clone();
		std::thread::spawn(move || {
			let changes = result.changes();
			let outcome = checker::explain_changes(
				&client,
				&settings,
				&result.original,
				&result.text,
				&changes,
				Some(cancel.as_ref()),
				move |partial| {
					let _ = tx_partial.send(DialogEvent::Partial(1, partial.to_string()));
				},
			)
			.map_err(|error| error.to_string());
			let _ = tx_done.send(DialogEvent::Done(1, outcome));
		});
	}
	{
		let answer = answer.clone();
		let status = status.clone();
		let closed = closed.clone();
		glib::timeout_add_local(Duration::from_millis(40), move || {
			if closed.get() {
				return glib::ControlFlow::Break;
			}
			let Ok(receiver) = rx.try_borrow() else {
				return glib::ControlFlow::Continue;
			};
			let mut done = false;
			while let Ok(event) = receiver.try_recv() {
				match event {
					DialogEvent::Partial(_, text) => answer.set_markup(&escape_markup(&text)),
					DialogEvent::Done(_, outcome) => {
						done = true;
						spinner_clone.stop();
						spinner_clone.set_visible(false);
						match outcome {
							Ok(text) => {
								answer.set_markup(&escape_markup(&text));
								status.remove_css_class("error");
								status.set_text("Explanation ready.");
							}
							Err(error) => {
								answer.set_markup(&format!(
									"<span foreground=\"#a8324a\">{}</span>",
									escape_markup(&error)
								));
								status.add_css_class("error");
								status.set_text(&error);
							}
						}
					}
				}
			}
			if done {
				glib::ControlFlow::Break
			} else {
				glib::ControlFlow::Continue
			}
		});
	}
	window.present();
}

fn open_word_guide_dialog(parent: &ApplicationWindow, shared: &Rc<Shared>, input: &TextView) {
	let initial = {
		let buffer = input.buffer();
		if let Some((start, end)) = buffer.selection_bounds() {
			let text = buffer.text(&start, &end, false).trim().to_string();
			if text.is_empty() { None } else { Some(text) }
		} else {
			None
		}
	};
	let window = dialog_window(parent, "Word guide", 680, 620);
	let root = GtkBox::new(Orientation::Vertical, 10);
	root.set_margin_top(14);
	root.set_margin_bottom(14);
	root.set_margin_start(16);
	root.set_margin_end(16);
	let search_row = GtkBox::new(Orientation::Horizontal, 8);
	let entry = Entry::new();
	entry.set_placeholder_text(Some("Word or phrase, for example: serendipity"));
	entry.set_hexpand(true);
	if let Some(word) = &initial {
		entry.set_text(word);
	}
	let lookup_button = Button::with_label("Look up");
	lookup_button.add_css_class("suggested-action");
	search_row.append(&entry);
	search_row.append(&lookup_button);
	root.append(&search_row);
	let status = Label::new(Some("Enter a word for its definition, usage guide, and etymology."));
	status.set_xalign(0.0);
	status.set_wrap(true);
	status.add_css_class("muted");
	root.append(&status);
	let answer = dialog_label();
	answer.set_text("The word guide will appear here.");
	let spinner = Spinner::new();
	spinner.set_visible(false);
	let result_row = GtkBox::new(Orientation::Horizontal, 8);
	result_row.append(&spinner);
	let answer_scroll = ScrolledWindow::builder()
		.min_content_height(340)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&answer)
		.build();
	answer_scroll.add_css_class("result-card");
	result_row.append(&answer_scroll);
	root.append(&result_row);
	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_halign(Align::End);
	let close = Button::with_label("Close");
	footer.append(&close);
	root.append(&footer);
	window.set_child(Some(&root));

	let (tx, rx) = mpsc::channel::<DialogEvent>();
	let rx = Rc::new(RefCell::new(rx));
	let closed = Rc::new(Cell::new(false));
	let current_gen = Rc::new(Cell::new(0u64));
	let cancel: Rc<RefCell<Option<Arc<AtomicBool>>>> = Rc::new(RefCell::new(None));
	{
		let window = window.clone();
		close.connect_clicked(move |_| window.close());
	}
	{
		let closed = closed.clone();
		let cancel = cancel.clone();
		window.connect_close_request(move |_| {
			closed.set(true);
			if let Some(flag) = cancel.borrow_mut().take() {
				flag.store(true, Ordering::Relaxed);
			}
			glib::Propagation::Proceed
		});
	}
	{
		let shared = shared.clone();
		let entry = entry.clone();
		let answer = answer.clone();
		let status = status.clone();
		let spinner = spinner.clone();
		let lookup_button = lookup_button.clone();
		let tx = tx.clone();
		let current_gen = current_gen.clone();
		let cancel = cancel.clone();
		let trigger_entry = entry.clone();
		let trigger_button = lookup_button.clone();
		let trigger = move || {
			let word = trigger_entry.text().trim().to_string();
			if word.is_empty() {
				set_status(&status, "Type a word or phrase to look up.", true);
				return;
			}
			let (client, settings) = match dialog_settings_client(&shared) {
				Ok(value) => value,
				Err(error) => {
					set_status(&status, &error, true);
					return;
				}
			};
			if let Some(flag) = cancel.borrow_mut().take() {
				flag.store(true, Ordering::Relaxed);
			}
			let flag = Arc::new(AtomicBool::new(false));
			*cancel.borrow_mut() = Some(flag.clone());
			let generation = current_gen.get() + 1;
			current_gen.set(generation);
			spinner.start();
			spinner.set_visible(true);
			trigger_button.set_sensitive(false);
			set_status(
				&status,
				&format!("Looking up \"{word}\" with {}...", client.model),
				false,
			);
			answer.set_text("Looking it up...");
			let tx_partial = tx.clone();
			let tx_done = tx.clone();
			std::thread::spawn(move || {
				let outcome = checker::lookup_word(&client, &settings, &word, Some(flag.as_ref()), move |partial| {
					let _ = tx_partial.send(DialogEvent::Partial(generation, partial.to_string()));
				})
				.map_err(|error| error.to_string());
				let _ = tx_done.send(DialogEvent::Done(generation, outcome));
			});
		};
		let trigger = Rc::new(trigger);
		{
			let trigger = trigger.clone();
			lookup_button.connect_clicked(move |_| trigger());
		}
		{
			let trigger = trigger.clone();
			entry.connect_activate(move |_| trigger());
		}
		if initial.is_some() {
			let lookup_button = lookup_button.clone();
			glib::timeout_add_local_once(Duration::from_millis(120), move || {
				lookup_button.emit_clicked();
			});
		}
	}
	{
		let answer = answer.clone();
		let status = status.clone();
		let spinner = spinner.clone();
		let lookup_button = lookup_button.clone();
		let closed = closed.clone();
		let current_gen = current_gen.clone();
		glib::timeout_add_local(Duration::from_millis(40), move || {
			if closed.get() {
				return glib::ControlFlow::Break;
			}
			let Ok(receiver) = rx.try_borrow() else {
				return glib::ControlFlow::Continue;
			};
			while let Ok(event) = receiver.try_recv() {
				match event {
					DialogEvent::Partial(generation, text) => {
						if generation == current_gen.get() {
							answer.set_markup(&escape_markup(&text));
						}
					}
					DialogEvent::Done(generation, outcome) => {
						if generation != current_gen.get() {
							continue;
						}
						spinner.stop();
						spinner.set_visible(false);
						lookup_button.set_sensitive(true);
						match outcome {
							Ok(text) => {
								answer.set_markup(&escape_markup(&text));
								status.remove_css_class("error");
								status.set_text("Word guide ready.");
							}
							Err(error) => {
								answer.set_markup(&format!(
									"<span foreground=\"#a8324a\">{}</span>",
									escape_markup(&error)
								));
								set_status(&status, &error, true);
							}
						}
					}
				}
			}
			glib::ControlFlow::Continue
		});
	}
	window.present();
}

pub fn build_ui(app: &Application) {
	if let Some(settings) = gtk::Settings::default() {
		settings.set_gtk_interface_color_scheme(gtk::InterfaceColorScheme::Light);
	}
	let provider = gtk::CssProvider::new();
	provider.load_from_string(CSS);
	if let Some(display) = gtk::gdk::Display::default() {
		gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
	}

	let settings = Settings::load();
	let client = OllamaClient::new(&settings.ollama_url, "");
	let (models, model_error) = match client.list_models() {
		Ok(models) => (models, None),
		Err(error) => (Vec::new(), Some(error.to_string())),
	};
	let shared = Rc::new(Shared {
		state: RefCell::new(State {
			settings,
			models,
			mode: Mode::fix(),
			result: None,
			last_applied: None,
			keep_offered: None,
			generation: 0,
			cancel: None,
			busy: false,
			retry: false,
		}),
	});

	let window = ApplicationWindow::builder()
		.application(app)
		.title("Iris")
		.default_width(780)
		.default_height(720)
		.build();
	window.add_css_class("iris-window");

	let header = HeaderBar::new();
	let header_title = Label::new(Some("Iris"));
	header_title.add_css_class("header-title");
	header.set_title_widget(Some(&header_title));
	let settings_button = Button::with_label("Settings");
	settings_button.add_css_class("flat");
	header.pack_end(&settings_button);
	let model_label = Label::new(None);
	model_label.add_css_class("model-label");
	header.pack_start(&model_label);
	window.set_titlebar(Some(&header));

	let root = GtkBox::new(Orientation::Vertical, 10);
	root.add_css_class("iris-root");
	root.set_margin_top(16);
	root.set_margin_bottom(16);
	root.set_margin_start(20);
	root.set_margin_end(20);

	let headline = Label::new(Some("Fix your grammar. Keep your voice."));
	headline.add_css_class("headline");
	headline.set_xalign(0.0);
	root.append(&headline);
	let tagline = Label::new(Some("Private, local checks on Fedora with GTK4 and Ollama."));
	tagline.add_css_class("tagline");
	tagline.set_xalign(0.0);
	root.append(&tagline);

	let modes_box = GtkBox::new(Orientation::Horizontal, 6);
	modes_box.add_css_class("mode-bar");
	populate_modes(&modes_box, &shared, "fix");
	root.append(&modes_box);

	let input_header = GtkBox::new(Orientation::Horizontal, 8);
	let input_title = Label::new(Some("Your text"));
	input_title.add_css_class("section-title");
	input_title.set_xalign(0.0);
	input_title.set_hexpand(true);
	let paste_button = Button::with_label("Paste");
	paste_button.add_css_class("flat");
	let clear_button = Button::with_label("Clear");
	clear_button.add_css_class("flat");
	input_header.append(&input_title);
	input_header.append(&paste_button);
	input_header.append(&clear_button);
	root.append(&input_header);

	let input = TextView::new();
	input.set_wrap_mode(WrapMode::WordChar);
	input.set_accepts_tab(false);
	input.set_left_margin(12);
	input.set_right_margin(12);
	input.set_top_margin(10);
	input.set_bottom_margin(10);
	let input_scroll = ScrolledWindow::builder()
		.min_content_height(150)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&input)
		.build();
	input_scroll.add_css_class("field-box");
	root.append(&input_scroll);

	let action_row = GtkBox::new(Orientation::Horizontal, 8);
	let spinner = Spinner::new();
	spinner.set_visible(false);
	spinner.set_valign(Align::Center);
	let hint = Label::new(Some("Ctrl+Enter checks the text"));
	hint.add_css_class("muted");
	hint.set_xalign(0.0);
	hint.set_hexpand(true);
	let check_button = Button::with_label("Fix and rewrite");
	check_button.add_css_class("suggested-action");
	check_button.add_css_class("check-button");
	action_row.append(&spinner);
	action_row.append(&hint);
	action_row.append(&check_button);
	root.append(&action_row);

	let result_header = GtkBox::new(Orientation::Horizontal, 8);
	let result_title = Label::new(Some("Result"));
	result_title.add_css_class("section-title");
	result_title.set_xalign(0.0);
	result_title.set_hexpand(true);
	let explain_button = Button::with_label("Explain");
	explain_button.add_css_class("flat");
	let guide_button = Button::with_label("Word guide");
	guide_button.add_css_class("flat");
	let retry_button = Button::with_label("Try again");
	retry_button.add_css_class("flat");
	retry_button.set_sensitive(false);
	let copy_button = Button::with_label("Copy");
	copy_button.add_css_class("flat");
	copy_button.set_sensitive(false);
	let use_button = Button::with_label("Use");
	use_button.add_css_class("flat");
	use_button.set_sensitive(false);
	result_header.append(&result_title);
	result_header.append(&explain_button);
	result_header.append(&guide_button);
	result_header.append(&retry_button);
	result_header.append(&copy_button);
	result_header.append(&use_button);
	root.append(&result_header);

	let result_label = Label::new(Some("Your fix or rewrite will appear here."));
	result_label.set_wrap(true);
	result_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
	result_label.set_xalign(0.0);
	result_label.set_yalign(0.0);
	result_label.set_selectable(true);
	result_label.set_hexpand(true);
	result_label.set_margin_top(12);
	result_label.set_margin_bottom(12);
	result_label.set_margin_start(14);
	result_label.set_margin_end(14);
	let result_scroll = ScrolledWindow::builder()
		.min_content_height(150)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&result_label)
		.build();
	result_scroll.add_css_class("result-card");
	root.append(&result_scroll);

	let status_label = Label::new(None);
	status_label.set_xalign(0.0);
	status_label.set_wrap(true);
	status_label.add_css_class("status-label");
	root.append(&status_label);

	let keep_bar = GtkBox::new(Orientation::Horizontal, 8);
	keep_bar.add_css_class("keep-bar");
	let keep_label = Label::new(None);
	keep_label.set_xalign(0.0);
	keep_label.set_hexpand(true);
	keep_label.set_wrap(true);
	let keep_yes = Button::with_label("Keep it");
	keep_yes.add_css_class("suggested-action");
	let keep_no = Button::with_label("No");
	keep_bar.append(&keep_label);
	keep_bar.append(&keep_yes);
	keep_bar.append(&keep_no);
	keep_bar.set_visible(false);
	root.append(&keep_bar);

	window.set_child(Some(&root));

	refresh_model_label(&shared, &model_label);
	if let Some(error) = model_error {
		set_status(&status_label, &error, true);
	}

	let (tx, rx): (Sender<UiEvent>, Receiver<UiEvent>) = mpsc::channel();
	let rx = Rc::new(RefCell::new(rx));
	{
		let shared = shared.clone();
		let result_label = result_label.clone();
		let status_label = status_label.clone();
		let spinner = spinner.clone();
		let check_button = check_button.clone();
		let retry_button = retry_button.clone();
		let copy_button = copy_button.clone();
		let use_button = use_button.clone();
		glib::timeout_add_local(Duration::from_millis(30), move || {
			let Ok(receiver) = rx.try_borrow() else {
				return glib::ControlFlow::Continue;
			};
			while let Ok(event) = receiver.try_recv() {
				handle_event(
					&shared,
					event,
					&result_label,
					&status_label,
					&spinner,
					&check_button,
					&retry_button,
					&copy_button,
					&use_button,
				);
			}
			glib::ControlFlow::Continue
		});
	}

	// Check button.
	{
		let shared = shared.clone();
		let input = input.clone();
		let result_label = result_label.clone();
		let status_label = status_label.clone();
		let spinner = spinner.clone();
		let check_button_clone = check_button.clone();
		let retry_button = retry_button.clone();
		let copy_button = copy_button.clone();
		let use_button = use_button.clone();
		let keep_bar = keep_bar.clone();
		let tx = tx.clone();
		check_button.connect_clicked(move |_| {
			{
				let mut state = shared.state.borrow_mut();
				state.last_applied = None;
				state.keep_offered = None;
			}
			keep_bar.set_visible(false);
			start_check(
				&shared,
				&input,
				&result_label,
				&status_label,
				&spinner,
				&check_button_clone,
				&retry_button,
				&copy_button,
				&use_button,
				&tx,
				false,
			);
		});
	}
	// Retry button.
	{
		let shared = shared.clone();
		let input = input.clone();
		let result_label = result_label.clone();
		let status_label = status_label.clone();
		let spinner = spinner.clone();
		let check_button = check_button.clone();
		let retry_button_clone = retry_button.clone();
		let copy_button = copy_button.clone();
		let use_button = use_button.clone();
		let keep_bar = keep_bar.clone();
		let tx = tx.clone();
		retry_button.connect_clicked(move |_| {
			{
				let mut state = shared.state.borrow_mut();
				state.last_applied = None;
				state.keep_offered = None;
			}
			keep_bar.set_visible(false);
			start_check(
				&shared,
				&input,
				&result_label,
				&status_label,
				&spinner,
				&check_button,
				&retry_button_clone,
				&copy_button,
				&use_button,
				&tx,
				true,
			);
		});
	}
	// Copy result.
	{
		let shared = shared.clone();
		let status_label = status_label.clone();
		copy_button.connect_clicked(move |_| {
			let text = shared.state.borrow().result.as_ref().map(|r| r.text.clone());
			if let Some(text) = text
				&& let Some(display) = gtk::gdk::Display::default()
			{
				display.clipboard().set_text(&text);
				set_status(&status_label, "Copied result to the clipboard.", false);
			}
		});
	}
	// Use result.
	{
		let shared = shared.clone();
		let input = input.clone();
		let status_label = status_label.clone();
		use_button.connect_clicked(move |_| {
			let result = shared.state.borrow().result.clone();
			if let Some(result) = result {
				let candidates = learn::candidates(&result.segments);
				{
					let mut state = shared.state.borrow_mut();
					state.keep_offered = None;
					state.last_applied = Some(AppliedEdit {
						result: result.text.clone(),
						candidates,
					});
				}
				input.buffer().set_text(&result.text);
				set_status(&status_label, "Result copied into the editor.", false);
			}
		});
	}
	// Learn words the writer puts back after using the result.
	{
		let shared = shared.clone();
		let keep_bar = keep_bar.clone();
		let keep_label = keep_label.clone();
		input.buffer().connect_changed(move |buffer| {
			let current = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
			let offer = {
				let state = shared.state.borrow();
				if state.keep_offered.is_some() {
					return;
				}
				let Some(edit) = &state.last_applied else {
					return;
				};
				learn::detect_reverted_words(edit, &current).into_iter().next()
			};
			if let Some(word) = offer {
				shared.state.borrow_mut().keep_offered = Some(word.clone());
				keep_label.set_text(&format!(
					"keep \"{word}\"? You changed it back. Iris won't touch it again."
				));
				keep_bar.set_visible(true);
			}
		});
	}
	{
		let shared = shared.clone();
		let keep_bar = keep_bar.clone();
		let status_label = status_label.clone();
		keep_yes.connect_clicked(move |_| {
			let word = shared.state.borrow().keep_offered.clone();
			if let Some(word) = word {
				let mut state = shared.state.borrow_mut();
				if !state.settings.glossary.contains(&word) {
					state.settings.glossary.push(word.clone());
					if let Err(error) = state.settings.save() {
						eprintln!("iris-gtk: cannot save glossary: {error}");
					}
				}
				drop(state);
				set_status(
					&status_label,
					&format!("Kept \"{word}\". Iris won't change it again."),
					false,
				);
			}
			keep_bar.set_visible(false);
		});
	}
	{
		let keep_bar = keep_bar.clone();
		keep_no.connect_clicked(move |_| {
			keep_bar.set_visible(false);
		});
	}
	// Paste.
	{
		let input = input.clone();
		let status_label = status_label.clone();
		paste_button.connect_clicked(move |_| {
			if let Some(display) = gtk::gdk::Display::default() {
				let input = input.clone();
				let status_label = status_label.clone();
				display
					.clipboard()
					.read_text_async(None::<&gio::Cancellable>, move |result| match result {
						Ok(Some(text)) => {
							input.buffer().set_text(&text);
							set_status(&status_label, "Pasted from the clipboard.", false);
						}
						Ok(None) => set_status(&status_label, "The clipboard has no text.", true),
						Err(error) => set_status(&status_label, &format!("Cannot read the clipboard: {error}"), true),
					});
			}
		});
	}
	// Clear.
	{
		let input = input.clone();
		let result_label = result_label.clone();
		let status_label = status_label.clone();
		let shared = shared.clone();
		let copy_button = copy_button.clone();
		let use_button = use_button.clone();
		let retry_button = retry_button.clone();
		let keep_bar = keep_bar.clone();
		clear_button.connect_clicked(move |_| {
			input.buffer().set_text("");
			{
				let mut state = shared.state.borrow_mut();
				state.result = None;
				state.last_applied = None;
				state.keep_offered = None;
			}
			keep_bar.set_visible(false);
			result_label.set_text("Your fix or rewrite will appear here.");
			status_label.set_text("");
			copy_button.set_sensitive(false);
			use_button.set_sensitive(false);
			retry_button.set_sensitive(false);
		});
	}
	// Explain changes.
	{
		let parent = window.clone();
		let shared = shared.clone();
		let status_label = status_label.clone();
		explain_button.connect_clicked(move |_| {
			let has_changes = shared
				.state
				.borrow()
				.result
				.as_ref()
				.is_some_and(|result| result.changed_words > 0);
			if !has_changes {
				set_status(
					&status_label,
					"Run a check first. There are no changes to explain.",
					true,
				);
				return;
			}
			open_explain_dialog(&parent, &shared);
		});
	}
	// Word guide.
	{
		let parent = window.clone();
		let shared = shared.clone();
		let input = input.clone();
		guide_button.connect_clicked(move |_| {
			open_word_guide_dialog(&parent, &shared, &input);
		});
	}
	// Settings.
	{
		let parent = window.clone();
		let shared = shared.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let status_label = status_label.clone();
		settings_button.connect_clicked(move |_| {
			open_settings(&parent, &shared, &modes_box, &model_label, &status_label);
		});
	}
	// Ctrl+Enter runs a check.
	{
		let controller = gtk::EventControllerKey::new();
		let check_button = check_button.clone();
		controller.connect_key_pressed(move |_, keyval, _, state| {
			if keyval == gtk::gdk::Key::Return
				&& (state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
					|| state.contains(gtk::gdk::ModifierType::META_MASK))
			{
				if check_button.is_sensitive() {
					check_button.emit_clicked();
				}
				glib::Propagation::Stop
			} else {
				glib::Propagation::Proceed
			}
		});
		window.add_controller(controller);
	}
	// Cancel work on close and remember the window rectangle for the next launch.
	{
		let shared = shared.clone();
		window.connect_close_request(move |_| {
			if let Some(cancel) = shared.state.borrow_mut().cancel.take() {
				cancel.store(true, Ordering::Relaxed);
			}
			if let Some(geometry) = crate::window_state::current_geometry(std::process::id(), "Iris") {
				let mut state = shared.state.borrow_mut();
				state.settings.window_geometry = Some(geometry);
				if let Err(error) = state.settings.save() {
					eprintln!("iris-gtk: cannot save window geometry: {error}");
				}
			}
			glib::Propagation::Proceed
		});
	}

	// Test hooks, matching the upstream IRIS_* test seams: prefill the editor and optionally
	// start a check at launch.
	if let Ok(prefill) = std::env::var("IRIS_GTK_PREFILL") {
		input.buffer().set_text(&prefill);
	}
	if std::env::var("IRIS_GTK_AUTOCHECK").is_ok() {
		let shared = shared.clone();
		let input = input.clone();
		let result_label = result_label.clone();
		let status_label = status_label.clone();
		let spinner = spinner.clone();
		let check_button = check_button.clone();
		let retry_button = retry_button.clone();
		let copy_button = copy_button.clone();
		let use_button = use_button.clone();
		let tx = tx.clone();
		glib::timeout_add_local_once(Duration::from_millis(250), move || {
			start_check(
				&shared,
				&input,
				&result_label,
				&status_label,
				&spinner,
				&check_button,
				&retry_button,
				&copy_button,
				&use_button,
				&tx,
				false,
			);
		});
	}

	window.present();
	if let Some(saved) = shared.state.borrow().settings.window_geometry {
		crate::window_state::schedule_restore(saved);
	}
}
