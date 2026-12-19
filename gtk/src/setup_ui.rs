//! First-run setup wizard: welcome, Ollama connection and model, and a practice check.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{
	ApplicationWindow, Box as GtkBox, Button, DropDown, Entry, HeaderBar, Label, Orientation, ScrolledWindow, Spinner,
	Stack, Window, glib,
};

use crate::app::{self, Shared, set_status};
use crate::checker;
use crate::ollama::{OllamaClient, OllamaModel, TlsPaths};
use crate::prompts::Mode;
use crate::settings;

enum PracticeEvent {
	Partial(String),
	Done(Result<String, String>),
}

enum SetupPullEvent {
	Progress(String),
	Done(Result<(), String>),
}

fn heading(text: &str) -> Label {
	let label = Label::new(Some(text));
	label.add_css_class("section-title");
	label.set_xalign(0.0);
	label
}

fn hint(text: &str) -> Label {
	let label = Label::new(Some(text));
	label.add_css_class("muted");
	label.set_xalign(0.0);
	label.set_wrap(true);
	label
}

fn page_box() -> GtkBox {
	let page = GtkBox::new(Orientation::Vertical, 12);
	page.set_margin_top(20);
	page.set_margin_bottom(20);
	page.set_margin_start(22);
	page.set_margin_end(22);
	page
}

