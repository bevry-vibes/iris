// Pure tap-twice-Ctrl gesture state machine, shared by extension.js and gesture.test.mjs.

export const TAP_MAX_HOLD_MS = 300;
export const TAP_MAX_GAP_MS = 400;
export const CONTROL_L = 0xffe3;
export const CONTROL_R = 0xffe4;

export function isControlKey(key) {
    return key === CONTROL_L || key === CONTROL_R;
}

export class GestureDetector {
    constructor() {
        this.reset();
    }

    reset() {
        this._downKey = null;
        this._downAt = 0;
        this._dirty = false;
        this._lastTapKey = null;
        this._lastTapUp = 0;
    }

    keyDown(key, otherModifiersDown, otherKeyHeld, nowMs) {
        if (!isControlKey(key)) {
            this._dirty = true;
            this._lastTapKey = null;
            return;
        }
        // Auto-repeat of the held Control key does not cancel a tap.
        if (this._downKey === key)
            return;
        if (this._downKey !== null || otherModifiersDown || otherKeyHeld) {
            this._dirty = true;
            this._lastTapKey = null;
            this._downKey = key;
            this._downAt = nowMs;
            return;
        }
        this._downKey = key;
        this._downAt = nowMs;
        this._dirty = false;
    }

    keyUp(key, nowMs) {
        if (!isControlKey(key))
            return false;
        if (this._downKey !== key)
            return false;
        const downAt = this._downAt;
        const held = nowMs - downAt;
        const clean = !this._dirty && held <= TAP_MAX_HOLD_MS;
        this._downKey = null;
        this._dirty = false;
        if (!clean) {
            this._lastTapKey = null;
            return false;
        }
        if (this._lastTapKey === key && downAt - this._lastTapUp <= TAP_MAX_GAP_MS) {
            this._lastTapKey = null;
            return true;
        }
        this._lastTapKey = key;
        this._lastTapUp = nowMs;
        return false;
    }
}

export function parseTapTriggerEnabled(value) {
    const normalized = String(value ?? '').trim().toLowerCase();
    return normalized !== 'off' && normalized !== 'false' && normalized !== '0';
}

export function resolveFocusAppId(win) {
    let appId = '';
    if (win) {
        const candidates = [];
        for (const method of ['get_gtk_application_id', 'get_sandboxed_app_id', 'get_wm_class']) {
            try {
                if (typeof win[method] === 'function')
                    candidates.push(win[method]());
            } catch (_error) {}
        }
        appId = candidates.find(value => typeof value === 'string' && value.trim().length > 0) ?? '';
    }
    const lower = appId.toLowerCase();
    if (lower === 'iris' || lower === 'com.bevry.iris' || lower.includes('bevry-iris'))
        return '';
    return appId;
}
