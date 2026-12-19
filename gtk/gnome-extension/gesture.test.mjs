import {
    CONTROL_L,
    CONTROL_R,
    GestureDetector,
    TAP_MAX_GAP_MS,
    TAP_MAX_HOLD_MS,
    isControlKey,
} from './gesture.js';

function assert(condition, message) {
    if (!condition)
        throw new Error(message);
}

function tap(detector, key, downAt, hold = 80) {
    detector.keyDown(key, false, false, downAt);
    return detector.keyUp(key, downAt + hold);
}

// Clean double tap fires on the second release.
{
    const detector = new GestureDetector();
    assert(!tap(detector, CONTROL_L, 1000), 'first tap should not fire');
    assert(tap(detector, CONTROL_L, 1000 + 80 + TAP_MAX_GAP_MS), 'second clean tap should fire');
}

// Both sides count as Ctrl, but taps must use the same side.
{
    const left = new GestureDetector();
    assert(!tap(left, CONTROL_L, 1000), 'left first should not fire');
    assert(!tap(left, CONTROL_R, 1100), 'right second should not fire');
    assert(tap(left, CONTROL_R, 1200), 'right twice should fire');
    assert(!tap(left, CONTROL_L, 1300), 'one left tap after right should not fire');
    assert(tap(left, CONTROL_L, 1400), 'left twice should fire');
}

// Holding too long is not a tap.
{
    const detector = new GestureDetector();
    assert(!tap(detector, CONTROL_L, 1000, TAP_MAX_HOLD_MS + 1), 'long hold must not arm');
    assert(!tap(detector, CONTROL_L, 2000), 'tap after a long hold must not fire');
    assert(tap(detector, CONTROL_L, 2100), 'two clean taps should fire');
}

// The gap after release is limited.
{
    const detector = new GestureDetector();
    assert(!tap(detector, CONTROL_L, 1000), 'first tap should not fire');
    assert(!tap(detector, CONTROL_L, 1080 + TAP_MAX_GAP_MS + 1), 'late second tap should not fire');
    assert(!tap(detector, CONTROL_L, 2100), 'first tap of the next pair should not fire');
    assert(tap(detector, CONTROL_L, 2200), 'next pair should fire');
}

// Another key or modifier between the taps cancels the pair.
{
    const detector = new GestureDetector();
    assert(!tap(detector, CONTROL_L, 1000), 'first tap should not fire');
    detector.keyDown(0x0061, false, true, 1050);
    assert(!tap(detector, CONTROL_L, 1100), 'tap after another key must not fire');
    assert(tap(detector, CONTROL_L, 1200), 'clean pair after resetting should fire');

    const modified = new GestureDetector();
    modified.keyDown(CONTROL_L, true, false, 1000);
    assert(!modified.keyUp(CONTROL_L, 1080), 'modified tap must not arm');
    assert(!tap(modified, CONTROL_L, 1100), 'first clean tap after reset should not fire');
    assert(tap(modified, CONTROL_L, 1200), 'later clean pair should fire');
}

// Auto-repeat while Ctrl is held does not cancel the first tap.
{
    const detector = new GestureDetector();
    detector.keyDown(CONTROL_L, false, false, 1000);
    detector.keyDown(CONTROL_L, false, false, 1020);
    detector.keyDown(CONTROL_L, false, false, 1040);
    assert(!detector.keyUp(CONTROL_L, 1060), 'held ctrl release should arm');
    assert(tap(detector, CONTROL_L, 1100), 'second tap should fire');
}

assert(isControlKey(CONTROL_L) && isControlKey(CONTROL_R) && !isControlKey(0x0061), 'control key helpers');
console.log('gesture tests passed');
