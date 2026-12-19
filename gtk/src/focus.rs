//! Capture and replace text in the focused app.
//!
//! On Wayland and XWayland, the app reads and replaces text through AT-SPI accessibility when it
//! is enabled. On X11 sessions without accessibility, it falls back to copying and pasting with
//! the XTest extension. Native Wayland blocks synthetic key events, so callers fall back to the
//! clipboard when neither path is available.

use std::fmt;
use std::thread::sleep;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MapState};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;

use crate::accessibility::{self, A11ySession};
use crate::clipboard;
use crate::settings::Settings;

const KEYSYM_CTRL_L: u32 = 0xffe3;
const KEYSYM_A: u32 = 0x0061;
const KEYSYM_C: u32 = 0x0063;
const KEYSYM_V: u32 = 0x0076;
const KEYSYM_RIGHT: u32 = 0xff53;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusError {
	Unavailable(String),
	Empty,
	Password,
	Excluded(String),
}

impl fmt::Display for FocusError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Unavailable(message) => write!(f, "{message}"),
			Self::Empty => write!(f, "The focused text box is empty."),
			Self::Password => write!(f, "Iris does not read password fields."),
			Self::Excluded(app) => write!(f, "Iris is turned off in {app}."),
		}
	}
}

impl std::error::Error for FocusError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceOutcome {
	Replaced,
	FocusChanged,
}

struct XTestSession {
	window: u32,
	whole_box: bool,
	original_clipboard: Option<String>,
}

enum Backend {
	A11y(A11ySession),
	XTest(XTestSession),
}

pub struct CaptureSession {
	backend: Backend,
}

pub struct Captured {
	pub text: String,
	pub session: CaptureSession,
}

fn is_wayland_session() -> bool {
	std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
		|| std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
}

