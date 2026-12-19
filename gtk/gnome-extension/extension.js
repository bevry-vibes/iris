// Iris Quick Fix trigger and focused-app bridge for GNOME Shell.
//
// Tap Ctrl twice (release within 300 ms, second tap within 400 ms of the first release) to run
// `iris-gtk --quick-fix`. The extension also writes the focused window's app id to
// `$XDG_RUNTIME_DIR/bevry-iris-gtk/focus-app` so per-app tones and excluded apps work for native
// Wayland windows too.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js';

const TAP_MAX_HOLD_MS = 300;
const TAP_MAX_GAP_MS = 400;
const CONTROL_L = 0xffe3;
const CONTROL_R = 0xffe4;

function now_ms() {
    return GLib.get_monotonic_time() / 1000;
}

function isControl(key) {
    return key === CONTROL_L || key === CONTROL_R;
}

function focusDirectory() {
    return GLib.build_filenamev([GLib.get_user_runtime_dir(), 'bevry-iris-gtk']);
}

function focusPath() {
    return GLib.build_filenamev([focusDirectory(), 'focus-app']);
}

function tapTriggerEnabled() {
    const marker = GLib.build_filenamev([GLib.get_user_config_dir(), 'bevry-iris-gtk', 'tap-ctrl-enabled']);
    try {
        const [ok, bytes] = GLib.file_get_contents(marker);
        if (!ok)
            return true;
        const value = new TextDecoder('utf-8').decode(bytes).trim().toLowerCase();
        return value !== 'off' && value !== 'false' && value !== '0';
    } catch (_error) {
        return true;
    }
}

function runQuickFix() {
    const local = GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', 'iris-gtk']);
    const binary = GLib.file_test(local, GLib.FileTest.IS_EXECUTABLE) ? local : 'iris-gtk';
    try {
        Gio.Subprocess.new([binary, '--quick-fix'], Gio.SubprocessFlags.NONE);
    } catch (error) {
        logError(error, 'Iris Quick Fix');
    }
}

export default class IrisQuickFixExtension extends Extension {
    enable() {
        this._downKey = null;
        this._downAt = 0;
        this._dirty = false;
        this._lastTapKey = null;
        this._lastTapUp = 0;
        this._otherKeys = new Set();
        this._stageId = global.stage.connect('captured-event', (_stage, event) => this._onEvent(event));
        this._focusId = global.display.connect('notify::focus-window', () => this._writeFocus());
        this._writeFocus();
    }

    disable() {
        if (this._stageId) {
            global.stage.disconnect(this._stageId);
            this._stageId = 0;
        }
        if (this._focusId) {
            global.display.disconnect(this._focusId);
            this._focusId = 0;
        }
        try {
            Gio.File.new_for_path(focusPath()).delete(null);
        } catch (_error) {
            // The runtime file is already gone.
        }
    }

    _onEvent(event) {
        const type = event.type();
        if (type === Clutter.EventType.KEY_PRESS)
            this._onKeyPress(event);
        else if (type === Clutter.EventType.KEY_RELEASE)
            this._onKeyRelease(event);
        return Clutter.EVENT_PROPAGATE;
    }

    _onKeyPress(event) {
        const key = event.keyval();
        if (!isControl(key)) {
            this._otherKeys.add(key);
            this._dirty = true;
            this._lastTapKey = null;
            return;
        }
        // Auto-repeat of the held Control key does not cancel a tap.
        if (this._downKey === key)
            return;
        const state = event.get_state();
        const otherMods =
            Clutter.ModifierType.SHIFT_MASK |
            Clutter.ModifierType.MOD1_MASK |
            Clutter.ModifierType.MOD4_MASK |
            Clutter.ModifierType.SUPER_MASK |
            Clutter.ModifierType.META_MASK |
            Clutter.ModifierType.HYPER_MASK;
        if (this._downKey !== null || this._otherKeys.size > 0 || (state & otherMods) !== 0) {
            this._dirty = true;
            this._lastTapKey = null;
            this._downKey = key;
            this._downAt = now_ms();
            return;
        }
        this._downKey = key;
        this._downAt = now_ms();
        this._dirty = false;
    }

    _onKeyRelease(event) {
        const key = event.keyval();
        if (!isControl(key)) {
            this._otherKeys.delete(key);
            return;
        }
        if (this._downKey !== key)
            return;
        const now = now_ms();
        const held = now - this._downAt;
        const clean = !this._dirty && held <= TAP_MAX_HOLD_MS;
        this._downKey = null;
        this._dirty = false;
        if (!clean) {
            this._lastTapKey = null;
            return;
        }
        if (this._lastTapKey === key && now - this._lastTapUp <= TAP_MAX_GAP_MS) {
            this._lastTapKey = null;
            if (tapTriggerEnabled())
                runQuickFix();
        } else {
            this._lastTapKey = key;
            this._lastTapUp = now;
        }
    }

    _writeFocus() {
        let appId = '';
        const win = global.display.focus_window;
        if (win) {
            const candidates = [];
            try {
                if (win.get_gtk_application_id)
                    candidates.push(win.get_gtk_application_id());
            } catch (_error) {}
            try {
                if (win.get_sandboxed_app_id)
                    candidates.push(win.get_sandboxed_app_id());
            } catch (_error) {}
            try {
                if (win.get_wm_class)
                    candidates.push(win.get_wm_class());
            } catch (_error) {}
            appId = candidates.find(value => typeof value === 'string' && value.trim().length > 0) ?? '';
        }
        const lower = appId.toLowerCase();
        if (lower === 'iris' || lower.includes('iris-gtk') || lower.includes('bevry-iris'))
            appId = '';
        try {
            GLib.mkdir_with_parents(focusDirectory(), 0o700);
            const path = focusPath();
            if (!appId) {
                if (GLib.file_test(path, GLib.FileTest.EXISTS))
                    GLib.remove(path);
                return;
            }
            GLib.file_set_contents(path, appId);
        } catch (error) {
            logError(error, 'Iris focus bridge');
        }
    }
}
