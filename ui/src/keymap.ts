// Shortcuts, from https://www.altium.com/documentation/altium-designer/shortcut-keys.
// Letters typed in sequence, such as V, F, go through the menus instead: see menu.ts.

type Editor = "sch" | "pcb";

/** Keys, command, and the only editor it works in, if it doesn't work in both. */
export const SHORTCUTS: [string, string, Editor?][] = [
  ["Ctrl+O", "file.open"],
  ["Ctrl+F4", "file.close"],
  ["Ctrl+Tab", "window.next"],
  ["Ctrl+Shift+Tab", "window.previous"],

  ["Ctrl+S", "file.save"],
  ["Ctrl+P", "file.print"],

  ["Ctrl+Z", "edit.undo"],
  ["Ctrl+Y", "edit.redo"],
  ["Ctrl+X", "edit.cut"],
  ["Ctrl+C", "edit.copy"],
  ["Ctrl+V", "edit.paste"],
  ["Ctrl+Shift+V", "edit.smartPaste", "sch"],
  ["Ctrl+R", "edit.stamp"],
  ["Delete", "edit.clear"],
  ["Ctrl+D", "edit.duplicate", "sch"],
  // Mac laptops have no Delete key of their own.
  ["Backspace", "edit.clear"],
  ["Space", "edit.rotate"],
  ["Shift+Space", "edit.rotateBack"],
  ["Ctrl+Left", "edit.left"],
  ["Ctrl+Right", "edit.right"],
  ["Ctrl+Up", "edit.up"],
  ["Ctrl+Down", "edit.down"],
  ["Ctrl+Shift+Left", "edit.farLeft"],
  ["Ctrl+Shift+Right", "edit.farRight"],
  ["Ctrl+Shift+Up", "edit.farUp"],
  ["Ctrl+Shift+Down", "edit.farDown"],

  ["PgUp", "view.zoomIn"],
  ["PgDn", "view.zoomOut"],
  ["Shift+PgUp", "view.zoomInFine"],
  ["Shift+PgDn", "view.zoomOutFine"],
  ["Ctrl+PgUp", "view.400"],
  ["Ctrl+PgDn", "view.fitObjects"],
  ["Home", "view.center"],
  ["End", "view.refresh"],
  ["Alt+End", "view.refresh"],
  ["Ctrl+Shift+G", "view.grid", "sch"],
  ["Ctrl+Shift+G", "grid.set", "pcb"],
  ["G", "view.nextSnap", "sch"],
  ["Ctrl+G", "grid.cartesian", "pcb"],
  ["Shift+E", "view.objectSnap", "pcb"],
  ["Q", "view.units", "pcb"],
  ["Ctrl+Q", "view.units"],
  ["F5", "view.netColors"],
  ["Ctrl+F", "edit.find", "sch"],
  ["Ctrl+H", "edit.replace", "sch"],
  ["F3", "edit.findNext", "sch"],
  ["Ctrl+F", "view.flip", "pcb"],

  ["1", "view.planning", "pcb"],
  ["2", "view.2d", "pcb"],
  ["3", "view.3d", "pcb"],
  ["Ctrl+Alt+2", "view.2dHere", "pcb"],
  ["Ctrl+Alt+3", "view.3dHere", "pcb"],
  ["[", "view.dimMore", "pcb"],
  ["]", "view.dimLess", "pcb"],
  ["Shift+Z", "view.bodies", "pcb"],
  ["0", "view.zeroRotation", "pcb"],
  ["9", "view.90Rotation", "pcb"],
  ["8", "view.orthogonal", "pcb"],
  ["Num1", "view.zeroRotation", "pcb"],
  ["Num9", "view.90Rotation", "pcb"],
  ["Num0", "view.orthogonal", "pcb"],
  ["Num4", "view.rotateLeft", "pcb"],
  ["Num6", "view.rotateRight", "pcb"],
  ["Num8", "view.rotateUp", "pcb"],
  ["Num2", "view.rotateDown", "pcb"],
  ["Ctrl+Num4", "view.panLeft", "pcb"],
  ["Ctrl+Num6", "view.panRight", "pcb"],
  ["Ctrl+Num8", "view.panUp", "pcb"],
  ["Ctrl+Num2", "view.panDown", "pcb"],

  ["L", "panel.layers", "pcb"],
  ["+", "layer.next", "pcb"],
  ["-", "layer.previous", "pcb"],
  ["*", "layer.nextSignal", "pcb"],
  ["Shift+*", "layer.previousSignal", "pcb"],
  ["Shift+S", "layer.single", "pcb"],

  ["Ctrl+A", "select.all"],
  ["Ctrl+H", "select.copper", "pcb"],
  ["Shift+Tab", "select.next"],
  ["Tab", "select.more", "pcb"],
  ["Shift+C", "filter.clear"],
  ["Shift+F", "edit.similar"],

  ["Ctrl+Home", "jump.absoluteOrigin"],
  ["Ctrl+End", "jump.origin"],
  ["Ctrl+W", "route.interactive", "pcb"],
  ["Ctrl+W", "place.wire", "sch"],
  ["Ctrl+M", "reports.measure"],
  ["Ctrl+Shift+X", "tools.crossSelect"],
  ["Shift+V", "tools.browseViolations", "pcb"],
  ["F11", "panel.properties"],
  ["Shift+F12", "panel.list"],
];

const byKey = new Map<string, string>();
for (const [keys, command, editor] of SHORTCUTS) {
  for (const e of editor ? [editor] : ["sch", "pcb"]) byKey.set(`${e} ${keys}`, command);
}

export function shortcut(keys: string, editor: Editor): string | undefined {
  return byKey.get(`${editor} ${keys}`);
}

/** The keys to show next to a command in a menu. */
export function keysFor(command: string, editor: Editor): string | undefined {
  return SHORTCUTS.find(([, c, e]) => c === command && (!e || e === editor))?.[0];
}
