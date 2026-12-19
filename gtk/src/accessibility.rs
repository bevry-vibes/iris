//! AT-SPI accessibility bridge for reading and replacing the focused text box.
//!
//! AT-SPI works across Wayland and X11 apps that expose their accessibility tree (GTK, Qt,
//! Chromium/Electron with accessibility enabled, and others). The bridge never reads password
//! fields or apps the writer turned off.

use std::collections::HashSet;
use std::process::Command;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{DynamicDeserialize, DynamicType, OwnedObjectPath, OwnedValue};

use crate::focus::{FocusError, ReplaceOutcome};

const REGISTRY_SERVICE: &str = "org.a11y.atspi.Registry";
const REGISTRY_ROOT: &str = "/org/a11y/atspi/accessible/root";
const IFACE_ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const IFACE_TEXT: &str = "org.a11y.atspi.Text";
const IFACE_EDITABLE: &str = "org.a11y.atspi.EditableText";

const STATE_DEFUNCT: usize = 6;
const STATE_EDITABLE: usize = 7;
const STATE_FOCUSED: usize = 12;
const STATE_READ_ONLY: usize = 43;

const MAX_NODES_PER_APP: usize = 4000;
const MAX_APPS: usize = 40;

#[derive(Clone, Debug)]
struct Node {
	service: String,
	path: OwnedObjectPath,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
	WholeField,
	Selection { start: usize, end: usize },
}

#[derive(Clone, Debug)]
pub struct A11ySession {
	node: Node,
	full_text: String,
	scope: Scope,
}

pub struct Captured {
	pub text: String,
	pub session: A11ySession,
}

fn unavailable(message: impl Into<String>) -> FocusError {
	FocusError::Unavailable(message.into())
}

fn err(error: impl std::fmt::Display) -> FocusError {
	unavailable(error.to_string())
}

fn connect() -> Result<Connection, FocusError> {
	let session =
		Connection::session().map_err(|error| unavailable(format!("Cannot reach the session bus: {error}")))?;
	let proxy = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")
		.map_err(|error| unavailable(format!("AT-SPI bus is unavailable: {error}")))?;
	let address: String = proxy
		.call("GetAddress", &())
		.map_err(|error| unavailable(format!("AT-SPI bus is unavailable: {error}")))?;
	let builder = zbus::blocking::connection::Builder::address(address.as_str())
		.map_err(|error| unavailable(format!("Invalid AT-SPI bus address: {error}")))?;
	builder
		.build()
		.map_err(|error| unavailable(format!("Cannot connect to the AT-SPI bus: {error}")))
}

fn root_node() -> Result<Node, FocusError> {
	Ok(Node {
		service: REGISTRY_SERVICE.to_string(),
		path: OwnedObjectPath::try_from(REGISTRY_ROOT).map_err(err)?,
	})
}

fn call<R>(
	conn: &Connection,
	node: &Node,
	iface: &str,
	method: &str,
	body: &(impl serde::Serialize + DynamicType),
) -> Result<R, FocusError>
where
	R: for<'de> DynamicDeserialize<'de>,
{
	let proxy = Proxy::new(conn, node.service.as_str(), node.path.as_str(), iface.to_string())
		.map_err(|error| unavailable(format!("AT-SPI proxy: {error}")))?;
	proxy
		.call(method, body)
		.map_err(|error| unavailable(format!("AT-SPI {method}: {error}")))
}

fn get_prop<T>(conn: &Connection, node: &Node, iface: &str, property: &str) -> Result<T, FocusError>
where
	T: TryFrom<OwnedValue>,
	T::Error: Into<zbus::Error>,
{
	let proxy = Proxy::new(conn, node.service.as_str(), node.path.as_str(), iface.to_string())
		.map_err(|error| unavailable(format!("AT-SPI proxy: {error}")))?;
	proxy
		.get_property(property)
		.map_err(|error| unavailable(format!("AT-SPI {property}: {error}")))
}

fn children(conn: &Connection, node: &Node) -> Result<Vec<Node>, FocusError> {
	let items: Vec<(String, OwnedObjectPath)> = call(conn, node, IFACE_ACCESSIBLE, "GetChildren", &())?;
	Ok(items
		.into_iter()
		.map(|(service, path)| Node { service, path })
		.collect())
}