pub fn open_setup(
	parent: &ApplicationWindow,
	shared: &Rc<Shared>,
	modes_box: &GtkBox,
	model_label: &Label,
	main_status: &Label,
) {
	let window = Window::builder()
		.title("Set up Iris")
		.transient_for(parent)
		.default_width(640)
		.default_height(560)
		.build();
	window.add_css_class("iris-settings");
	let header = HeaderBar::new();
	header.set_title_widget(Some(&Label::new(Some("Set up Iris"))));
	window.set_titlebar(Some(&header));

	let working = Rc::new(RefCell::new(shared.state.borrow().settings.clone()));
	let models_cache = Rc::new(RefCell::new(shared.state.borrow().models.clone()));

	let outer = GtkBox::new(Orientation::Vertical, 0);
	let stack = Stack::new();
	stack.set_vexpand(true);
	stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);

	// Step 1: welcome.
	let welcome = page_box();
	welcome.append(&heading("Welcome to Iris"));
	welcome.append(&hint(
		"Iris fixes grammar and changes tone with a local model. Your text goes only to the Ollama server on this computer.",
	));
	welcome.append(&hint(
		"This setup checks that Ollama is running, chooses a model, and tries one practice sentence.",
	));
	welcome.append(&hint("You can change these choices later in Settings."));
	welcome.append(&heading("Let Iris read and replace text"));
	let flatpak = crate::updates::is_flatpak();
	let a11y_status = hint(if flatpak {
		"Accessibility is controlled by the host desktop in Flatpak. Turn it on in GNOME Settings or with host Iris."
	} else if crate::accessibility::accessibility_enabled() {
		"Accessibility is on. Quick Fix can read and replace the focused text box directly."
	} else {
		"Turn on accessibility to let Quick Fix read and replace the text box you are in. Without it, Quick Fix uses the clipboard."
	});
	let a11y_button = Button::with_label("Enable accessibility");
	if flatpak || crate::accessibility::accessibility_enabled() {
		a11y_button.set_sensitive(false);
	}
	let a11y_row = GtkBox::new(Orientation::Horizontal, 8);
	a11y_row.append(&a11y_button);
	welcome.append(&a11y_row);
	welcome.append(&a11y_status);
	{
		let a11y_status = a11y_status.clone();
		let a11y_button_click = a11y_button.clone();
		a11y_button.connect_clicked(move |_| match crate::accessibility::enable_accessibility() {
			Ok(()) => {
				let on = crate::accessibility::accessibility_enabled();
				a11y_status.set_text(if on {
					"Accessibility is on. Quick Fix can read and replace the focused text box directly."
				} else {
					"Accessibility was enabled; restart the app you want Iris to read if it still does not expose its text box."
				});
				a11y_button_click.set_sensitive(false);
			}
			Err(error) => set_status(&a11y_status, &error, true),
		});
	}
	stack.add_named(&welcome, Some("welcome"));

	// Step 2: Ollama connection and model.
	let connection = page_box();
	connection.append(&heading("Connect Ollama"));
	let url_label = Label::new(Some("Ollama server URL"));
	url_label.set_xalign(0.0);
	url_label.add_css_class("field-label");
	connection.append(&url_label);
	let url_entry = Entry::new();
	url_entry.set_text(&working.borrow().ollama_url);
	url_entry.set_hexpand(true);
	connection.append(&url_entry);
	let ca_entry = Entry::new();
	ca_entry.set_text(&working.borrow().ollama_ca_cert);
	ca_entry.set_placeholder_text(Some("Optional CA certificate PEM file"));
	connection.append(&ca_entry);
	let client_cert_entry = Entry::new();
	client_cert_entry.set_text(&working.borrow().ollama_client_cert);
	client_cert_entry.set_placeholder_text(Some("Optional client certificate chain PEM file"));
	connection.append(&client_cert_entry);
	let client_key_entry = Entry::new();
	client_key_entry.set_text(&working.borrow().ollama_client_key);
	client_key_entry.set_placeholder_text(Some("Optional client private key PEM file"));
	connection.append(&client_key_entry);
	connection.append(&hint(
		"TLS files are optional. Set a CA certificate for private/self-signed HTTPS, or both client certificate and key for mTLS.",
	));
	let model_row = GtkBox::new(Orientation::Horizontal, 8);
	let cached: Vec<OllamaModel> = models_cache.borrow().clone();
	let names: Vec<String> = cached.iter().map(|model| model.name.clone()).collect();
	let mut labels: Vec<String> = names.clone();
	if labels.is_empty() {
		labels.push("No models loaded".into());
	}
	let refs: Vec<&str> = labels.iter().map(|label| label.as_str()).collect();
	let model_dropdown = DropDown::from_strings(&refs);
	model_dropdown.set_hexpand(true);
	if !names.is_empty() {
		let selected = working.borrow().model.clone();
		let index = names
			.iter()
			.position(|name| name == &selected)
			.or_else(|| crate::settings::preferred_model_index(&names))
			.unwrap_or(0) as u32;
		model_dropdown.set_selected(index);
	}
	let refresh = Button::with_label("Check Ollama");
	model_row.append(&model_dropdown);
	model_row.append(&refresh);
	let model_label_text = Label::new(Some("Model"));
	model_label_text.set_xalign(0.0);
	model_label_text.add_css_class("field-label");
	connection.append(&model_label_text);
	connection.append(&model_row);
	let connection_status = Label::new(None);
	connection_status.set_xalign(0.0);
	connection_status.set_wrap(true);
	connection_status.add_css_class("muted");
	connection.append(&connection_status);
	connection.append(&hint(
		"If the list is empty, install a model in a terminal, for example: ollama pull nemotron-3-nano:4b (or a faster qwen3:1.7b)",
	));
	{
		let shared = shared.clone();
		let working = working.clone();
		let models_cache = models_cache.clone();
		let url_entry = url_entry.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let connection_status = connection_status.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		refresh.connect_clicked(move |_| {
			{
				let mut settings = working.borrow_mut();
				settings.ollama_ca_cert = ca_entry.text().trim().to_string();
				settings.ollama_client_cert = client_cert_entry.text().trim().to_string();
				settings.ollama_client_key = client_key_entry.text().trim().to_string();
			}
			let url = settings::normalize_url(&url_entry.text());
			let client = OllamaClient::new(&url, "");
			let version = client.version().ok();
			let message = crate::settings_ui::refresh_models_into(
				&shared,
				&url_entry,
				&models_cache,
				&model_dropdown,
				&connection_status,
				&working,
			);
			if let Some(version) = version
				&& message.starts_with("Connected")
			{
				set_status(&connection_status, &format!("Ollama {version}: {message}"), false);
			}
		});
	}
	let pull_row = GtkBox::new(Orientation::Horizontal, 8);
	let pull_entry = Entry::new();
	pull_entry.set_placeholder_text(Some("Download a model, for example: nemotron-3-nano:4b"));
	pull_entry.set_hexpand(true);
	let pull_button = Button::with_label("Download");
	let pull_spinner = Spinner::new();
	pull_spinner.set_visible(false);
	pull_row.append(&pull_entry);
	pull_row.append(&pull_button);
	pull_row.append(&pull_spinner);
	connection.append(&pull_row);
	let pull_status = Label::new(None);
	pull_status.set_xalign(0.0);
	pull_status.set_wrap(true);
	pull_status.add_css_class("muted");
	connection.append(&pull_status);
	{
		let shared = shared.clone();
		let working = working.clone();
		let models_cache = models_cache.clone();
		let url_entry = url_entry.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let connection_status = connection_status.clone();
		let pull_entry = pull_entry.clone();
		let pull_button = pull_button.clone();
		let pull_spinner = pull_spinner.clone();
		let pull_status = pull_status.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		pull_button.clone().connect_clicked(move |_| {
			let name = pull_entry.text().trim().to_string();
			if name.is_empty() {
				set_status(
					&pull_status,
					"Enter a model name, for example nemotron-3-nano:4b.",
					true,
				);
				return;
			}
			let url = settings::normalize_url(&url_entry.text());
			let tls = TlsPaths {
				ca_cert: ca_entry.text().trim().to_string(),
				client_cert: client_cert_entry.text().trim().to_string(),
				client_key: client_key_entry.text().trim().to_string(),
			};
			let (tx, rx) = mpsc::channel::<SetupPullEvent>();
			pull_button.set_sensitive(false);
			pull_spinner.start();
			pull_spinner.set_visible(true);
			set_status(&pull_status, &format!("Downloading {name}..."), false);
			let tx_progress = tx.clone();
			let tx_done = tx.clone();
			let model_name = name.clone();
			std::thread::spawn(move || {
				let client = OllamaClient::new(&url, "").with_tls(tls);
				let outcome = client
					.pull_model(&model_name, None, move |status| {
						let _ = tx_progress.send(SetupPullEvent::Progress(status.to_string()));
					})
					.map_err(|error| error.to_string());
				let _ = tx_done.send(SetupPullEvent::Done(outcome));
			});
			let rx = Rc::new(RefCell::new(rx));
			let shared = shared.clone();
			let working = working.clone();
			let models_cache = models_cache.clone();
			let url_entry = url_entry.clone();
			let model_dropdown = model_dropdown.clone();
			let connection_status = connection_status.clone();
			let pull_button = pull_button.clone();
			let pull_spinner = pull_spinner.clone();
			let pull_status = pull_status.clone();
			glib::timeout_add_local(Duration::from_millis(100), move || {
				let Ok(receiver) = rx.try_borrow() else {
					return glib::ControlFlow::Continue;
				};
				let mut finished = false;
				while let Ok(event) = receiver.try_recv() {
					match event {
						SetupPullEvent::Progress(status) => {
							set_status(&pull_status, &format!("Downloading {name}: {status}"), false);
						}
						SetupPullEvent::Done(outcome) => {
							finished = true;
							pull_spinner.stop();
							pull_spinner.set_visible(false);
							pull_button.set_sensitive(true);
							match outcome {
								Ok(()) => {
									working.borrow_mut().model = name.clone();
									let message = crate::settings_ui::refresh_models_into(
										&shared,
										&url_entry,
										&models_cache,
										&model_dropdown,
										&connection_status,
										&working,
									);
									set_status(&pull_status, &format!("Downloaded {name}. {message}"), false);
								}
								Err(error) => set_status(&pull_status, &error, true),
							}
						}
					}
				}
				if finished {
					glib::ControlFlow::Break
				} else {
					glib::ControlFlow::Continue
				}
			});
		});
	}
	stack.add_named(&connection, Some("connection"));

	// Step 3: practice.
	let practice = page_box();
	practice.append(&heading("Try a sentence"));
	practice.append(&hint(
		"This example has a few small mistakes. Press Try it to see Iris fix them.",
	));
	let sample = Label::new(Some("lets meet tommorow at 3"));
	sample.add_css_class("field-box");
	sample.set_xalign(0.0);
	sample.set_wrap(true);
	sample.set_margin_top(10);
	sample.set_margin_bottom(10);
	sample.set_margin_start(12);
	sample.set_margin_end(12);
	practice.append(&sample);
	let practice_row = GtkBox::new(Orientation::Horizontal, 8);
	let try_button = Button::with_label("Try it");
	try_button.add_css_class("suggested-action");
	let spinner = Spinner::new();
	spinner.set_visible(false);
	let practice_status = Label::new(None);
	practice_status.set_xalign(0.0);
	practice_status.set_hexpand(true);
	practice_status.set_wrap(true);
	practice_status.add_css_class("muted");
	practice_row.append(&try_button);
	practice_row.append(&spinner);
	practice_row.append(&practice_status);
	practice.append(&practice_row);
	let result_label = Label::new(Some("The fixed sentence will appear here."));
	result_label.set_wrap(true);
	result_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
	result_label.set_xalign(0.0);
	result_label.set_selectable(true);
	result_label.set_margin_top(12);
	result_label.set_margin_bottom(12);
	result_label.set_margin_start(14);
	result_label.set_margin_end(14);
	let result_scroll = ScrolledWindow::builder()
		.min_content_height(120)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&result_label)
		.build();
	result_scroll.add_css_class("result-card");
	practice.append(&result_scroll);
	stack.add_named(&practice, Some("practice"));

	{
		let working = working.clone();
		let models_cache = models_cache.clone();
		let url_entry = url_entry.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let action_try = try_button.clone();
		let spinner = spinner.clone();
		let practice_status = practice_status.clone();
		let result_label = result_label.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		action_try.clone().connect_clicked(move |_| {
			let url = settings::normalize_url(&url_entry.text());
			let index = model_dropdown.selected() as usize;
			let model = models_cache
				.borrow()
				.get(index)
				.map(|model| model.name.clone())
				.or_else(|| {
					let selected = working.borrow().model.clone();
					if selected.is_empty() { None } else { Some(selected) }
				})
				.unwrap_or_default();
			if model.is_empty() {
				set_status(&practice_status, "Choose an Ollama model first.", true);
				return;
			}
			let mut settings = working.borrow().clone();
			settings.ollama_url = url.clone();
			settings.ollama_ca_cert = ca_entry.text().trim().to_string();
			settings.ollama_client_cert = client_cert_entry.text().trim().to_string();
			settings.ollama_client_key = client_key_entry.text().trim().to_string();
			settings.model = model.clone();
			let client = OllamaClient::configured(&url, &model, &settings);
			let (tx, rx) = mpsc::channel::<PracticeEvent>();
			action_try.set_sensitive(false);
			spinner.start();
			spinner.set_visible(true);
			set_status(&practice_status, &format!("Checking with {model}..."), false);
			let tx_partial = tx.clone();
			let tx_done = tx.clone();
			std::thread::spawn(move || {
				let outcome = checker::check_text(
					&client,
					&settings,
					"lets meet tommorow at 3",
					&Mode::fix(),
					false,
					None,
					move |partial| {
						let _ = tx_partial.send(PracticeEvent::Partial(partial.to_string()));
					},
				)
				.map(|result| result.text)
				.map_err(|error| error.to_string());
				let _ = tx_done.send(PracticeEvent::Done(outcome));
			});
			let rx = Rc::new(RefCell::new(rx));
			let done_try = action_try.clone();
			let spinner = spinner.clone();
			let practice_status = practice_status.clone();
			let result_label = result_label.clone();
			glib::timeout_add_local(Duration::from_millis(50), move || {
				let Ok(receiver) = rx.try_borrow() else {
					return glib::ControlFlow::Continue;
				};
				let mut finished = false;
				while let Ok(event) = receiver.try_recv() {
					match event {
						PracticeEvent::Partial(text) => {
							result_label.set_text(&text);
						}
						PracticeEvent::Done(outcome) => {
							finished = true;
							spinner.stop();
							spinner.set_visible(false);
							done_try.set_sensitive(true);
							match outcome {
								Ok(text) => {
									result_label.set_text(&text);
									set_status(&practice_status, "Iris is ready.", false);
								}
								Err(error) => set_status(&practice_status, &error, true),
							}
						}
					}
				}
				if finished {
					glib::ControlFlow::Break
				} else {
					glib::ControlFlow::Continue
				}
			});
		});
	}

	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_margin_top(10);
	footer.set_margin_bottom(14);
	footer.set_margin_start(20);
	footer.set_margin_end(20);
	let skip = Button::with_label("Skip for now");
	let back = Button::with_label("Back");
	back.set_sensitive(false);
	let next = Button::with_label("Next");
	next.add_css_class("suggested-action");
	let spacer = Label::new(None);
	spacer.set_hexpand(true);
	footer.append(&skip);
	footer.append(&spacer);
	footer.append(&back);
	footer.append(&next);

	outer.append(&stack);
	outer.append(&footer);
	window.set_child(Some(&outer));

	let step = Rc::new(RefCell::new(0usize));
	let finish = {
		let window = window.clone();
		let working = working.clone();
		let shared = shared.clone();
		let models_cache = models_cache.clone();
		let url_entry = url_entry.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		let model_dropdown = model_dropdown.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let main_status = main_status.clone();
		Rc::new(move |save_changes: bool| {
			if save_changes {
				let mut updated = working.borrow().clone();
				updated.ollama_url = settings::normalize_url(&url_entry.text());
				updated.ollama_ca_cert = ca_entry.text().trim().to_string();
				updated.ollama_client_cert = client_cert_entry.text().trim().to_string();
				updated.ollama_client_key = client_key_entry.text().trim().to_string();
				let index = model_dropdown.selected() as usize;
				if let Some(model) = models_cache.borrow().get(index) {
					updated.model = model.name.clone();
				}
				updated.onboarded = true;
				if let Err(error) = updated.save() {
					set_status(&main_status, &error, true);
					return;
				}
				{
					let mut state = shared.state.borrow_mut();
					state.settings = updated;
					let shown: Vec<String> = crate::tones::panel_modes(&state.settings)
						.into_iter()
						.map(|mode| mode.id)
						.collect();
					if !shown.contains(&state.mode.id) {
						state.mode = crate::tones::starting_mode(&state.settings, None);
					}
				}
				let mode_id = shared.state.borrow().mode.id.clone();
				app::populate_modes(&modes_box, &shared, &mode_id);
				app::refresh_model_label(&shared, &model_label);
				app::set_status(&main_status, "Setup complete.", false);
			} else {
				let mut updated = working.borrow().clone();
				updated.onboarded = true;
				let _ = updated.save();
				shared.state.borrow_mut().settings.onboarded = true;
			}
			window.close();
		})
	};
	{
		let finish = finish.clone();
		skip.connect_clicked(move |_| finish(false));
	}
	{
		let stack = stack.clone();
		let step = step.clone();
		let back_action = back.clone();
		let next_action = next.clone();
		back.connect_clicked(move |_| {
			let mut current = step.borrow_mut();
			if *current > 0 {
				*current -= 1;
				stack.set_visible_child_name(["welcome", "connection", "practice"][*current]);
				back_action.set_sensitive(*current > 0);
				next_action.set_label(if *current == 2 { "Finish" } else { "Next" });
			}
		});
	}
	{
		let stack = stack.clone();
		let step = step.clone();
		let back_action = back.clone();
		let next_action = next.clone();
		let finish = finish.clone();
		let refresh_action = refresh.clone();
		next.connect_clicked(move |_| {
			let mut current = step.borrow_mut();
			if *current < 2 {
				if *current == 0 {
					refresh_action.emit_clicked();
				}
				*current += 1;
				stack.set_visible_child_name(["welcome", "connection", "practice"][*current]);
				back_action.set_sensitive(true);
				next_action.set_label(if *current == 2 { "Finish" } else { "Next" });
			} else {
				drop(current);
				finish(true);
			}
		});
	}

	window.present();
}
