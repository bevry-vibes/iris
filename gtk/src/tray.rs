//! StatusNotifierItem tray menu (GNOME needs the AppIndicator extension to show it).

use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Category, MenuItem, Status, ToolTip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
	Show,
	Check,
	QuickFix,
	FreeMemory,
	Setup,
	Settings,
	Updates,
	Quit,
}

struct IrisTray {
	events: Sender<TrayAction>,
}

fn action(label: &str, event: TrayAction) -> MenuItem<IrisTray> {
	StandardItem {
		label: label.into(),
		activate: Box::new(move |item: &mut IrisTray| {
			let _ = item.events.send(event);
		}),
		..Default::default()
	}
	.into()
}

impl ksni::Tray for IrisTray {
	fn id(&self) -> String {
		"com.bevry.iris-gtk".into()
	}

	fn title(&self) -> String {
		"Iris".into()
	}

	fn category(&self) -> Category {
		Category::ApplicationStatus
	}

	fn status(&self) -> Status {
		Status::Active
	}

	fn icon_name(&self) -> String {
		"com.bevry.iris-gtk".into()
	}

	fn tool_tip(&self) -> ToolTip {
		ToolTip {
			title: "Iris".into(),
			description: "Fix grammar and change tone with local Ollama".into(),
			..Default::default()
		}
	}

	fn activate(&mut self, _x: i32, _y: i32) {
		let _ = self.events.send(TrayAction::Show);
	}

	fn secondary_activate(&mut self, _x: i32, _y: i32) {
		let _ = self.events.send(TrayAction::Show);
	}

	fn menu(&self) -> Vec<MenuItem<Self>> {
		vec![
			action("Open Iris", TrayAction::Show),
			action("Check text", TrayAction::Check),
			action("Quick Fix clipboard", TrayAction::QuickFix),
			action("Free model memory", TrayAction::FreeMemory),
			MenuItem::Separator,
			action("Setup...", TrayAction::Setup),
			action("Settings", TrayAction::Settings),
			action("Check for updates...", TrayAction::Updates),
			MenuItem::Separator,
			action("Quit Iris", TrayAction::Quit),
		]
	}
}

pub struct Tray {
	handle: Handle<IrisTray>,
}

impl Tray {
	pub fn start(events: Sender<TrayAction>) -> Result<Self, String> {
		let handle = IrisTray { events }
			.assume_sni_available(true)
			.spawn()
			.map_err(|error| error.to_string())?;
		Ok(Self { handle })
	}

	#[allow(dead_code)]
	pub fn shutdown(&self) {
		self.handle.shutdown().wait();
	}
}