fn states(conn: &Connection, node: &Node) -> Result<Vec<u32>, FocusError> {
	call(conn, node, IFACE_ACCESSIBLE, "GetState", &())
}

fn state_set(states: &[u32], bit: usize) -> bool {
	states
		.get(bit / 32)
		.is_some_and(|word| word & (1u32 << (bit % 32)) != 0)
}

fn role_name(conn: &Connection, node: &Node) -> Result<String, FocusError> {
	call(conn, node, IFACE_ACCESSIBLE, "GetRoleName", &())
}

fn interfaces(conn: &Connection, node: &Node) -> Result<Vec<String>, FocusError> {
	call(conn, node, IFACE_ACCESSIBLE, "GetInterfaces", &())
}

fn app_pid(conn: &Connection, service: &str) -> Option<u32> {
	let proxy = Proxy::new(
		conn,
		"org.freedesktop.DBus",
		"/org/freedesktop/DBus",
		"org.freedesktop.DBus",
	)
	.ok()?;
	proxy.call::<_, _, u32>("GetConnectionUnixProcessID", &(service,)).ok()
}

fn text_length(conn: &Connection, node: &Node) -> Result<i32, FocusError> {
	if let Ok(count) = get_prop::<i32>(conn, node, IFACE_TEXT, "CharacterCount") {
		return Ok(count);
	}
	call::<i32>(conn, node, IFACE_TEXT, "GetCharacterCount", &())
}

fn read_text(conn: &Connection, node: &Node) -> Result<String, FocusError> {
	if let Ok(count) = text_length(conn, node) {
		if count <= 0 {
			return Ok(String::new());
		}
		return call(conn, node, IFACE_TEXT, "GetText", &(0i32, count));
	}
	call(conn, node, IFACE_TEXT, "GetText", &(0i32, -1i32))
}

fn read_selection(conn: &Connection, node: &Node, char_count: usize) -> Option<(usize, usize)> {
	let count: i32 = call(conn, node, IFACE_TEXT, "GetNSelections", &()).ok()?;
	if count <= 0 {
		return None;
	}
	let range: (i32, i32) = call(conn, node, IFACE_TEXT, "GetSelection", &(0i32,)).ok()?;
	if range.0 < 0 || range.1 <= range.0 {
		return None;
	}
	let start = range.0 as usize;
	let end = (range.1 as usize).min(char_count);
	if start >= end {
		return None;
	}
	Some((start, end))
}

fn char_index(text: &str, char_index: usize) -> Option<usize> {
	if char_index == text.chars().count() {
		return Some(text.len());
	}
	text.char_indices().nth(char_index).map(|(byte, _)| byte)
}

fn self_app(name: &str, pid: Option<u32>) -> bool {
	if pid == Some(std::process::id()) {
		return true;
	}
	let lower = name.to_lowercase();
	lower == "iris"
		|| lower == "com.bevry.iris"
		|| lower.contains("bevry-iris")
		|| lower.contains("xdg-desktop-portal")
		|| lower.contains("mutter-x11-frames")
		|| lower.contains("at-spi")
}

fn shell_app(name: &str) -> bool {
	let lower = name.to_lowercase();
	lower == "gnome-shell" || lower == "ibus-extension-gtk3" || lower == "ibus-x11"
}

struct Walker<'a> {
	conn: &'a Connection,
	visited: HashSet<(String, String)>,
	budget: usize,
}

enum WalkHit {
	Editable {
		node: Node,
		text: String,
		full_text: String,
		scope: Scope,
	},
	Password,
	FocusedOther,
}