fn x11_available() -> bool {
	std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

fn connect_x11() -> Result<(RustConnection, usize), FocusError> {
	if !x11_available() {
		return Err(FocusError::Unavailable("No X11 display is available.".into()));
	}
	x11rb::connect(None).map_err(|error| FocusError::Unavailable(format!("Cannot connect to X11: {error}")))
}

fn active_window(conn: &RustConnection, root: u32) -> Option<u32> {
	let atom = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok()?.reply().ok()?.atom;
	let property = conn
		.get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
		.ok()?
		.reply()
		.ok()?;
	let window = property.value32()?.next()?;
	if window == 0 {
		return None;
	}
	let attributes = conn.get_window_attributes(window).ok()?.reply().ok()?;
	if attributes.map_state != MapState::VIEWABLE {
		return None;
	}
	if let Ok(cookie) = conn.intern_atom(false, b"_NET_WM_PID")
		&& let Ok(atom) = cookie.reply()
		&& let Ok(property) = conn
			.get_property(false, window, atom.atom, AtomEnum::CARDINAL, 0, 1)
			.ok()?
			.reply()
		&& property.value32().and_then(|mut values| values.next()) == Some(std::process::id())
	{
		return None;
	}
	Some(window)
}

fn keycode_for(conn: &RustConnection, keysym: u32) -> Result<u8, FocusError> {
	let setup = conn.setup();
	let min = setup.min_keycode;
	let count = setup.max_keycode.saturating_sub(min).saturating_add(1);
	let reply = conn
		.get_keyboard_mapping(min, count)
		.map_err(|error| FocusError::Unavailable(error.to_string()))?
		.reply()
		.map_err(|error| FocusError::Unavailable(error.to_string()))?;
	let per = reply.keysyms_per_keycode as usize;
	if per == 0 {
		return Err(FocusError::Unavailable("X11 keyboard mapping is empty.".into()));
	}
	for (index, chunk) in reply.keysyms.chunks(per).enumerate() {
		if chunk.contains(&keysym) {
			return u8::try_from(min as usize + index)
				.map_err(|_| FocusError::Unavailable("X11 keycode is out of range.".into()));
		}
	}
	Err(FocusError::Unavailable(format!(
		"X11 keycode not found for keysym {keysym:#x}."
	)))
}

fn fake_key(conn: &RustConnection, keycode: u8, press: bool) {
	let type_ = if press { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
	let _ = xtest::fake_input(conn, type_, keycode, 0, 0, 0, 0, 0);
}

fn send_keys(conn: &RustConnection, keys: &[u8]) {
	for &key in keys {
		fake_key(conn, key, true);
	}
	let _ = conn.flush();
	sleep(Duration::from_millis(25));
	for &key in keys.iter().rev() {
		fake_key(conn, key, false);
	}
	let _ = conn.flush();
	sleep(Duration::from_millis(35));
}

fn wait_for_clipboard_change(sentinel: &str, timeout: Duration) -> Option<String> {
	let started = Instant::now();
	while started.elapsed() < timeout {
		sleep(Duration::from_millis(25));
		if let Ok(text) = clipboard::read_x11_clipboard()
			&& text != sentinel
		{
			return Some(text);
		}
	}
	None
}

fn capture_x11() -> Result<(String, CaptureSession), FocusError> {
	let (conn, screen_num) = connect_x11()?;
	let root = conn.setup().roots[screen_num].root;
	let window = active_window(&conn, root).ok_or_else(|| {
		FocusError::Unavailable("No focused X11 app window is available; falling back to the clipboard.".into())
	})?;
	let ctrl = keycode_for(&conn, KEYSYM_CTRL_L)?;
	let a = keycode_for(&conn, KEYSYM_A)?;
	let c = keycode_for(&conn, KEYSYM_C)?;
	let original_clipboard = clipboard::read_x11_clipboard().ok();
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|duration| duration.as_nanos())
		.unwrap_or(0);
	let sentinel = format!("__iris_capture_{}_{nanos}__", std::process::id());
	clipboard::write_x11_clipboard(&sentinel).map_err(FocusError::Unavailable)?;
	send_keys(&conn, &[ctrl, c]);
	let mut whole_box = false;
	let mut copied = wait_for_clipboard_change(&sentinel, Duration::from_millis(300));
	if copied.is_none() {
		// No selection copied: select all and copy the whole box.
		send_keys(&conn, &[ctrl, a]);
		send_keys(&conn, &[ctrl, c]);
		copied = wait_for_clipboard_change(&sentinel, Duration::from_millis(500));
		whole_box = true;
		if copied.is_some()
			&& let Ok(right) = keycode_for(&conn, KEYSYM_RIGHT)
		{
			// Collapse the selection so normal typing does not overwrite the draft.
			send_keys(&conn, &[right]);
		}
	}
	if let Some(original) = &original_clipboard {
		let _ = clipboard::write_x11_clipboard(original);
	}
	let Some(text) = copied else {
		return Err(FocusError::Unavailable(
			"Could not copy text from the focused X11 app.".into(),
		));
	};
	if text.trim().is_empty() {
		return Err(FocusError::Empty);
	}
	Ok((
		text,
		CaptureSession {
			backend: Backend::XTest(XTestSession {
				window,
				whole_box,
				original_clipboard,
			}),
		},
	))
}

/// Captures the selected text, or the whole focused text box. AT-SPI is tried first (works on
/// Wayland and XWayland); XTest is only used on X11 sessions; otherwise callers fall back to the
/// clipboard.
pub fn capture_active_app(settings: &Settings, active_app: Option<&str>) -> Result<Captured, FocusError> {
	let excluded = |app: &str| settings.is_excluded_app(app);
	let a11y_result = accessibility::capture_focused(&excluded, active_app);
	match a11y_result {
		Ok(captured) => {
			if captured.text.trim().is_empty() {
				return Err(FocusError::Empty);
			}
			return Ok(Captured {
				text: captured.text,
				session: CaptureSession {
					backend: Backend::A11y(captured.session),
				},
			});
		}
		Err(error @ (FocusError::Password | FocusError::Excluded(_) | FocusError::Empty)) => return Err(error),
		Err(error) => {
			if !is_wayland_session() && x11_available() {
				match capture_x11() {
					Ok((text, session)) => {
						return Ok(Captured { text, session });
					}
					Err(error @ (FocusError::Password | FocusError::Excluded(_) | FocusError::Empty)) => {
						return Err(error);
					}
					Err(_) => {}
				}
			}
			return Err(error);
		}
	}
}

fn replace_x11(session: &XTestSession, text: &str) -> Result<ReplaceOutcome, FocusError> {
	let (conn, screen_num) = connect_x11()?;
	let root = conn.setup().roots[screen_num].root;
	if active_window(&conn, root) != Some(session.window) {
		return Ok(ReplaceOutcome::FocusChanged);
	}
	let ctrl = keycode_for(&conn, KEYSYM_CTRL_L)?;
	let a = keycode_for(&conn, KEYSYM_A)?;
	let v = keycode_for(&conn, KEYSYM_V)?;
	clipboard::write_x11_clipboard(text).map_err(FocusError::Unavailable)?;
	sleep(Duration::from_millis(40));
	if session.whole_box {
		send_keys(&conn, &[ctrl, a]);
	}
	send_keys(&conn, &[ctrl, v]);
	sleep(Duration::from_millis(450));
	if let Some(original) = &session.original_clipboard {
		let _ = clipboard::write_x11_clipboard(original);
	}
	Ok(ReplaceOutcome::Replaced)
}

/// Replaces the captured text in the same focused app if the field is still focused and
/// unchanged.
pub fn replace_in_active_app(session: &CaptureSession, text: &str) -> Result<ReplaceOutcome, FocusError> {
	match &session.backend {
		Backend::A11y(a11y) => a11y.replace(text),
		Backend::XTest(xtest) => replace_x11(xtest, text),
	}
}

/// Finds the focused accessible application name, for per-app tones and excluded apps on Wayland.
pub fn focused_accessible_app(preferred_app: Option<&str>) -> Option<String> {
	accessibility::focused_app(preferred_app)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn messages_are_user_readable() {
		assert_eq!(FocusError::Empty.to_string(), "The focused text box is empty.");
		assert_eq!(FocusError::Password.to_string(), "Iris does not read password fields.");
		assert_eq!(
			FocusError::Excluded("1password".into()).to_string(),
			"Iris is turned off in 1password."
		);
	}
}
