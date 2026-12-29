import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULTS, read, write } from "../src/settings.ts";
import { actionFor, clashes, heldIn, pinchedBy, toggled, Trackpad, WHEEL, zoomBy } from "../src/wheel.ts";

const none = { ctrlKey: false, metaKey: false, shiftKey: false, altKey: false };

test("the wheel does what its page says at first", () => {
  const does = (held: string, editor: "sch" | "pcb", click = false) =>
    actionFor(DEFAULTS, held, editor, click);
  assert.equal(does("", "pcb"), "wheelZoom");
  assert.equal(does("ctrl", "sch"), "wheelVertical");
  assert.equal(does("shift", "pcb"), "wheelHorizontal");
  assert.equal(does("ctrl+shift", "pcb"), "wheelLayer");
  assert.equal(does("ctrl+shift", "sch"), "wheelChannel");
  assert.equal(does("ctrl", "pcb", true), "wheelInsight");
  assert.equal(does("ctrl", "sch", true), null);
  assert.equal(does("alt", "pcb"), null);
  assert.deepEqual(clashes(DEFAULTS), []);
});

test("keys can be chosen, and are kept", () => {
  assert.equal(heldIn({ ...none, metaKey: true, shiftKey: true }), "ctrl+shift");
  assert.equal(toggled("shift", "ctrl"), "ctrl+shift");
  assert.equal(toggled("ctrl+shift", "ctrl"), "shift");
  const own = { ...DEFAULTS, wheelZoom: "ctrl", wheelVertical: "" };
  assert.deepEqual(read(write(own)), own);
  assert.equal(actionFor(own, "", "sch"), "wheelVertical");
  assert.deepEqual(read('{"wheelZoom":"shift+ctrl","wheelLayer":"cmd"}'), DEFAULTS);
  const both = { ...DEFAULTS, wheelZoom: "ctrl" };
  assert.deepEqual(clashes(both), [[WHEEL[0].name, WHEEL[1].name]]);
});

test("a trackpad is told from a wheel", () => {
  const sees = (events: Partial<WheelEvent & { wheelDeltaY: number }>[]) => {
    const trackpad = new Trackpad();
    return events.map((event, i) =>
      trackpad.sees({ ...none, deltaX: 0, deltaY: 0, deltaMode: 0, timeStamp: i * 16, ...event }),
    );
  };
  // Windows and Linux, then macOS.
  assert.deepEqual(sees([{ deltaY: 100, wheelDeltaY: -120 }]), [false]);
  assert.deepEqual(sees([{ deltaY: 3, deltaMode: 1 }]), [false]);
  assert.deepEqual(sees([{ deltaY: 4.000244140625, wheelDeltaY: -12 }]), [false]);
  const fingers = [{ deltaY: 1, wheelDeltaY: -3 }, { deltaX: 2, deltaY: 7 }, { deltaY: 40, wheelDeltaY: -120 }];
  assert.deepEqual(sees(fingers), [true, true, true]);
  // After a pause it can be the other.
  const later = [...fingers, { deltaY: 100, wheelDeltaY: -120, timeStamp: 2000 }];
  assert.equal(sees(later).at(-1), false);
});

test("a notch zooms a little, and as far back", () => {
  assert.ok(zoomBy(-100) > 1.2 && zoomBy(-100) < 1.5);
  assert.ok(Math.abs(zoomBy(-100) * zoomBy(100) - 1) < 1e-12);
  assert.ok(zoomBy(-4) > 1.1);
  assert.equal(zoomBy(-5000), zoomBy(-300));
});

test("a pinch zooms both ways, unless that is switched off", () => {
  const pinch = (deltaY: number, changed: Partial<typeof DEFAULTS> = {}) =>
    pinchedBy({ ctrlKey: true, deltaY }, false, { ...DEFAULTS, ...changed })!;
  // Fingers that spread give a negative number.
  assert.ok(pinch(-10) > 1.01 && pinch(10) < 0.99);
  // Back to where they were, everything is as large as before, in however many steps.
  assert.ok(Math.abs(pinch(-10) * pinch(4) * pinch(6) - 1) < 1e-9);
  assert.equal(pinch(-10, { pinch: false }), 1);
  assert.equal(pinch(10, { pinch: false }), 1);
  // The usual speed is the one from before there was a choice.
  assert.equal(pinch(-200), Math.E);
  const speeds = [1, 2, 3, 4, 5].map((pinchSpeed) => pinch(-10, { pinchSpeed }));
  assert.ok(speeds.every((by, i) => by > (speeds[i - 1] ?? 1)), "each step is quicker than the last");
});

test("the wheel with Ctrl held down is no pinch", () => {
  assert.equal(pinchedBy({ ctrlKey: true, deltaY: -100 }, true, DEFAULTS), null);
  assert.equal(pinchedBy({ ctrlKey: false, deltaY: -100 }, false, DEFAULTS), null);
  // So it does what Preferences say, also when pinching is off.
  assert.equal(pinchedBy({ ctrlKey: true, deltaY: -100 }, true, { ...DEFAULTS, pinch: false }), null);
});

test("a speed that doesn't exist is ignored", () => {
  assert.equal(read('{"pinchSpeed":5}').pinchSpeed, 5);
  for (const wrong of ["0", "6", "2.5", '"fast"']) {
    assert.equal(read(`{"pinchSpeed":${wrong}}`).pinchSpeed, DEFAULTS.pinchSpeed, wrong);
  }
});
