//! Settings pages: General, Tones, Words, Apps, Shortcuts, Model & memory, Updates, Privacy, and About.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{
	Align, ApplicationWindow, Box as GtkBox, Button, CheckButton, DropDown, Entry, HeaderBar, Label, ListBox,
	Orientation, ScrolledWindow, SpinButton, Spinner, Stack, TextView, Window, WrapMode, glib,
};

use crate::accessibility;
use crate::app::{Shared, populate_modes, refresh_model_label, set_status};
use crate::ollama::{OllamaClient, OllamaModel, TlsPaths};
use crate::settings::{self, Settings};
use crate::shortcuts;
use crate::tones;
use crate::updates::{self, UpdateAsset, UpdateStatus};

type Updater = Box<dyn Fn(&mut Settings) -> Result<(), String>>;

enum AsyncEvent {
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
	page.add_css_class("settings-page");
	page.set_margin_top(18);
	page.set_margin_bottom(18);
	page.set_margin_start(20);
	page.set_margin_end(20);
	page
}

fn scroll_page(page: &GtkBox) -> ScrolledWindow {
	let scroll = ScrolledWindow::builder()
		.vexpand(true)
		.hexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(page)
		.build();
	scroll.add_css_class("settings-page");
	scroll
}

fn field(label_text: &str, widget: &impl IsA<gtk::Widget>) -> GtkBox {
	let row = GtkBox::new(Orientation::Vertical, 4);
	let label = Label::new(Some(label_text));
	label.set_xalign(0.0);
	label.add_css_class("field-label");
	row.append(&label);
	row.append(widget);
	row
}

fn hint_entry(placeholder: &str, text: &str) -> Entry {
	let entry = Entry::new();
	entry.set_placeholder_text(Some(placeholder));
	entry.set_text(text);
	entry.set_hexpand(true);
	entry
}

fn ellipsis_label(text: &str) -> Label {
	let label = Label::new(Some(text));
	label.set_xalign(0.0);
	label.set_hexpand(true);
	label.set_ellipsize(gtk::pango::EllipsizeMode::End);
	label.set_tooltip_text(Some(text));
	label
}

fn general_page(working: &Rc<RefCell<Settings>>, updaters: &Rc<RefCell<Vec<Updater>>>) -> GtkBox {
	let page = page_box();
	page.append(&heading("General"));
	let snapshot = working.borrow().clone();

	let modes = tones::option_modes(&snapshot);
	let labels: Vec<&str> = modes.iter().map(|mode| mode.label.as_str()).collect();
	let mode_ids: Vec<String> = modes.iter().map(|mode| mode.id.clone()).collect();
	let default_mode = DropDown::from_strings(&labels);
	let selected = modes
		.iter()
		.position(|mode| mode.id == snapshot.default_mode)
		.unwrap_or(0) as u32;
	default_mode.set_selected(selected);
	page.append(&field("Starting tone", &default_mode));
	page.append(&hint("The panel opens on this tone. Fix is always available."));
	{
		let default_mode = default_mode.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			let index = default_mode.selected() as usize;
			if let Some(id) = mode_ids.get(index) {
				tones::set_default_mode(settings, id);
			}
			Ok(())
		}));
	}

	let show_changes = CheckButton::with_label("Show changes as a marked-up diff");
	show_changes.set_active(snapshot.show_changes);
	page.append(&show_changes);
	{
		let show_changes = show_changes.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.show_changes = show_changes.is_active();
			Ok(())
		}));
	}

	let idle_row = GtkBox::new(Orientation::Horizontal, 12);
	let idle_label = Label::new(Some("Free model memory after idle (minutes, 0 = never)"));
	idle_label.set_xalign(0.0);
	idle_label.set_hexpand(true);
	idle_label.add_css_class("field-label");
	let idle = SpinButton::with_range(0.0, 240.0, 5.0);
	idle.set_value(snapshot.idle_minutes as f64);
	idle_row.append(&idle_label);
	idle_row.append(&idle);
	page.append(&idle_row);
	{
		let idle = idle.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.idle_minutes = idle.value_as_int().max(0) as u32;
			Ok(())
		}));
	}

	let launch = CheckButton::with_label("Start Iris at login");
	launch.set_active(snapshot.load_at_launch);
	page.append(&launch);
	{
		let launch = launch.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.set_autostart(launch.is_active())?;
			Ok(())
		}));
	}

	let auto_updates = CheckButton::with_label("Check GitHub for updates on launch");
	auto_updates.set_active(snapshot.auto_check_updates);
	page.append(&auto_updates);
	{
		let auto_updates = auto_updates.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.auto_check_updates = auto_updates.is_active();
			Ok(())
		}));
	}
	page.append(&hint(
		"Checks call only the configured local Ollama server, except an explicit update check.",
	));
	page
}

fn rebuild_tones_list(working: &Rc<RefCell<Settings>>, list_box: &GtkBox) {
	while let Some(child) = list_box.first_child() {
		list_box.remove(&child);
	}
	let snapshot = working.borrow().clone();
	let modes = tones::all_tones(&snapshot);
	for (index, mode) in modes.iter().enumerate() {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let label = Label::new(Some(&mode.label));
		label.set_xalign(0.0);
		label.set_width_chars(14);
		let instruction = ellipsis_label(&mode.instruction);
		let up = Button::with_label("Up");
		up.set_sensitive(index > 0);
		{
			let working = working.clone();
			let list_box = list_box.clone();
			let id = mode.id.clone();
			up.connect_clicked(move |_| {
				tones::move_tone(&mut working.borrow_mut(), &id, -1);
				rebuild_tones_list(&working, &list_box);
			});
		}
		let down = Button::with_label("Down");
		down.set_sensitive(index + 1 < modes.len());
		{
			let working = working.clone();
			let list_box = list_box.clone();
			let id = mode.id.clone();
			down.connect_clicked(move |_| {
				tones::move_tone(&mut working.borrow_mut(), &id, 1);
				rebuild_tones_list(&working, &list_box);
			});
		}
		let shown = CheckButton::with_label("Show");
		shown.set_active(!tones::is_hidden(&snapshot, &mode.id));
		{
			let working = working.clone();
			let list_box = list_box.clone();
			let id = mode.id.clone();
			shown.connect_toggled(move |button| {
				tones::set_hidden(&mut working.borrow_mut(), &id, !button.is_active());
				rebuild_tones_list(&working, &list_box);
			});
		}
		row.append(&label);
		row.append(&instruction);
		row.append(&up);
		row.append(&down);
		row.append(&shown);
		if mode.id.starts_with("custom-") {
			let remove = Button::with_label("Remove");
			let working = working.clone();
			let list_box = list_box.clone();
			let id = mode.id.clone();
			remove.connect_clicked(move |_| {
				working.borrow_mut().remove_custom_tone(&id);
				rebuild_tones_list(&working, &list_box);
			});
			row.append(&remove);
		}
		list_box.append(&row);
	}
}