impl Walker<'_> {
	fn walk(
		&mut self,
		node: &Node,
		depth: usize,
		app: &str,
		allow_read: bool,
		only_any_focus: bool,
	) -> Option<WalkHit> {
		if self.budget == 0 || depth > 60 {
			return None;
		}
		let key = (node.service.clone(), node.path.as_str().to_string());
		if !self.visited.insert(key) {
			return None;
		}
		self.budget -= 1;
		let Ok(states) = states(self.conn, node) else {
			return None;
		};
		if state_set(&states, STATE_DEFUNCT) {
			return None;
		}
		let focused = state_set(&states, STATE_FOCUSED);
		if focused {
			if !allow_read {
				return Some(WalkHit::FocusedOther);
			}
			let role = role_name(self.conn, node).unwrap_or_default().to_lowercase();
			if role.contains("password") || role.contains("secret") {
				return Some(WalkHit::Password);
			}
			if only_any_focus {
				return Some(WalkHit::FocusedOther);
			}
			if state_set(&states, STATE_EDITABLE) && !state_set(&states, STATE_READ_ONLY) {
				let has_text = interfaces(self.conn, node)
					.map(|list| list.iter().any(|item| item == IFACE_TEXT || item == IFACE_EDITABLE))
					.unwrap_or(false);
				if has_text {
					if let Ok(full_text) = read_text(self.conn, node) {
						let chars = full_text.chars().count();
						let scope = read_selection(self.conn, node, chars)
							.filter(|(start, end)| {
								let selected = char_index(&full_text, *start)
									.zip(char_index(&full_text, *end))
									.map(|(a, b)| &full_text[a..b])
									.unwrap_or("");
								!selected.trim().is_empty()
							})
							.map(|(start, end)| Scope::Selection { start, end })
							.unwrap_or(Scope::WholeField);
						let text = match &scope {
							Scope::WholeField => full_text.clone(),
							Scope::Selection { start, end } => {
								let Some((a, b)) = char_index(&full_text, *start).zip(char_index(&full_text, *end))
								else {
									return Some(WalkHit::FocusedOther);
								};
								full_text[a..b].to_string()
							}
						};
						return Some(WalkHit::Editable {
							node: node.clone(),
							text,
							full_text,
							scope,
						});
					}
				}
			}
			return Some(WalkHit::FocusedOther);
		}
		if state_set(&states, STATE_DEFUNCT) {
			return None;
		}
		let Ok(children) = children(self.conn, node) else {
			return None;
		};
		for child in children {
			if let Some(hit) = self.walk(&child, depth + 1, app, allow_read, only_any_focus) {
				return Some(hit);
			}
			if self.budget == 0 {
				break;
			}
		}
		None
	}
}

struct AppEntry {
	node: Node,
	name: String,
	excluded: bool,
}

fn app_entries(conn: &Connection, excluded: &dyn Fn(&str) -> bool) -> Result<Vec<AppEntry>, FocusError> {
	let root = root_node()?;
	let apps = children(conn, &root)?;
	let mut entries = Vec::new();
	for app in apps.into_iter().take(MAX_APPS) {
		let Ok(name) = get_prop::<String>(conn, &app, IFACE_ACCESSIBLE, "Name") else {
			continue;
		};
		if name.trim().is_empty() {
			continue;
		}
		let pid = app_pid(conn, &app.service);
		if self_app(&name, pid) {
			continue;
		}
		let excluded = excluded(&name);
		entries.push(AppEntry {
			node: app,
			name,
			excluded,
		});
	}
	Ok(entries)
}

fn sort_by_preferred(entries: &mut [AppEntry], preferred: Option<&str>) {
	if let Some(preferred) = preferred {
		let lower = preferred.to_lowercase();
		entries.sort_by_key(|entry| {
			let name = entry.name.to_lowercase();
			if name == lower {
				0
			} else if name.contains(&lower) || lower.contains(&name) {
				1
			} else {
				2
			}
		});
	}
}

/// Finds the focused editable text box and reads its selected text, or the whole box.
/// Excluded apps are detected but never read. Password fields are refused.
pub fn capture_focused(excluded: &dyn Fn(&str) -> bool, preferred_app: Option<&str>) -> Result<Captured, FocusError> {
	if !crate::updates::is_flatpak() && !accessibility_enabled() {
		return Err(unavailable(
			"Accessibility is off. Enable it in Setup or Settings, or copy the text and use the clipboard.",
		));
	}
	let conn = connect()?;
	let mut entries = app_entries(&conn, excluded)?;
	sort_by_preferred(&mut entries, preferred_app);
	let mut saw_password = false;
	for entry in &entries {
		let allow_read = !entry.excluded && !shell_app(&entry.name);
		let mut walker = Walker {
			conn: &conn,
			visited: HashSet::new(),
			budget: MAX_NODES_PER_APP,
		};
		match walker.walk(&entry.node, 0, &entry.name, allow_read, false) {
			Some(WalkHit::Editable {
				node,
				text,
				full_text,
				scope,
			}) => {
				if entry.excluded {
					return Err(FocusError::Excluded(entry.name.clone()));
				}
				return Ok(Captured {
					text,
					session: A11ySession { node, full_text, scope },
				});
			}
			Some(WalkHit::Password) => {
				if entry.excluded {
					return Err(FocusError::Excluded(entry.name.clone()));
				}
				saw_password = true;
			}
			Some(WalkHit::FocusedOther) if entry.excluded => {
				return Err(FocusError::Excluded(entry.name.clone()));
			}
			_ => {}
		}
	}
	if saw_password {
		return Err(FocusError::Password);
	}
	Err(unavailable("No focused text box was found through accessibility."))
}

