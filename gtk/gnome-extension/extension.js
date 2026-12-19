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

import { GestureDetector, isControlKey } from './gesture.js';

function now_ms() {
    return GLib.get_monotonic_time() / 1000;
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
        this._gesture = new GestureDetector();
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
        this._gesture = null;
        this._otherKeys = null;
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
        const now = now_ms();
        if (!isControlKey(key)) {
            this._otherKeys.add(key);
            this._gesture.keyDown(key, false, true, now);
            return;
        }
        const state = event.get_state();
        const otherMods =
            Clutter.ModifierType.SHIFT_MASK |
            Clutter.ModifierType.MOD1_MASK |
            Clutter.ModifierType.MOD4_MASK |
            Clutter.ModifierType.SUPER_MASK |
            Clutter.ModifierType.META_MASK |
            Clutter.ModifierType.HYPER_MASK;
        this._gesture.keyDown(key, (state & otherMods) !== 0, this._otherKeys.size > 0, now);
    }

    _onKeyRelease(event) {
        const key = event.keyval();
        if (!isControlKey(key)) {
            this._otherKeys.delete(key);
            return;
        }
        if (this._gesture.keyUp(key, now_ms()) && tapTriggerEnabled())
            runQuickFix();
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
            GLib.file_set_contents(focusPath(), appId);
        } catch (error) {
            logError(error, 'Iris focus bridge');
        }
    }
}