fn rebuild_style_rules(working: &Rc<RefCell<Settings>>, list_box: &GtkBox) {
	while let Some(child) = list_box.first_child() {
		list_box.remove(&child);
	}
	let rules = working.borrow().style_rules.clone();
	if rules.is_empty() {
		list_box.append(&hint("No style rules yet."));
		return;
	}
	for rule in rules {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let label = ellipsis_label(&rule);
		let remove = Button::with_label("Remove");
		let handle = list_box.clone();
		let working = working.clone();
		let gone = rule.clone();
		remove.connect_clicked(move |_| {
			working.borrow_mut().style_rules.retain(|item| item != &gone);
			rebuild_style_rules(&working, &handle);
		});
		row.append(&label);
		row.append(&remove);
		list_box.append(&row);
	}
}

fn tones_page(working: &Rc<RefCell<Settings>>) -> GtkBox {
	let page = page_box();
	let message = Label::new(None);
	page.append(&heading("Tones"));
	page.append(&hint("Move tones, hide them from the mode bar, or add your own."));
	let list_box = GtkBox::new(Orientation::Vertical, 6);
	rebuild_tones_list(working, &list_box);
	page.append(&list_box);

	page.append(&heading("Add a tone"));
	let add_row = GtkBox::new(Orientation::Horizontal, 8);
	let name_entry = hint_entry("Tone name", "");
	name_entry.set_width_chars(14);
	let instruction_entry = hint_entry("How should it sound?", "");
	let add_button = Button::with_label("Add tone");
	add_button.add_css_class("suggested-action");
	add_row.append(&name_entry);
	add_row.append(&instruction_entry);
	add_row.append(&add_button);
	page.append(&add_row);
	page.append(&message);
	{
		let working = working.clone();
		let list_box = list_box.clone();
		let message = message.clone();
		add_button.connect_clicked(move |_| {
			let label = name_entry.text().to_string();
			let instruction = instruction_entry.text().to_string();
			if label.trim().is_empty() || instruction.trim().is_empty() {
				set_status(&message, "Enter a tone name and its instruction.", true);
				return;
			}
			if working.borrow_mut().add_custom_tone(&label, &instruction) {
				name_entry.set_text("");
				instruction_entry.set_text("");
				set_status(&message, "Tone added.", false);
				rebuild_tones_list(&working, &list_box);
			} else {
				set_status(&message, "That tone name is blank or already used.", true);
			}
		});
	}

	page.append(&heading("Your style"));
	page.append(&hint("Rules that apply to every tone, in your own words."));
	let rules_box = GtkBox::new(Orientation::Vertical, 6);
	rebuild_style_rules(working, &rules_box);
	page.append(&rules_box);
	let rule_row = GtkBox::new(Orientation::Horizontal, 8);
	let rule_entry = hint_entry("For example: never use exclamation marks", "");
	let rule_add = Button::with_label("Add rule");
	rule_row.append(&rule_entry);
	rule_row.append(&rule_add);
	page.append(&rule_row);
	{
		let working = working.clone();
		let rules_box = rules_box.clone();
		let message = message.clone();
		rule_add.connect_clicked(move |_| {
			let rule = rule_entry.text().trim().to_string();
			if rule.is_empty() {
				set_status(&message, "Enter a style rule.", true);
				return;
			}
			let mut state = working.borrow_mut();
			if state.style_rules.iter().any(|existing| existing == &rule) {
				set_status(&message, "That rule is already on your list.", true);
				return;
			}
			state.style_rules.push(rule);
			drop(state);
			rule_entry.set_text("");
			set_status(&message, "Style rule added.", false);
			rebuild_style_rules(&working, &rules_box);
		});
	}
	page
}

fn rebuild_words_list(working: &Rc<RefCell<Settings>>, list_box: &GtkBox) {
	while let Some(child) = list_box.first_child() {
		list_box.remove(&child);
	}
	let words = working.borrow().glossary.clone();
	if words.is_empty() {
		list_box.append(&hint("No words yet. Add names Iris should never touch."));
		return;
	}
	for word in words {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let label = ellipsis_label(&word);
		let remove = Button::with_label("Remove");
		let handle = list_box.clone();
		let working = working.clone();
		let gone = word.clone();
		remove.connect_clicked(move |_| {
			working.borrow_mut().glossary.retain(|item| item != &gone);
			rebuild_words_list(&working, &handle);
		});
		row.append(&label);
		row.append(&remove);
		list_box.append(&row);
	}
}

fn words_page(working: &Rc<RefCell<Settings>>) -> GtkBox {
	let page = page_box();
	let message = Label::new(None);
	page.append(&heading("Never change"));
	page.append(&hint(
		"Iris keeps these exactly as written: product names, SKUs, and people's names.",
	));
	let list_box = GtkBox::new(Orientation::Vertical, 6);
	rebuild_words_list(working, &list_box);
	page.append(&list_box);
	let add_row = GtkBox::new(Orientation::Horizontal, 8);
	let entry = hint_entry("Add a word or phrase", "");
	let add_button = Button::with_label("Add");
	add_button.add_css_class("suggested-action");
	add_row.append(&entry);
	add_row.append(&add_button);
	page.append(&add_row);
	page.append(&message);
	{
		let working = working.clone();
		let list_box = list_box.clone();
		let message = message.clone();
		add_button.connect_clicked(move |_| {
			let word = entry.text().trim().to_string();
			if word.is_empty() {
				set_status(&message, "Enter a word or phrase.", true);
				return;
			}
			let mut state = working.borrow_mut();
			if state.glossary.iter().any(|existing| existing == &word) {
				set_status(&message, "Already on your list.", true);
				return;
			}
			state.glossary.push(word);
			drop(state);
			entry.set_text("");
			set_status(&message, "Word added.", false);
			rebuild_words_list(&working, &list_box);
		});
	}
	page.append(&heading("Always protected"));
	page.append(&hint(
		"@mentions, #channels, :emoji:, links, email addresses, and `code` are never changed.",
	));
	page
}