/// Returns the application name of the currently focused accessible app, when available.
pub fn focused_app(preferred_app: Option<&str>) -> Option<String> {
	if !crate::updates::is_flatpak() && !accessibility_enabled() {
		return None;
	}
	let conn = connect().ok()?;
	let mut entries = app_entries(&conn, &|_| false).ok()?;
	sort_by_preferred(&mut entries, preferred_app);
	for entry in &entries {
		if shell_app(&entry.name) {
			continue;
		}
		let mut walker = Walker {
			conn: &conn,
			visited: HashSet::new(),
			budget: MAX_NODES_PER_APP,
		};
		if walker.walk(&entry.node, 0, &entry.name, false, true).is_some() {
			return Some(entry.name.clone());
		}
	}
	None
}

impl A11ySession {
	/// Replaces the captured text if the same field is still focused and unchanged.
	pub fn replace(&self, replacement: &str) -> Result<ReplaceOutcome, FocusError> {
		let conn = connect()?;
		let Ok(states) = states(&conn, &self.node) else {
			return Ok(ReplaceOutcome::FocusChanged);
		};
		if !state_set(&states, STATE_FOCUSED) {
			return Ok(ReplaceOutcome::FocusChanged);
		}
		let Ok(current) = read_text(&conn, &self.node) else {
			return Ok(ReplaceOutcome::FocusChanged);
		};
		if current != self.full_text {
			return Ok(ReplaceOutcome::FocusChanged);
		}
		let full = match &self.scope {
			Scope::WholeField => replacement.to_string(),
			Scope::Selection { start, end } => {
				let Some((a, b)) = char_index(&current, *start).zip(char_index(&current, *end)) else {
					return Ok(ReplaceOutcome::FocusChanged);
				};
				let mut next = String::with_capacity(current.len() + replacement.len());
				next.push_str(&current[..a]);
				next.push_str(replacement);
				next.push_str(&current[b..]);
				next
			}
		};
		if full == current {
			return Ok(ReplaceOutcome::Replaced);
		}
		let ok: bool = call(&conn, &self.node, IFACE_EDITABLE, "SetTextContents", &(full.as_str(),))?;
		if !ok {
			return Err(unavailable(
				"The focused app did not accept the replacement through accessibility.",
			));
		}
		let verified = read_text(&conn, &self.node).unwrap_or_default();
		if verified != full {
			return Err(unavailable("The focused text box changed after the replacement."));
		}
		Ok(ReplaceOutcome::Replaced)
	}
}

/// True when accessibility is enabled through GNOME's toolkit setting or AT-SPI reports it.
pub fn accessibility_enabled() -> bool {
	if let Ok(output) = Command::new("gsettings")
		.args(["get", "org.gnome.desktop.interface", "toolkit-accessibility"])
		.output()
		&& output.status.success()
		&& String::from_utf8_lossy(&output.stdout)
			.trim()
			.eq_ignore_ascii_case("true")
	{
		return true;
	}
	let Ok(session) = Connection::session() else {
		return false;
	};
	let Ok(proxy) = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status") else {
		return false;
	};
	proxy.get_property::<bool>("IsEnabled").unwrap_or(false)
}

/// Turns on the GNOME accessibility bridge with gsettings.
pub fn enable_accessibility() -> Result<(), String> {
	if crate::updates::is_flatpak() {
		return Err("Accessibility is controlled by the host desktop in Flatpak. Enable it in GNOME Settings or from host Iris.".into());
	}
	let output = Command::new("gsettings")
		.args(["set", "org.gnome.desktop.interface", "toolkit-accessibility", "true"])
		.output()
		.map_err(|error| format!("Cannot run gsettings: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		return Err(format!("Could not enable accessibility: {}", error.trim()));
	}
	Ok(())
}
