//! GTK4 interface for Iris on Fedora Linux.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{
	Align, Application, ApplicationWindow, Box as GtkBox, Button, Entry, HeaderBar, Label, MenuButton, Orientation,
	Popover, ScrolledWindow, Spinner, TextView, ToggleButton, Window, WrapMode, gio, glib,
};

use crate::checker::{self, CheckResult};
use crate::clipboard;
use crate::diff::Seg;
use crate::fix_guard::VerdictKind;
use crate::learn::{self, AppliedEdit};
use crate::ollama::{OllamaClient, OllamaModel, TlsPaths};
use crate::prompts::Mode;
use crate::settings::{self, Settings};
use crate::tones;
use crate::tray::{self, TrayAction};
use crate::updates::{self, UpdateStatus};

const CSS: &str = include_str!("style.css");

thread_local! {
	/// The main application window. A second activation (for example `iris --open`) presents it.
	static MAIN_WINDOW: RefCell<Option<ApplicationWindow>> = const { RefCell::new(None) };
	static MAIN_REFS: RefCell<Option<MainRefs>> = const { RefCell::new(None) };
	static TRAY: RefCell<Option<tray::Tray>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct MainRefs {
	shared: Rc<Shared>,
	modes_box: GtkBox,
	model_label: Label,
}

fn apply_starting_mode_for_active_app() {
	let active_app = crate::window_state::active_app_id();
	MAIN_REFS.with(|slot| {
		if let Some(refs) = slot.borrow().as_ref() {
			let mode_id = {
				let mut state = refs.shared.state.borrow_mut();
				state.mode = tones::starting_mode(&state.settings, active_app.as_deref());
				state.mode.id.clone()
			};
			populate_modes(&refs.modes_box, &refs.shared, &mode_id);
			refresh_model_label(&refs.shared, &refs.model_label);
		}
	});
}

pub(crate) struct State {
	pub(crate) settings: Settings,
	pub(crate) models: Vec<OllamaModel>,
	pub(crate) mode: Mode,
	pub(crate) result: Option<CheckResult>,
	pub(crate) last_applied: Option<AppliedEdit>,
	pub(crate) keep_offered: Option<String>,
	pub(crate) selection: Option<(usize, usize)>,
	pub(crate) suppress_learn: bool,
	pub(crate) last_activity: Instant,
	pub(crate) loaded_model: Option<String>,
	pub(crate) generation: u64,
	pub(crate) cancel: Option<Arc<AtomicBool>>,
	pub(crate) busy: bool,
	pub(crate) retry: bool,
}

pub(crate) struct Shared {
	pub(crate) state: RefCell<State>,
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
	Notice {
		text: String,
		error: bool,
	},
}

fn escape_markup(s: &str) -> String {
	glib::markup_escape_text(s).to_string()
}

fn diff_markup(segments: &[Seg]) -> String {
	fn kind(seg: &Seg) -> u8 {
		match seg {
			Seg::Same(_) => 0,
			Seg::Removed(_) => 1,
			Seg::Added(_) => 2,
		}
	}
	fn text(seg: &Seg) -> &str {
		match seg {
			Seg::Same(s) | Seg::Removed(s) | Seg::Added(s) => s,
		}
	}
	let mut out = String::new();
	let mut previous_kind: Option<u8> = None;
	let mut previous_whitespace = true;
	for seg in segments {
		let kind = kind(seg);
		let raw = text(seg);
		let starts_whitespace = raw.chars().next().is_some_and(char::is_whitespace);
		let starts_closing_punctuation = raw.chars().next().is_some_and(|c| ".,!?;:)]}".contains(c));
		if previous_kind.is_some_and(|previous| previous != kind)
			&& !raw.is_empty()
			&& !previous_whitespace
			&& !starts_whitespace
			&& !starts_closing_punctuation
		{
			// Pango spans have no horizontal margin; an explicit separator gives strikethrough,
			// normal, and added runs room to breathe.
			out.push(' ');
		}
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
		previous_kind = Some(kind);
		previous_whitespace = raw.chars().last().is_some_and(char::is_whitespace);
	}
	out
}

fn selected_char_range(text: &str, start: i32, end: i32) -> Option<String> {
	if start < 0 || end <= start {
		return None;
	}
	let chars: Vec<char> = text.chars().collect();
	let start = start as usize;
	let end = (end as usize).min(chars.len());
	if start >= end {
		return None;
	}
	let selected: String = chars[start..end].iter().collect();
	let trimmed = selected.trim();
	if trimmed.is_empty() {
		None
	} else {
		Some(trimmed.to_string())
	}
}

fn result_selection(label: &Label) -> Option<String> {
	let (start, end) = label.selection_bounds()?;
	let text = label.text();
	selected_char_range(text.as_str(), start, end)
}

fn input_selection(input: &TextView) -> Option<String> {
	let buffer = input.buffer();
	let (start, end) = buffer.selection_bounds()?;
	let selected = buffer.text(&start, &end, false).trim().to_string();
	if selected.is_empty() { None } else { Some(selected) }
}

fn text_of(view: &TextView) -> String {
	let buffer = view.buffer();
	buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
}

pub(crate) fn model_names(models: &[OllamaModel]) -> Vec<String> {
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

pub(crate) fn set_status(status: &Label, text: &str, error: bool) {
	status.remove_css_class("error");
	status.remove_css_class("muted");
	if error {
		status.add_css_class("error");
	} else {
		status.add_css_class("muted");
	}
	status.set_text(text);
}

pub(crate) fn populate_modes(modes_box: &GtkBox, shared: &Rc<Shared>, current_id: &str) {
	while let Some(child) = modes_box.first_child() {
		modes_box.remove(&child);
	}
	let settings = shared.state.borrow().settings.clone();
	let modes = tones::panel_modes(&settings);
	let active_index = modes.iter().position(|mode| mode.id == current_id).unwrap_or(0);
	if let Some(mode) = modes.get(active_index) {
		shared.state.borrow_mut().mode = mode.clone();
	}
	let mut first: Option<ToggleButton> = None;
	for (index, mode) in modes.into_iter().enumerate() {
		let button = ToggleButton::with_label(&mode.label);
		button.add_css_class("mode-button");
		if let Some(first_button) = &first {
			button.set_group(Some(first_button));
		} else {
			first = Some(button.clone());
		}
		if index == active_index {
			button.set_active(true);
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
	let (text, selection_range) = {
		let buffer = input.buffer();
		if let Some((start, end)) = buffer.selection_bounds() {
			let selected = buffer.text(&start, &end, false).to_string();
			if selected.trim().is_empty() {
				(text_of(input), None)
			} else {
				(selected, Some((start.offset() as usize, end.offset() as usize)))
			}
		} else {
			(text_of(input), None)
		}
	};
	if text.trim().is_empty() {
		set_status(status_label, "Type or paste some text first.", true);
		return;
	}
	if let Ok(fixed) = std::env::var("IRIS_UI_TEST_FIX") {
		let mode = shared.state.borrow().mode.clone();
		let generation = {
			let mut state = shared.state.borrow_mut();
			if let Some(cancel) = state.cancel.take() {
				cancel.store(true, Ordering::Relaxed);
			}
			state.cancel = None;
			state.generation += 1;
			state.busy = true;
			state.retry = retry;
			state.result = None;
			state.selection = selection_range;
			state.last_activity = Instant::now();
			state.loaded_model = Some("ui-test-model".into());
			state.generation
		};
		spinner.start();
		spinner.set_visible(true);
		check_button.set_sensitive(false);
		retry_button.set_sensitive(false);
		copy_button.set_sensitive(false);
		use_button.set_sensitive(false);
		set_status(status_label, "Running UI test check...", false);
		result_label.set_markup(&format!("<span foreground=\"#7a6d62\">Waiting for Ollama…</span>"));
		let result = checker::result_with_fixed_text(&text, &fixed, &mode);
		let tx_done = tx.clone();
		glib::timeout_add_local_once(Duration::from_millis(60), move || {
			let _ = tx_done.send(UiEvent::Done {
				generation,
				result: Ok(result),
			});
		});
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
		state.selection = selection_range;
		state.last_activity = Instant::now();
		state.loaded_model = Some(model.clone());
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
		let client = OllamaClient::configured(&url, &model, &settings_clone);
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
		UiEvent::Notice { text, error } => {
			set_status(status_label, &text, error);
		}
		UiEvent::Done { generation, result } => {
			if shared.state.borrow().generation != generation {
				return;
			}
			{
				let mut state = shared.state.borrow_mut();
				state.busy = false;
				state.cancel = None;
				state.last_activity = Instant::now();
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

pub(crate) fn refresh_model_label(shared: &Rc<Shared>, model_label: &Label) {
	model_label.set_text(&model_summary(shared));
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
	Ok((
		OllamaClient::configured(&settings.ollama_url, &model, &settings),
		settings,
	))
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

fn open_explain_dialog(parent: &ApplicationWindow, shared: &Rc<Shared>, result_label: &Label, input: &TextView) {
	let Some(result) = shared.state.borrow().result.clone() else {
		return;
	};
	if result.changed_words == 0 {
		return;
	}
	let Ok((client, settings)) = dialog_settings_client(shared) else {
		return;
	};
	let focus = result_selection(result_label).or_else(|| input_selection(input));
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
			let outcome = checker::explain_changes_in_context(
				&client,
				&settings,
				&result.original,
				&result.text,
				&changes,
				focus.as_deref(),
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

fn open_word_guide_dialog(parent: &ApplicationWindow, shared: &Rc<Shared>, input: &TextView, result_label: &Label) {
	let initial = result_selection(result_label).or_else(|| input_selection(input));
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

fn char_range(text: &str, start: usize, end: usize) -> Option<String> {
	let chars: Vec<char> = text.chars().collect();
	if start > end || end > chars.len() {
		return None;
	}
	Some(chars[start..end].iter().collect())
}

fn replace_char_range(text: &str, start: usize, end: usize, replacement: &str) -> String {
	let mut chars: Vec<char> = text.chars().collect();
	let start = start.min(chars.len());
	let end = end.min(chars.len()).max(start);
	let replacement: Vec<char> = replacement.chars().collect();
	chars.splice(start..end, replacement);
	chars.into_iter().collect()
}

fn open_about_dialog(parent: &ApplicationWindow) {
	let window = dialog_window(parent, "About Iris", 560, 460);
	let root = GtkBox::new(Orientation::Vertical, 12);
	root.set_margin_top(18);
	root.set_margin_bottom(16);
	root.set_margin_start(20);
	root.set_margin_end(20);
	let body = dialog_label();
	body.set_text(&format!(
		"Iris {}\n\nA Fedora Linux front end for Iris by Abhishek (imaxisXD/iris), using GTK4 and a local Ollama model.\n\nFix your grammar, keep your voice, and change tone without sending text to a cloud service.\n\nUpstream Iris is MIT licensed. New work in this fork is licensed under the Reciprocal Public License 1.5.\n\nCode: https://github.com/imaxisXD/iris\nFork: https://github.com/bevry-vibes/iris",
		env!("CARGO_PKG_VERSION")
	));
	let scroll = ScrolledWindow::builder()
		.min_content_height(260)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&body)
		.build();
	scroll.add_css_class("result-card");
	root.append(&scroll);
	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_halign(Align::End);
	let close = Button::with_label("Close");
	footer.append(&close);
	root.append(&footer);
	window.set_child(Some(&root));
	{
		let window = window.clone();
		close.connect_clicked(move |_| window.close());
	}
	window.present();
}

fn spawn_quick_fix(tx: &Sender<UiEvent>, status_label: &Label) {
	set_status(status_label, "Running Quick Fix on the clipboard...", false);
	let tx = tx.clone();
	std::thread::spawn(move || match crate::run_quick_fix() {
		Ok(outcome) => {
			clipboard::notify("Iris", &outcome.message);
			let _ = tx.send(UiEvent::Notice {
				text: outcome.message,
				error: false,
			});
		}
		Err(error) => {
			clipboard::notify("Iris Quick Fix", &error);
			let _ = tx.send(UiEvent::Notice {
				text: error,
				error: true,
			});
		}
	});
}

fn update_available_message(latest: &str, url: &str, has_asset: bool) -> String {
	if has_asset {
		format!("Iris {latest} is available. Open Settings › Updates to install it.")
	} else if url.is_empty() {
		format!("Iris {latest} is available.")
	} else {
		format!("Iris {latest} is available: {url}")
	}
}

fn spawn_update_check(tx: &Sender<UiEvent>, status_label: &Label) {
	set_status(status_label, "Checking GitHub releases...", false);
	let tx = tx.clone();
	std::thread::spawn(move || {
		let (text, error) = match updates::check_for_update(env!("CARGO_PKG_VERSION")) {
			Ok(UpdateStatus::UpToDate { latest, .. }) => (format!("You have the latest version ({latest})."), false),
			Ok(UpdateStatus::Available { latest, url, asset, .. }) => {
				(update_available_message(&latest, &url, asset.is_some()), false)
			}
			Err(error) => (error, true),
		};
		let _ = tx.send(UiEvent::Notice { text, error });
	});
}

fn free_model_memory(shared: &Rc<Shared>, tx: &Sender<UiEvent>) {
	let target = {
		let mut state = shared.state.borrow_mut();
		let model = state
			.settings
			.resolved_model(&model_names(&state.models))
			.or_else(|| state.loaded_model.clone())
			.unwrap_or_default();
		if model.is_empty() {
			None
		} else {
			state.loaded_model = None;
			Some((
				settings::normalize_url(&state.settings.ollama_url),
				model,
				TlsPaths::from_settings(&state.settings),
			))
		}
	};
	let Some((url, model, tls)) = target else {
		let _ = tx.send(UiEvent::Notice {
			text: "No model is selected.".into(),
			error: true,
		});
		return;
	};
	let tx = tx.clone();
	std::thread::spawn(move || {
		let client = OllamaClient::new(&url, &model).with_tls(tls);
		let (text, error) = match client.unload_model() {
			Ok(()) => (format!("Freed {model} from memory."), false),
			Err(error) => (format!("Could not free model memory: {error}"), true),
		};
		let _ = tx.send(UiEvent::Notice { text, error });
	});
}

pub fn build_ui(app: &Application) {
	if let Some(existing) = MAIN_WINDOW.with(|slot| slot.borrow().clone()) {
		apply_starting_mode_for_active_app();
		existing.present();
		return;
	}
	if let Some(settings) = gtk::Settings::default() {
		settings.set_gtk_interface_color_scheme(gtk::InterfaceColorScheme::Light);
	}
	let provider = gtk::CssProvider::new();
	provider.load_from_string(CSS);
	if let Some(display) = gtk::gdk::Display::default() {
		gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
	}

	let settings = Settings::load();
	let client = OllamaClient::configured(&settings.ollama_url, "", &settings);
	let (models, model_error) = match client.list_models() {
		Ok(models) => (models, None),
		Err(error) => (Vec::new(), Some(error.to_string())),
	};
	let active_app = crate::window_state::active_app_id();
	let initial_mode = tones::starting_mode(&settings, active_app.as_deref());
	let shared = Rc::new(Shared {
		state: RefCell::new(State {
			settings,
			models,
			mode: initial_mode.clone(),
			result: None,
			last_applied: None,
			keep_offered: None,
			selection: None,
			suppress_learn: false,
			last_activity: Instant::now(),
			loaded_model: None,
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
	MAIN_WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));

	let header = HeaderBar::new();
	let header_title = Label::new(Some("Iris"));
	header_title.add_css_class("header-title");
	header.set_title_widget(Some(&header_title));
	let settings_button = Button::with_label("Settings");
	settings_button.add_css_class("flat");
	header.pack_end(&settings_button);
	let menu_button = MenuButton::new();
	menu_button.set_label("Menu");
	menu_button.add_css_class("flat");
	let menu_popover = Popover::new();
	menu_button.set_popover(Some(&menu_popover));
	header.pack_end(&menu_button);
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
	let mode_id = shared.state.borrow().mode.id.clone();
	populate_modes(&modes_box, &shared, &mode_id);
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
	MAIN_REFS.with(|slot| {
		*slot.borrow_mut() = Some(MainRefs {
			shared: shared.clone(),
			modes_box: modes_box.clone(),
			model_label: model_label.clone(),
		});
	});

	refresh_model_label(&shared, &model_label);
	if let Some(error) = model_error {
		set_status(&status_label, &error, true);
	}

	let (tx, rx): (Sender<UiEvent>, Receiver<UiEvent>) = mpsc::channel();
	let rx = Rc::new(RefCell::new(rx));

	// Header menu: the actions from the upstream menu-bar slip.
	{
		let menu_box = GtkBox::new(Orientation::Vertical, 4);
		menu_box.set_margin_top(8);
		menu_box.set_margin_bottom(8);
		menu_box.set_margin_start(8);
		menu_box.set_margin_end(8);
		let item = |label: &str| {
			let button = Button::with_label(label);
			button.add_css_class("flat");
			button.set_halign(Align::Fill);
			button
		};
		let check_item = item("Check text");
		{
			let check_button = check_button.clone();
			let popover = menu_popover.clone();
			check_item.connect_clicked(move |_| {
				popover.popdown();
				check_button.emit_clicked();
			});
		}
		let quick_item = item("Quick Fix");
		{
			let popover = menu_popover.clone();
			let status = status_label.clone();
			let tx = tx.clone();
			quick_item.connect_clicked(move |_| {
				popover.popdown();
				spawn_quick_fix(&tx, &status);
			});
		}
		let memory_item = item("Free model memory");
		{
			let popover = menu_popover.clone();
			let shared = shared.clone();
			let tx = tx.clone();
			memory_item.connect_clicked(move |_| {
				popover.popdown();
				free_model_memory(&shared, &tx);
			});
		}
		let setup_item = item("Setup...");
		{
			let popover = menu_popover.clone();
			let window = window.clone();
			let shared = shared.clone();
			let modes_box = modes_box.clone();
			let model_label = model_label.clone();
			let status = status_label.clone();
			setup_item.connect_clicked(move |_| {
				popover.popdown();
				crate::setup_ui::open_setup(&window, &shared, &modes_box, &model_label, &status);
			});
		}
		let settings_item = item("Settings");
		{
			let popover = menu_popover.clone();
			let settings_button = settings_button.clone();
			settings_item.connect_clicked(move |_| {
				popover.popdown();
				settings_button.emit_clicked();
			});
		}
		let update_item = item("Check for updates...");
		{
			let popover = menu_popover.clone();
			let status = status_label.clone();
			let tx = tx.clone();
			update_item.connect_clicked(move |_| {
				popover.popdown();
				spawn_update_check(&tx, &status);
			});
		}
		let about_item = item("About Iris");
		{
			let popover = menu_popover.clone();
			let window = window.clone();
			about_item.connect_clicked(move |_| {
				popover.popdown();
				open_about_dialog(&window);
			});
		}
		let quit_item = item("Quit Iris");
		{
			let popover = menu_popover.clone();
			let app = app.clone();
			quit_item.connect_clicked(move |_| {
				popover.popdown();
				app.quit();
			});
		}
		menu_box.append(&check_item);
		menu_box.append(&quick_item);
		menu_box.append(&memory_item);
		menu_box.append(&gtk::Separator::new(Orientation::Horizontal));
		menu_box.append(&setup_item);
		menu_box.append(&settings_item);
		menu_box.append(&update_item);
		menu_box.append(&about_item);
		menu_box.append(&gtk::Separator::new(Orientation::Horizontal));
		menu_box.append(&quit_item);
		menu_popover.set_child(Some(&menu_box));
	}

	// StatusNotifierItem tray menu when a tray host is available.
	if std::env::var("IRIS_NO_TRAY").is_err() {
		let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
		match tray::Tray::start(tray_tx) {
			Ok(tray) => TRAY.with(|slot| *slot.borrow_mut() = Some(tray)),
			Err(error) => eprintln!("iris: tray unavailable: {error}"),
		}
		let tray_rx = Rc::new(RefCell::new(tray_rx));
		let window = window.clone();
		let shared = shared.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let status_label = status_label.clone();
		let check_button = check_button.clone();
		let settings_button = settings_button.clone();
		let app = app.clone();
		let tx = tx.clone();
		glib::timeout_add_local(Duration::from_millis(100), move || {
			let Ok(receiver) = tray_rx.try_borrow() else {
				return glib::ControlFlow::Continue;
			};
			while let Ok(action) = receiver.try_recv() {
				match action {
					TrayAction::Show => window.present(),
					TrayAction::Check => check_button.emit_clicked(),
					TrayAction::QuickFix => spawn_quick_fix(&tx, &status_label),
					TrayAction::FreeMemory => free_model_memory(&shared, &tx),
					TrayAction::Setup => {
						crate::setup_ui::open_setup(&window, &shared, &modes_box, &model_label, &status_label)
					}
					TrayAction::Settings => settings_button.emit_clicked(),
					TrayAction::Updates => spawn_update_check(&tx, &status_label),
					TrayAction::Quit => app.quit(),
				}
			}
			glib::ControlFlow::Continue
		});
	}

	// Free the model after the configured idle time.
	{
		let shared = shared.clone();
		let tx = tx.clone();
		glib::timeout_add_local(Duration::from_secs(30), move || {
			let target = {
				let mut state = shared.state.borrow_mut();
				let minutes = state.settings.idle_minutes;
				if state.busy || minutes == 0 {
					None
				} else if state.last_activity.elapsed() >= Duration::from_secs(minutes as u64 * 60) {
					let url = settings::normalize_url(&state.settings.ollama_url);
					let tls = TlsPaths::from_settings(&state.settings);
					state.loaded_model.take().map(|model| (url, model, tls))
				} else {
					None
				}
			};
			if let Some((url, model, tls)) = target {
				let tx = tx.clone();
				std::thread::spawn(move || {
					let client = OllamaClient::new(&url, &model).with_tls(tls);
					let (text, error) = match client.unload_model() {
						Ok(()) => (format!("Freed {model} from memory after idle."), false),
						Err(error) => (format!("Could not free model memory: {error}"), true),
					};
					let _ = tx.send(UiEvent::Notice { text, error });
				});
			}
			glib::ControlFlow::Continue
		});
	}

	// Optional update check at launch.
	if shared.state.borrow().settings.auto_check_updates {
		let tx = tx.clone();
		std::thread::spawn(move || {
			if let Ok(UpdateStatus::Available { latest, url, asset, .. }) =
				updates::check_for_update(env!("CARGO_PKG_VERSION"))
			{
				let text = update_available_message(&latest, &url, asset.is_some());
				let _ = tx.send(UiEvent::Notice {
					text: text.clone(),
					error: false,
				});
				clipboard::notify("Iris update", &text);
			}
		});
	}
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
			let selection = shared.state.borrow().selection;
			if let Some(result) = result {
				let candidates = learn::candidates(&result.segments);
				{
					let mut state = shared.state.borrow_mut();
					state.keep_offered = None;
					state.suppress_learn = true;
					state.last_applied = Some(AppliedEdit {
						result: result.text.clone(),
						candidates,
					});
				}
				let current = text_of(&input);
				let applied_selection = selection.and_then(|(start, end)| {
					if char_range(&current, start, end).as_deref() == Some(result.original.as_str()) {
						Some((start, end))
					} else {
						None
					}
				});
				if let Some((start, end)) = applied_selection {
					let updated = replace_char_range(&current, start, end, &result.text);
					input.buffer().set_text(&updated);
					let start_iter = input.buffer().iter_at_offset(start as i32);
					let end_iter = input
						.buffer()
						.iter_at_offset((start + result.text.chars().count()) as i32);
					input.buffer().select_range(&start_iter, &end_iter);
				} else {
					input.buffer().set_text(&result.text);
				}
				shared.state.borrow_mut().suppress_learn = false;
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
				if state.suppress_learn || state.keep_offered.is_some() {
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
						eprintln!("iris: cannot save glossary: {error}");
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
				state.selection = None;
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
	// Explain changes, focusing on a selection in the result when there is one.
	{
		let parent = window.clone();
		let shared = shared.clone();
		let status_label = status_label.clone();
		let result_label = result_label.clone();
		let input = input.clone();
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
			open_explain_dialog(&parent, &shared, &result_label, &input);
		});
	}
	// Word guide, preferring a word selected in the result.
	{
		let parent = window.clone();
		let shared = shared.clone();
		let input = input.clone();
		let result_label = result_label.clone();
		guide_button.connect_clicked(move |_| {
			open_word_guide_dialog(&parent, &shared, &input, &result_label);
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
			crate::settings_ui::open_settings(&parent, &shared, &modes_box, &model_label, &status_label);
		});
	}
	if std::env::var("IRIS_OPEN_SETTINGS").is_ok() {
		let settings_button = settings_button.clone();
		glib::timeout_add_local_once(Duration::from_millis(200), move || {
			settings_button.emit_clicked();
		});
	}
	// Ctrl+Enter runs a check; Ctrl+R tries again.
	{
		let controller = gtk::EventControllerKey::new();
		let check_button = check_button.clone();
		let retry_button = retry_button.clone();
		controller.connect_key_pressed(move |_, keyval, _, state| {
			let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
				|| state.contains(gtk::gdk::ModifierType::META_MASK);
			if ctrl && keyval == gtk::gdk::Key::Return {
				if check_button.is_sensitive() {
					check_button.emit_clicked();
				}
				glib::Propagation::Stop
			} else if ctrl && keyval.to_lower() == gtk::gdk::Key::r {
				if retry_button.is_sensitive() {
					retry_button.emit_clicked();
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
			MAIN_WINDOW.with(|slot| *slot.borrow_mut() = None);
			if let Some(cancel) = shared.state.borrow_mut().cancel.take() {
				cancel.store(true, Ordering::Relaxed);
			}
			if let Some(geometry) = crate::window_state::current_geometry(std::process::id(), "Iris") {
				let mut state = shared.state.borrow_mut();
				state.settings.window_geometry = Some(geometry);
				if let Err(error) = state.settings.save() {
					eprintln!("iris: cannot save window geometry: {error}");
				}
			}
			glib::Propagation::Proceed
		});
	}

	// Test hooks, matching the upstream IRIS_* test seams: prefill the editor and optionally
	// start a check at launch.
	if let Ok(prefill) = std::env::var("IRIS_PREFILL") {
		input.buffer().set_text(&prefill);
	}
	if std::env::var("IRIS_AUTOCHECK").is_ok() {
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
	let needs_setup = !shared.state.borrow().settings.onboarded;
	let force_setup = std::env::var("IRIS_OPEN_SETUP").is_ok();
	if force_setup || (needs_setup && std::env::var("IRIS_SKIP_SETUP").is_err()) {
		let window = window.clone();
		let shared = shared.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let status_label = status_label.clone();
		glib::timeout_add_local_once(Duration::from_millis(250), move || {
			crate::setup_ui::open_setup(&window, &shared, &modes_box, &model_label, &status_label);
		});
	}
	// Automated UI smoke tests can exit cleanly after the requested delay.
	if let Ok(value) = std::env::var("IRIS_EXIT_AFTER_MS")
		&& let Ok(delay) = value.trim().parse::<u64>()
	{
		let app = app.clone();
		glib::timeout_add_local_once(Duration::from_millis(delay), move || {
			println!("iris: UI smoke test finished");
			app.quit();
		});
	}
	// Automated UI interaction test: click Check, wait for the result, click Use, verify editor.
	// IRIS_UI_TEST_HOLD keeps the window open after the assertion for screenshots.
	if std::env::var_os("IRIS_UI_TEST_FLOW").is_some() {
		let app_check = app.clone();
		let check_button = check_button.clone();
		glib::timeout_add_local_once(Duration::from_millis(120), move || {
			check_button.emit_clicked();
		});
		let app_use = app.clone();
		let use_button_click = use_button.clone();
		glib::timeout_add_local_once(Duration::from_millis(500), move || {
			if !use_button_click.is_sensitive() {
				eprintln!("iris: UI interaction test FAILED: Use stayed disabled");
				app_use.quit();
				return;
			}
			use_button_click.emit_clicked();
		});
		let expected = std::env::var("IRIS_UI_TEST_FIX").unwrap_or_default();
		let hold = std::env::var_os("IRIS_UI_TEST_HOLD").is_some();
		let app_done = app.clone();
		let input = input.clone();
		glib::timeout_add_local_once(Duration::from_millis(800), move || {
			let actual = text_of(&input);
			if actual.trim() == expected.trim() {
				println!("iris: UI interaction test passed: check -> use -> {actual}");
				if !hold {
					app_done.quit();
				}
			} else {
				eprintln!("iris: UI interaction test FAILED: expected {expected:?}, got {actual:?}");
				app_done.quit();
			}
		});
		let _ = app_check;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn replaces_selected_character_range() {
		let text = "hey team, i has a error";
		assert_eq!(char_range(text, 10, 19).unwrap(), "i has a e");
		assert_eq!(replace_char_range(text, 10, 19, "I have an"), "hey team, I have anrror");
		assert_eq!(replace_char_range("héllo wörld", 1, 6, "i"), "hiwörld");
		assert_eq!(char_range(text, 5, 2), None);
		assert_eq!(replace_char_range(text, 50, 60, "!"), format!("{text}!"));
	}

	#[test]
	fn reads_character_selections_for_word_guide_and_explain() {
		assert_eq!(selected_char_range("héllo wörld", 1, 6).as_deref(), Some("éllo"));
		assert_eq!(selected_char_range("  word  ", 0, 8).as_deref(), Some("word"));
		assert_eq!(selected_char_range("word", 3, 3), None);
		assert_eq!(selected_char_range("word", -1, 2), None);
		assert_eq!(selected_char_range("word", 1, 99).as_deref(), Some("ord"));
	}

	#[test]
	fn diff_markup_puts_margins_between_styles() {
		let markup = diff_markup(&[
			Seg::Same("hey".into()),
			Seg::Removed("i".into()),
			Seg::Added("I".into()),
			Seg::Same(" team".into()),
		]);
		assert_eq!(
			markup,
			"hey <span strikethrough=\"true\" foreground=\"#a8324a\">i</span> <span weight=\"bold\" foreground=\"#8a1c4a\" background=\"#ffd9e6\">I</span> team"
		);
		let no_double = diff_markup(&[
			Seg::Removed("has".into()),
			Seg::Same(" ".into()),
			Seg::Added("have".into()),
		]);
		assert!(!no_double.contains("</span>  <span"));
		assert!(no_double.starts_with("<span strikethrough"));
		assert_eq!(
			diff_markup(&[Seg::Removed("word".into()), Seg::Added(",".into())]),
			"<span strikethrough=\"true\" foreground=\"#a8324a\">word</span><span weight=\"bold\" foreground=\"#8a1c4a\" background=\"#ffd9e6\">,</span>"
		);
	}
}