fn rebuild_excluded(working: &Rc<RefCell<Settings>>, list_box: &GtkBox) {
	while let Some(child) = list_box.first_child() {
		list_box.remove(&child);
	}
	let apps = working.borrow().excluded_apps.clone();
	if apps.is_empty() {
		list_box.append(&hint("Iris runs everywhere. Add an app to turn Iris off there."));
		return;
	}
	for app in apps {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let label = ellipsis_label(&format!("{} ({})", app.name, app.id));
		let remove = Button::with_label("Remove");
		let handle = list_box.clone();
		let working = working.clone();
		let id = app.id.clone();
		remove.connect_clicked(move |_| {
			working.borrow_mut().excluded_apps.retain(|item| item.id != id);
			rebuild_excluded(&working, &handle);
		});
		row.append(&label);
		row.append(&remove);
		list_box.append(&row);
	}
}

fn rebuild_app_modes(working: &Rc<RefCell<Settings>>, list_box: &GtkBox) {
	while let Some(child) = list_box.first_child() {
		list_box.remove(&child);
	}
	let snapshot = working.borrow().clone();
	if snapshot.app_modes.is_empty() {
		list_box.append(&hint("Every app opens in the same tone."));
		return;
	}
	let modes = tones::option_modes(&snapshot);
	let mode_labels: Vec<String> = modes.iter().map(|mode| mode.label.clone()).collect();
	let mode_ids: Vec<String> = modes.iter().map(|mode| mode.id.clone()).collect();
	for (app, tone) in snapshot.app_modes.iter() {
		let row = GtkBox::new(Orientation::Horizontal, 8);
		let label = ellipsis_label(app);
		let refs: Vec<&str> = mode_labels.iter().map(|label| label.as_str()).collect();
		let dropdown = DropDown::from_strings(&refs);
		let index = mode_ids.iter().position(|id| id == tone).unwrap_or(0) as u32;
		dropdown.set_selected(index);
		{
			let working = working.clone();
			let app = app.clone();
			let ids = mode_ids.clone();
			dropdown.connect_selected_notify(move |dropdown| {
				if let Some(id) = ids.get(dropdown.selected() as usize) {
					working.borrow_mut().app_modes.insert(app.clone(), id.clone());
				}
			});
		}
		let remove = Button::with_label("Remove");
		{
			let working = working.clone();
			let list_box = list_box.clone();
			let app = app.clone();
			remove.connect_clicked(move |_| {
				working.borrow_mut().app_modes.remove(&app);
				rebuild_app_modes(&working, &list_box);
			});
		}
		row.append(&label);
		row.append(&dropdown);
		row.append(&remove);
		list_box.append(&row);
	}
}

fn apps_page(working: &Rc<RefCell<Settings>>) -> GtkBox {
	let page = page_box();
	let message = Label::new(None);
	page.append(&heading("Turned off in"));
	page.append(&hint(
		"Iris will not read or replace text in these apps. Password managers are on the list from the start.",
	));
	let excluded_box = GtkBox::new(Orientation::Vertical, 6);
	rebuild_excluded(working, &excluded_box);
	page.append(&excluded_box);
	let add_excluded = GtkBox::new(Orientation::Horizontal, 8);
	let id_entry = hint_entry("App ID or window class", "");
	id_entry.set_width_chars(18);
	let name_entry = hint_entry("Display name", "");
	let add_excluded_button = Button::with_label("Add app");
	add_excluded.append(&id_entry);
	add_excluded.append(&name_entry);
	add_excluded.append(&add_excluded_button);
	page.append(&add_excluded);
	{
		let working = working.clone();
		let excluded_box = excluded_box.clone();
		let message = message.clone();
		add_excluded_button.connect_clicked(move |_| {
			let id = id_entry.text().trim().to_string();
			if id.is_empty() {
				set_status(&message, "Enter an app ID or window class.", true);
				return;
			}
			let name = {
				let name = name_entry.text().trim().to_string();
				if name.is_empty() { id.clone() } else { name }
			};
			let mut state = working.borrow_mut();
			if state.excluded_apps.iter().any(|app| app.id.eq_ignore_ascii_case(&id)) {
				set_status(&message, "That app is already on the list.", true);
				return;
			}
			state.excluded_apps.push(settings::AppRef { id, name });
			drop(state);
			id_entry.set_text("");
			name_entry.set_text("");
			set_status(&message, "App added.", false);
			rebuild_excluded(&working, &excluded_box);
		});
	}

	page.append(&heading("Start in a tone"));
	page.append(&hint(
		"Give an app its own starting tone, such as Professional in Mail.",
	));
	let modes_box = GtkBox::new(Orientation::Vertical, 6);
	rebuild_app_modes(working, &modes_box);
	page.append(&modes_box);
	let add_mode_row = GtkBox::new(Orientation::Horizontal, 8);
	let app_entry = hint_entry("App ID or window class", "");
	let snapshot = working.borrow().clone();
	let modes = tones::option_modes(&snapshot);
	let labels: Vec<&str> = modes.iter().map(|mode| mode.label.as_str()).collect();
	let tone_ids: Vec<String> = modes.iter().map(|mode| mode.id.clone()).collect();
	let tone_dropdown = DropDown::from_strings(&labels);
	let add_tone_button = Button::with_label("Add app tone");
	add_mode_row.append(&app_entry);
	add_mode_row.append(&tone_dropdown);
	add_mode_row.append(&add_tone_button);
	page.append(&add_mode_row);
	page.append(&message);
	{
		let working = working.clone();
		let modes_box = modes_box.clone();
		let message = message.clone();
		add_tone_button.connect_clicked(move |_| {
			let app = app_entry.text().trim().to_string();
			if app.is_empty() {
				set_status(&message, "Enter an app ID or window class.", true);
				return;
			}
			let index = tone_dropdown.selected() as usize;
			let tone = tone_ids.get(index).cloned().unwrap_or_else(|| "fix".into());
			let mut state = working.borrow_mut();
			if state.app_modes.contains_key(&app) {
				set_status(&message, "That app already has a tone.", true);
				return;
			}
			state.app_modes.insert(app, tone);
			drop(state);
			app_entry.set_text("");
			set_status(&message, "App tone added.", false);
			rebuild_app_modes(&working, &modes_box);
		});
	}
	page
}

