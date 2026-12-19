//! Remembers the main window's X11 root position and size between launches.
//!
//! GNOME places new Wayland windows under the pointer and gives clients no way to choose
//! their position. The app uses the X11 backend (XWayland on Fedora GNOME) so it can read the
//! window geometry on close and restore it on the next launch.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt, MapState};
use x11rb::rust_connection::RustConnection;

use crate::settings::WindowGeometry;

const TITLE: &str = "Iris";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
	Restored,
	Retry,
	Unavailable,
}

fn connect() -> Option<(RustConnection, usize)> {
	if std::env::var_os("DISPLAY").is_none() {
		return None;
	}
	x11rb::connect(None).ok()
}

fn find_window(conn: &RustConnection, root: u32, pid: u32, title: &str) -> Option<u32> {
	let pid_atom = conn.intern_atom(false, b"_NET_WM_PID").ok()?.reply().ok()?.atom;
	let name_atom = conn.intern_atom(false, b"_NET_WM_NAME").ok()?.reply().ok()?.atom;
	let utf8_atom = conn.intern_atom(false, b"UTF8_STRING").ok()?.reply().ok()?.atom;
	let tree = conn.query_tree(root).ok()?.reply().ok()?;
	for window in tree.children {
		let Ok(cookie) = conn.get_property(false, window, pid_atom, AtomEnum::CARDINAL, 0, 1) else {
			continue;
		};
		let Ok(property) = cookie.reply() else { continue };
		if property.value32().and_then(|mut values| values.next()) != Some(pid) {
			continue;
		}
		let Ok(cookie) = conn.get_property(false, window, name_atom, utf8_atom, 0, 1024) else {
			continue;
		};
		let Ok(property) = cookie.reply() else { continue };
		if String::from_utf8_lossy(&property.value) == title {
			// GTK also creates a 1x1 leader window with the same title; use the viewable toplevel.
			let Ok(cookie) = conn.get_window_attributes(window) else {
				continue;
			};
			let Ok(attributes) = cookie.reply() else { continue };
			if attributes.map_state != MapState::VIEWABLE {
				continue;
			}
			let Ok(cookie) = conn.get_geometry(window) else {
				continue;
			};
			let Ok(geometry) = cookie.reply() else { continue };
			if geometry.width < 200 || geometry.height < 200 {
				continue;
			}
			return Some(window);
		}
	}
	None
}

fn focus_bridge_path() -> Option<std::path::PathBuf> {
	let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty())?;
	Some(std::path::PathBuf::from(runtime).join("bevry-iris/focus-app"))
}

/// Reads the focused app id written by the Iris Quick Fix GNOME Shell extension.
/// `Some(None)` means the extension is active and no other app is focused; the file's presence
/// is authoritative for native Wayland focus.
fn extension_focus_state() -> Option<Option<String>> {
	let path = focus_bridge_path()?;
	let raw = std::fs::read_to_string(path).ok()?;
	let app = raw.trim();
	let lower = app.to_lowercase();
	if app.is_empty() || lower == "iris" || lower == "com.bevry.iris" || lower.contains("bevry-iris") {
		return Some(None);
	}
	Some(Some(app.to_string()))
}

/// Reads the focused X11 window's app id. Returns `Some(None)` when an X11 window is active but
/// belongs to Iris or has no class, so callers do not fall through to stale sources.
fn x11_active_app_id() -> Option<Option<String>> {
	let (conn, screen_num) = connect()?;
	let root = conn.setup().roots[screen_num].root;
	let active = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok()?.reply().ok()?.atom;
	let prop = conn
		.get_property(false, root, active, AtomEnum::WINDOW, 0, 1)
		.ok()?
		.reply()
		.ok()?;
	let window = prop.value32()?.next()?;
	if window == 0 {
		return None;
	}
	if let Ok(cookie) = conn.intern_atom(false, b"_NET_WM_PID")
		&& let Ok(atom) = cookie.reply()
		&& let Ok(prop) = conn
			.get_property(false, window, atom.atom, AtomEnum::CARDINAL, 0, 1)
			.ok()?
			.reply()
		&& prop.value32().and_then(|mut values| values.next()) == Some(std::process::id())
	{
		return Some(None);
	}
	let Ok(cookie) = conn.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256) else {
		return Some(None);
	};
	let Ok(class_prop) = cookie.reply() else {
		return Some(None);
	};
	let parts: Vec<String> = String::from_utf8_lossy(&class_prop.value)
		.split('\0')
		.map(|part| part.trim().to_string())
		.filter(|part| !part.is_empty())
		.collect();
	Some(parts.last().or_else(|| parts.first()).map(|id| id.to_lowercase()))
}

/// Returns the focused application's app id or window class. Prefers the GNOME Shell extension
/// bridge (works for native Wayland and XWayland), then the X11 active window, then AT-SPI.
pub fn active_app_id() -> Option<String> {
	if let Some(app) = extension_focus_state() {
		return app;
	}
	if let Some(app) = x11_active_app_id() {
		return app;
	}
	crate::focus::focused_accessible_app(None)
}

/// Returns the current root position and size of the app's main window.
pub fn current_geometry(pid: u32, title: &str) -> Option<WindowGeometry> {
	let (conn, screen_num) = connect()?;
	let root = conn.setup().roots[screen_num].root;
	let window = find_window(&conn, root, pid, title)?;
	let geometry = conn.get_geometry(window).ok()?.reply().ok()?;
	let translated = conn.translate_coordinates(window, root, 0, 0).ok()?.reply().ok()?;
	Some(WindowGeometry {
		x: translated.dst_x as i32,
		y: translated.dst_y as i32,
		width: geometry.width as i32,
		height: geometry.height as i32,
	})
}

/// Moves and resizes the app's main window to the saved rectangle, clamped to the root screen.
pub fn restore_geometry(pid: u32, title: &str, saved: WindowGeometry) -> RestoreOutcome {
	let Some((conn, screen_num)) = connect() else {
		return RestoreOutcome::Unavailable;
	};
	let screen = &conn.setup().roots[screen_num];
	let root = screen.root;
	let Some(window) = find_window(&conn, root, pid, title) else {
		return RestoreOutcome::Retry;
	};
	let root_width = screen.width_in_pixels as i32;
	let root_height = screen.height_in_pixels as i32;
	let width = saved.width.clamp(360, root_width.max(360));
	let height = saved.height.clamp(300, root_height.max(300));
	let x = saved.x.clamp(0, (root_width - width).max(0));
	let y = saved.y.clamp(0, (root_height - height).max(0));
	let aux = ConfigureWindowAux::new()
		.x(x)
		.y(y)
		.width(width as u32)
		.height(height as u32);
	let Ok(cookie) = conn.configure_window(window, &aux) else {
		return RestoreOutcome::Unavailable;
	};
	if cookie.check().is_err() || conn.flush().is_err() {
		return RestoreOutcome::Unavailable;
	}
	RestoreOutcome::Restored
}

/// Restores the saved rectangle once the window exists, retrying briefly while it maps.
pub fn schedule_restore(saved: WindowGeometry) {
	let pid = std::process::id();
	let attempts = std::rc::Rc::new(std::cell::Cell::new(0u8));
	gtk::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
		match restore_geometry(pid, TITLE, saved) {
			RestoreOutcome::Restored | RestoreOutcome::Unavailable => gtk::glib::ControlFlow::Break,
			RestoreOutcome::Retry => {
				let current = attempts.get() + 1;
				attempts.set(current);
				if current >= 15 {
					gtk::glib::ControlFlow::Break
				} else {
					gtk::glib::ControlFlow::Continue
				}
			}
		}
	});
}