fn shortcuts_page(working: &Rc<RefCell<Settings>>, updaters: &Rc<RefCell<Vec<Updater>>>) -> GtkBox {
	let page = page_box();
	let snapshot = working.borrow().clone();
	page.append(&heading("Shortcuts"));
	page.append(&hint(
		"Open Iris uses Ctrl, Alt, Shift, or Super plus one key, for example Ctrl+Alt+G. Quick Fix defaults to TapCtrl: tap Ctrl twice. You can also enter a key combination.",
	));
	let open_entry = hint_entry("Ctrl+Alt+G", &snapshot.open_shortcut);
	page.append(&field("Open Iris", &open_entry));
	let quick_entry = hint_entry("TapCtrl", &snapshot.quick_fix_shortcut);
	page.append(&field("Quick Fix", &quick_entry));
	let status = Label::new(None);
	status.set_xalign(0.0);
	status.set_wrap(true);
	let install = Button::with_label("Install GNOME shortcuts");
	let install_row = GtkBox::new(Orientation::Horizontal, 8);
	install_row.append(&install);
	page.append(&install_row);
	page.append(&status);
	page.append(&hint(
		"Install GNOME shortcuts writes the Iris Quick Fix GNOME Shell extension (tap Ctrl twice and focused-app detection on Wayland) and registers the custom shortcuts for iris --open and iris --quick-fix.",
	));
	page.append(&hint("Inside Iris, Ctrl+Enter checks the text."));
	page.append(&heading("Accessibility"));
	let flatpak = updates::is_flatpak();
	let a11y_status = hint(if flatpak {
		"Accessibility is controlled by the host desktop in Flatpak. Turn it on in GNOME Settings or with host Iris."
	} else if accessibility::accessibility_enabled() {
		"Accessibility is on. Quick Fix can read and replace the focused text box directly."
	} else {
		"Accessibility is off. Quick Fix uses the clipboard unless accessibility is on."
	});
	let a11y_button = Button::with_label("Enable accessibility");
	if flatpak {
		a11y_button.set_sensitive(false);
	}
	let a11y_row = GtkBox::new(Orientation::Horizontal, 8);
	a11y_row.append(&a11y_button);
	page.append(&a11y_row);
	page.append(&a11y_status);
	{
		let open_entry = open_entry.clone();
		let quick_entry = quick_entry.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			let open = shortcuts::Trigger::parse(&open_entry.text(), false)?;
			let quick = shortcuts::Trigger::parse(&quick_entry.text(), true)?;
			if open.canonical() == quick.canonical() {
				return Err("The Open and Quick Fix shortcuts must differ.".into());
			}
			settings.open_shortcut = open.canonical();
			settings.quick_fix_shortcut = quick.canonical();
			Ok(())
		}));
	}
	{
		let working = working.clone();
		let open_entry = open_entry.clone();
		let quick_entry = quick_entry.clone();
		let status = status.clone();
		install.connect_clicked(move |_| {
			let open = match shortcuts::Trigger::parse(&open_entry.text(), false) {
				Ok(trigger) => trigger,
				Err(error) => {
					set_status(&status, &error, true);
					return;
				}
			};
			let quick = match shortcuts::Trigger::parse(&quick_entry.text(), true) {
				Ok(trigger) => trigger,
				Err(error) => {
					set_status(&status, &error, true);
					return;
				}
			};
			let mut candidate = working.borrow().clone();
			candidate.open_shortcut = open.canonical();
			candidate.quick_fix_shortcut = quick.canonical();
			match shortcuts::install_gnome_shortcuts(&candidate) {
				Ok(message) => set_status(&status, &message, false),
				Err(error) => set_status(&status, &error, true),
			}
		});
	}
	{
		let a11y_status = a11y_status.clone();
		let a11y_button_click = a11y_button.clone();
		a11y_button.connect_clicked(move |_| match accessibility::enable_accessibility() {
			Ok(()) => {
				let on = accessibility::accessibility_enabled();
				a11y_status.set_text(if on {
					"Accessibility is on. Quick Fix can read and replace the focused text box directly."
				} else {
					"Accessibility was enabled; restart the target app if it still does not expose its text box."
				});
				a11y_button_click.set_sensitive(false);
			}
			Err(error) => set_status(&a11y_status, &error, true),
		});
	}
	if !flatpak && accessibility::accessibility_enabled() {
		a11y_button.set_sensitive(false);
	}
	page
}

pub(crate) fn set_model_dropdown(dropdown: &DropDown, models: &[OllamaModel], selected: &str) {
	if models.is_empty() {
		dropdown.set_model(Some(&gtk::StringList::new(&["No models loaded"])));
		return;
	}
	let names: Vec<String> = models.iter().map(|model| model.name.clone()).collect();
	let refs: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
	dropdown.set_model(Some(&gtk::StringList::new(&refs)));
	let index = names
		.iter()
		.position(|name| name == selected)
		.or_else(|| crate::settings::preferred_model_index(&names))
		.unwrap_or(0) as u32;
	dropdown.set_selected(index);
}

pub(crate) fn refresh_models_into(
	shared: &Rc<Shared>,
	url_entry: &Entry,
	models_cache: &Rc<RefCell<Vec<OllamaModel>>>,
	dropdown: &DropDown,
	connection_label: &Label,
	working: &Rc<RefCell<Settings>>,
) -> String {
	let url = settings::normalize_url(&url_entry.text());
	let tls = TlsPaths::from_settings(&working.borrow());
	let client = OllamaClient::new(&url, "").with_tls(tls);
	match client.list_models() {
		Ok(models) => {
			*models_cache.borrow_mut() = models.clone();
			shared.state.borrow_mut().models = models.clone();
			let selected = working.borrow().model.clone();
			set_model_dropdown(dropdown, &models, &selected);
			connection_label.remove_css_class("error");
			let message = format!("Connected. {} models found.", models.len());
			connection_label.set_text(&message);
			message
		}
		Err(error) => {
			let message = error.to_string();
			connection_label.add_css_class("error");
			connection_label.set_text(&message);
			message
		}
	}
}

fn model_page(shared: &Rc<Shared>, working: &Rc<RefCell<Settings>>, updaters: &Rc<RefCell<Vec<Updater>>>) -> GtkBox {
	let page = page_box();
	let snapshot = working.borrow().clone();
	let models_cache = Rc::new(RefCell::new(shared.state.borrow().models.clone()));
	page.append(&heading("Ollama"));
	let url_label = Label::new(Some("Server URL"));
	url_label.set_xalign(0.0);
	url_label.add_css_class("field-label");
	let url_entry = hint_entry("http://127.0.0.1:11434", &snapshot.ollama_url);
	page.append(&field("Server URL", &url_entry));
	let ca_entry = hint_entry("Optional CA certificate PEM file", &snapshot.ollama_ca_cert);
	page.append(&field("Custom CA certificate", &ca_entry));
	let client_cert_entry = hint_entry(
		"Optional client certificate chain PEM file",
		&snapshot.ollama_client_cert,
	);
	page.append(&field("Client certificate", &client_cert_entry));
	let client_key_entry = hint_entry("Optional client private key PEM file", &snapshot.ollama_client_key);
	page.append(&field("Client private key", &client_key_entry));
	page.append(&hint(
		"For a private CA or self-signed HTTPS Ollama server, set the CA certificate PEM file. For client-certificate (mTLS) authentication, set both the client certificate chain and client private key PEM files. Leave all three blank for public HTTPS and plain HTTP.",
	));
	let model_row = GtkBox::new(Orientation::Horizontal, 8);
	let cached = models_cache.borrow().clone();
	let names: Vec<String> = cached.iter().map(|model| model.name.clone()).collect();
	let mut labels: Vec<String> = names.clone();
	if labels.is_empty() {
		labels.push("No models loaded".into());
	}
	let refs: Vec<&str> = labels.iter().map(|label| label.as_str()).collect();
	let model_dropdown = DropDown::from_strings(&refs);
	model_dropdown.set_hexpand(true);
	if !names.is_empty() {
		let index = names
			.iter()
			.position(|name| name == &snapshot.model)
			.or_else(|| crate::settings::preferred_model_index(&names))
			.unwrap_or(0) as u32;
		model_dropdown.set_selected(index);
	}
	let refresh_button = Button::with_label("Refresh models");
	model_row.append(&model_dropdown);
	model_row.append(&refresh_button);
	page.append(&field("Model", &model_row));
	let connection_label = Label::new(Some(&format!(
		"{} models in the list.",
		shared.state.borrow().models.len()
	)));
	connection_label.set_xalign(0.0);
	connection_label.add_css_class("muted");
	page.append(&connection_label);
	let guidance = hint(
		"For tone rewrites, use a capable instruction model: nemotron-3-nano:4b is recommended for quality, and qwen3:1.7b is a faster lightweight choice. Tiny 0.6B models often miss tone changes or rely on the tidy fallback.",
	);
	page.append(&guidance);
	{
		let shared = shared.clone();
		let url_entry = url_entry.clone();
		let models_cache = models_cache.clone();
		let model_dropdown = model_dropdown.clone();
		let connection_label = connection_label.clone();
		let working = working.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		refresh_button.connect_clicked(move |_| {
			{
				let mut settings = working.borrow_mut();
				settings.ollama_ca_cert = ca_entry.text().trim().to_string();
				settings.ollama_client_cert = client_cert_entry.text().trim().to_string();
				settings.ollama_client_key = client_key_entry.text().trim().to_string();
			}
			refresh_models_into(
				&shared,
				&url_entry,
				&models_cache,
				&model_dropdown,
				&connection_label,
				&working,
			);
		});
	}
	{
		let models_cache = models_cache.clone();
		let model_dropdown = model_dropdown.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			let index = model_dropdown.selected() as usize;
			if let Some(model) = models_cache.borrow().get(index) {
				settings.model = model.name.clone();
			}
			Ok(())
		}));
	}
	{
		let url_entry = url_entry.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.ollama_url = settings::normalize_url(&url_entry.text());
			settings.ollama_ca_cert = ca_entry.text().trim().to_string();
			settings.ollama_client_cert = client_cert_entry.text().trim().to_string();
			settings.ollama_client_key = client_key_entry.text().trim().to_string();
			Ok(())
		}));
	}

	let think = CheckButton::with_label("Disable model thinking (faster replies)");
	think.set_active(snapshot.think == Some(false));
	page.append(&think);
	{
		let think = think.clone();
		updaters.borrow_mut().push(Box::new(move |settings| {
			settings.think = if think.is_active() { Some(false) } else { None };
			Ok(())
		}));
	}

	page.append(&heading("Model memory"));
	let loaded_label = Label::new(Some("Loaded models: not checked."));
	loaded_label.set_xalign(0.0);
	loaded_label.add_css_class("muted");
	page.append(&loaded_label);
	let memory_row = GtkBox::new(Orientation::Horizontal, 8);
	let free_button = Button::with_label("Free model memory");
	let memory_status = Label::new(None);
	memory_status.set_xalign(0.0);
	memory_status.set_hexpand(true);
	memory_status.set_wrap(true);
	memory_row.append(&free_button);
	memory_row.append(&memory_status);
	page.append(&memory_row);
	{
		let url_entry = url_entry.clone();
		let models_cache = models_cache.clone();
		let model_dropdown = model_dropdown.clone();
		let loaded_label = loaded_label.clone();
		let memory_status = memory_status.clone();
		let working = working.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		free_button.connect_clicked(move |_| {
			let url = settings::normalize_url(&url_entry.text());
			let model = {
				let index = model_dropdown.selected() as usize;
				models_cache
					.borrow()
					.get(index)
					.map(|model| model.name.clone())
					.or_else(|| {
						let selected = working.borrow().model.clone();
						if selected.is_empty() { None } else { Some(selected) }
					})
					.unwrap_or_default()
			};
			if model.is_empty() {
				set_status(&memory_status, "Choose a model first.", true);
				return;
			}
			let tls = TlsPaths {
				ca_cert: ca_entry.text().trim().to_string(),
				client_cert: client_cert_entry.text().trim().to_string(),
				client_key: client_key_entry.text().trim().to_string(),
			};
			let client = OllamaClient::new(&url, &model).with_tls(tls);
			match client.unload_model() {
				Ok(()) => {
					loaded_label.set_text("Loaded models: none");
					set_status(&memory_status, &format!("Freed {model} from memory."), false);
				}
				Err(error) => set_status(&memory_status, &error.to_string(), true),
			}
		});
	}
	{
		let url_entry = url_entry.clone();
		let loaded_label = loaded_label.clone();
		let memory_status = memory_status.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		let check_button = Button::with_label("Check loaded models");
		memory_row.append(&check_button);
		check_button.connect_clicked(move |_| {
			let url = settings::normalize_url(&url_entry.text());
			let tls = TlsPaths {
				ca_cert: ca_entry.text().trim().to_string(),
				client_cert: client_cert_entry.text().trim().to_string(),
				client_key: client_key_entry.text().trim().to_string(),
			};
			let client = OllamaClient::new(&url, "").with_tls(tls);
			match client.running_models() {
				Ok(models) if models.is_empty() => {
					loaded_label.set_text("Loaded models: none");
					set_status(&memory_status, "No model is loaded.", false);
				}
				Ok(models) => {
					loaded_label.set_text(&format!("Loaded models: {}", models.join(", ")));
					set_status(&memory_status, "Loaded models updated.", false);
				}
				Err(error) => set_status(&memory_status, &error.to_string(), true),
			}
		});
	}

	page.append(&heading("Pull a model"));
	let pull_row = GtkBox::new(Orientation::Horizontal, 8);
	let pull_entry = hint_entry("For example: nemotron-3-nano:4b", "");
	let pull_button = Button::with_label("Pull");
	let pull_spinner = Spinner::new();
	pull_spinner.set_visible(false);
	pull_row.append(&pull_entry);
	pull_row.append(&pull_button);
	pull_row.append(&pull_spinner);
	page.append(&pull_row);
	let pull_status = Label::new(None);
	pull_status.set_xalign(0.0);
	pull_status.set_wrap(true);
	pull_status.add_css_class("muted");
	page.append(&pull_status);
	{
		let shared = shared.clone();
		let working = working.clone();
		let url_entry = url_entry.clone();
		let models_cache = models_cache.clone();
		let model_dropdown = model_dropdown.clone();
		let connection_label = connection_label.clone();
		let pull_entry = pull_entry.clone();
		let action_button = pull_button.clone();
		let pull_spinner = pull_spinner.clone();
		let pull_status = pull_status.clone();
		let ca_entry = ca_entry.clone();
		let client_cert_entry = client_cert_entry.clone();
		let client_key_entry = client_key_entry.clone();
		action_button.clone().connect_clicked(move |_| {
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
			let (tx, rx) = mpsc::channel::<AsyncEvent>();
			let cancel = Arc::new(AtomicBool::new(false));
			action_button.set_sensitive(false);
			pull_spinner.start();
			pull_spinner.set_visible(true);
			set_status(&pull_status, &format!("Pulling {name}..."), false);
			let tx_progress = tx.clone();
			let tx_done = tx.clone();
			let model_name = name.clone();
			std::thread::spawn(move || {
				let client = OllamaClient::new(&url, "").with_tls(tls);
				let outcome = client
					.pull_model(&model_name, Some(cancel.as_ref()), move |status| {
						let _ = tx_progress.send(AsyncEvent::Progress(status.to_string()));
					})
					.map_err(|error| error.to_string());
				let _ = tx_done.send(AsyncEvent::Done(outcome));
			});
			let rx = Rc::new(RefCell::new(rx));
			let shared = shared.clone();
			let working = working.clone();
			let url_entry = url_entry.clone();
			let models_cache = models_cache.clone();
			let model_dropdown = model_dropdown.clone();
			let connection_label = connection_label.clone();
			let done_button = action_button.clone();
			let pull_spinner = pull_spinner.clone();
			let pull_status = pull_status.clone();
			glib::timeout_add_local(Duration::from_millis(100), move || {
				let Ok(receiver) = rx.try_borrow() else {
					return glib::ControlFlow::Continue;
				};
				let mut finished = false;
				while let Ok(event) = receiver.try_recv() {
					match event {
						AsyncEvent::Progress(status) => {
							set_status(&pull_status, &format!("Pulling {name}: {status}"), false);
						}
						AsyncEvent::Done(outcome) => {
							finished = true;
							pull_spinner.stop();
							pull_spinner.set_visible(false);
							done_button.set_sensitive(true);
							match outcome {
								Ok(()) => {
									set_status(&pull_status, &format!("Pulled {name}."), false);
									let message = refresh_models_into(
										&shared,
										&url_entry,
										&models_cache,
										&model_dropdown,
										&connection_label,
										&working,
									);
									set_status(&pull_status, &message, !message.starts_with("Connected"));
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
	page
}

fn updates_page() -> GtkBox {
	let page = page_box();
	page.append(&heading("Updates"));
	page.append(&hint(&format!(
		"This copy is iris {} (fork of upstream Iris 0.10.1).",
		env!("CARGO_PKG_VERSION")
	)));
	let row = GtkBox::new(Orientation::Horizontal, 8);
	let check = Button::with_label("Check for updates");
	let install = Button::with_label("Install update");
	install.add_css_class("suggested-action");
	install.set_sensitive(false);
	let status = Label::new(None);
	status.set_xalign(0.0);
	status.set_wrap(true);
	status.set_hexpand(true);
	status.add_css_class("muted");
	row.append(&check);
	row.append(&install);
	row.append(&status);
	page.append(&row);
	let flatpak = updates::is_flatpak();
	page.append(&hint(if flatpak {
		"This copy runs in Flatpak. Update it with: flatpak update com.bevry.iris"
	} else {
		"Install update downloads the GitHub release tarball plus its Ed25519 signature and SHA-256 checksum, verifies them, and replaces ~/.local/bin/iris. Restart Iris after installing."
	}));
	let available: Rc<RefCell<Option<(String, UpdateAsset)>>> = Rc::new(RefCell::new(None));
	{
		let action_check = check.clone();
		let action_install = install.clone();
		let action_status = status.clone();
		let available = available.clone();
		check.connect_clicked(move |_| {
			action_check.set_sensitive(false);
			action_install.set_sensitive(false);
			*available.borrow_mut() = None;
			set_status(&action_status, "Checking GitHub releases...", false);
			let (tx, rx) = mpsc::channel::<Result<UpdateStatus, String>>();
			std::thread::spawn(move || {
				let _ = tx.send(updates::check_for_update(env!("CARGO_PKG_VERSION")));
			});
			let rx = Rc::new(RefCell::new(rx));
			let done_check = action_check.clone();
			let done_install = action_install.clone();
			let done_status = action_status.clone();
			let done_available = available.clone();
			glib::timeout_add_local(Duration::from_millis(100), move || {
				let Ok(receiver) = rx.try_borrow() else {
					return glib::ControlFlow::Continue;
				};
				if let Ok(result) = receiver.try_recv() {
					done_check.set_sensitive(true);
					match result {
						Ok(UpdateStatus::UpToDate { latest, .. }) => {
							set_status(&done_status, &format!("You have the latest version ({latest})."), false);
						}
						Ok(UpdateStatus::Available { latest, url, asset, .. }) => {
							let installable = if flatpak {
								None
							} else {
								asset.filter(|asset| asset.checksum_url.is_some() && asset.signature_url.is_some())
							};
							if let Some(asset) = installable {
								*done_available.borrow_mut() = Some((latest.clone(), asset));
								done_install.set_sensitive(true);
								set_status(
									&done_status,
									&format!(
										"Version {latest} is available. Choose Install update to download and install it."
									),
									false,
								);
							} else if flatpak {
								set_status(
									&done_status,
									&format!(
										"Version {latest} is available. Update with: flatpak update com.bevry.iris"
									),
									false,
								);
							} else {
								let message = if url.is_empty() {
									format!("Version {latest} is available.")
								} else {
									format!("Version {latest} is available: {url}")
								};
								set_status(&done_status, &message, false);
							}
						}
						Err(error) => set_status(&done_status, &error, true),
					}
					glib::ControlFlow::Break
				} else {
					glib::ControlFlow::Continue
				}
			});
		});
	}
	{
		let action_install = install.clone();
		let action_check = check.clone();
		let action_status = status.clone();
		let available = available.clone();
		install.connect_clicked(move |_| {
			let Some((latest, asset)) = available.borrow().clone() else {
				return;
			};
			action_install.set_sensitive(false);
			action_check.set_sensitive(false);
			set_status(
				&action_status,
				&format!("Downloading and installing Iris {latest}..."),
				false,
			);
			let (tx, rx) = mpsc::channel::<Result<PathBuf, String>>();
			std::thread::spawn(move || {
				let _ = tx.send(updates::install_update(&asset));
			});
			let rx = Rc::new(RefCell::new(rx));
			let done_check = action_check.clone();
			let done_install = action_install.clone();
			let done_status = action_status.clone();
			glib::timeout_add_local(Duration::from_millis(100), move || {
				let Ok(receiver) = rx.try_borrow() else {
					return glib::ControlFlow::Continue;
				};
				if let Ok(result) = receiver.try_recv() {
					done_check.set_sensitive(true);
					match result {
						Ok(path) => {
							set_status(
								&done_status,
								&format!("Installed Iris {latest} at {}. Restart Iris to use it.", path.display()),
								false,
							);
						}
						Err(error) => {
							set_status(&done_status, &error, true);
							done_install.set_sensitive(true);
						}
					}
					glib::ControlFlow::Break
				} else {
					glib::ControlFlow::Continue
				}
			});
		});
	}
	page.append(&heading("What's new"));
	let changelog = TextView::new();
	changelog.set_editable(false);
	changelog.set_cursor_visible(false);
	changelog.set_wrap_mode(WrapMode::WordChar);
	changelog.set_left_margin(12);
	changelog.set_right_margin(12);
	changelog.set_top_margin(10);
	changelog.set_bottom_margin(10);
	changelog
		.buffer()
		.set_text(include_str!("../../Sources/Iris/Resources/Changelog.md"));
	let scroll = ScrolledWindow::builder()
		.min_content_height(320)
		.vexpand(true)
		.hscrollbar_policy(gtk::PolicyType::Never)
		.child(&changelog)
		.build();
	scroll.add_css_class("field-box");
	page.append(&scroll);
	page
}

fn privacy_page() -> GtkBox {
	let page = page_box();
	page.append(&heading("Privacy"));
	page.append(&hint(
		"Runs on this computer: text goes only to the Ollama server URL in settings. Nothing is sent to a cloud service.",
	));
	page.append(&hint(
		"Reads only the focused text box when you use Quick Fix, or what you paste, type, or copy. It never scans other apps, and accessibility refuses password fields.",
	));
	page.append(&hint(
		"Keeps no history: results are not saved to disk. Settings stay in ~/.config/bevry-iris/settings.json.",
	));
	page.append(&hint(
		"Never sends for you: Iris puts the answer in the editor or clipboard. You still press send.",
	));
	page.append(&hint(
		"Network requests are limited to your configured Ollama URL and explicit update checks and downloads from GitHub when you press the update buttons.",
	));
	page
}

fn about_page() -> GtkBox {
	let page = page_box();
	page.append(&heading("Iris"));
	page.append(&hint(&format!(
		"iris {} for Fedora Linux, a fork of Iris by Abhishek (imaxisXD/iris).",
		env!("CARGO_PKG_VERSION")
	)));
	page.append(&hint(
		"Fix your grammar, keep your voice, and change tone in any app. Local models through Ollama; no account and no cloud.",
	));
	page.append(&heading("Credits"));
	page.append(&hint(
		"Upstream Iris is MIT licensed. It uses MLX, MLX Swift LM, and Gemma by Google. Fonts are under the SIL Open Font License.",
	));
	page.append(&hint(
		"New work in this fork, including the GTK4 app, Fedora packaging, and Ollama integration, is licensed under the Reciprocal Public License 1.5.",
	));
	page.append(&hint(
		"Code: https://github.com/imaxisXD/iris · Fork: https://github.com/bevry-vibes/iris",
	));
	page.append(&heading("Why Iris exists"));
	page.append(&hint(
		"Iris was made to fix spelling, grammar, and tone without sending private messages to a server. This fork brings the same workflow to Fedora with GTK4 and a local Ollama model.",
	));
	page
}

pub fn open_settings(
	parent: &ApplicationWindow,
	shared: &Rc<Shared>,
	modes_box: &GtkBox,
	model_label: &Label,
	main_status: &Label,
) {
	let window = Window::builder()
		.title("Settings")
		.transient_for(parent)
		.default_width(860)
		.default_height(760)
		.build();
	window.add_css_class("iris-settings");
	let header = HeaderBar::new();
	header.set_title_widget(Some(&Label::new(Some("Settings"))));
	window.set_titlebar(Some(&header));

	let working = Rc::new(RefCell::new(shared.state.borrow().settings.clone()));
	let updaters: Rc<RefCell<Vec<Updater>>> = Rc::new(RefCell::new(Vec::new()));

	let outer = GtkBox::new(Orientation::Vertical, 0);
	let body = GtkBox::new(Orientation::Horizontal, 0);
	body.set_vexpand(true);
	let sidebar = ListBox::new();
	sidebar.set_selection_mode(gtk::SelectionMode::Single);
	sidebar.set_width_request(176);
	sidebar.add_css_class("settings-nav");
	let stack = Stack::new();
	stack.set_hexpand(true);
	stack.set_vexpand(true);
	stack.set_transition_type(gtk::StackTransitionType::Crossfade);

	let pages: Vec<(&str, &str, GtkBox)> = vec![
		("general", "General", general_page(&working, &updaters)),
		("tones", "Tones", tones_page(&working)),
		("words", "Words", words_page(&working)),
		("apps", "Apps", apps_page(&working)),
		("shortcuts", "Shortcuts", shortcuts_page(&working, &updaters)),
		("model", "Model & memory", model_page(shared, &working, &updaters)),
		("updates", "Updates", updates_page()),
		("privacy", "Privacy", privacy_page()),
		("about", "About", about_page()),
	];
	let names: Vec<&str> = pages.iter().map(|(name, _, _)| *name).collect();
	for (name, title, page) in pages {
		let row = gtk::ListBoxRow::new();
		let label = Label::new(Some(title));
		label.set_xalign(0.0);
		label.set_margin_top(6);
		label.set_margin_bottom(6);
		label.set_margin_start(8);
		label.set_margin_end(8);
		row.set_child(Some(&label));
		sidebar.append(&row);
		let scroll = scroll_page(&page);
		stack.add_named(&scroll, Some(name));
	}
	{
		let stack = stack.clone();
		sidebar.connect_row_selected(move |_, row| {
			if let Some(row) = row
				&& let Some(name) = names.get(row.index() as usize)
			{
				stack.set_visible_child_name(name);
			}
		});
	}
	if let Some(first) = sidebar.row_at_index(0) {
		sidebar.select_row(Some(&first));
	}
	body.append(&sidebar);
	body.append(&stack);

	let footer = GtkBox::new(Orientation::Horizontal, 8);
	footer.set_halign(Align::End);
	footer.set_margin_top(10);
	footer.set_margin_bottom(14);
	footer.set_margin_start(20);
	footer.set_margin_end(20);
	let cancel = Button::with_label("Cancel");
	let save = Button::with_label("Save");
	save.add_css_class("suggested-action");
	footer.append(&cancel);
	footer.append(&save);
	outer.append(&body);
	outer.append(&footer);
	window.set_child(Some(&outer));

	{
		let window = window.clone();
		cancel.connect_clicked(move |_| window.close());
	}
	{
		let window = window.clone();
		let working = working.clone();
		let updaters = updaters.clone();
		let shared = shared.clone();
		let modes_box = modes_box.clone();
		let model_label = model_label.clone();
		let main_status = main_status.clone();
		save.connect_clicked(move |_| {
			let mut updated = working.borrow().clone();
			for updater in updaters.borrow().iter() {
				if let Err(error) = updater(&mut updated) {
					set_status(&main_status, &error, true);
					return;
				}
			}
			updated.ollama_url = settings::normalize_url(&updated.ollama_url);
			updated.glossary = updated
				.glossary
				.into_iter()
				.map(|word| word.trim().to_string())
				.filter(|word| !word.is_empty())
				.collect();
			updated.style_rules = updated
				.style_rules
				.into_iter()
				.map(|rule| rule.trim().to_string())
				.filter(|rule| !rule.is_empty())
				.collect();
			updated.custom_tones.retain(|tone| !tone.label.trim().is_empty());
			match updated.save() {
				Ok(()) => {
					let current_mode = shared.state.borrow().mode.id.clone();
					{
						let mut state = shared.state.borrow_mut();
						state.settings = updated;
						let shown: Vec<String> = tones::panel_modes(&state.settings)
							.into_iter()
							.map(|mode| mode.id)
							.collect();
						if !shown.contains(&current_mode) {
							state.mode = tones::starting_mode(&state.settings, None);
						}
					}
					let mode_id = shared.state.borrow().mode.id.clone();
					populate_modes(&modes_box, &shared, &mode_id);
					refresh_model_label(&shared, &model_label);
					set_status(&main_status, "Settings saved.", false);
					window.close();
				}
				Err(error) => set_status(&main_status, &error, true),
			}
		});
	}

	window.present();
}
