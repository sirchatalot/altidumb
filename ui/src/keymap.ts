// Shortcuts, from https://www.altium.com/documentation/altium-designer/shortcut-keys.
// Letters typed in sequence, such as V, F, go through the menus instead: see menu.ts.

type Editor = "sch" | "pcb";

/** Keys, command, and the only editor it works in, if it doesn't work in both. */
const SHORTCUTS: [string, string, Editor?][] = [
  ["Ctrl+O", "file.open"],
  ["Ctrl+F4", "file.close"],
  ["Ctrl+Tab", "window.next"],
  ["Ctrl+Shift+Tab", "window.previous"],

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
  ["Q", "view.units", "pcb"],
  ["Ctrl+Q", "view.units"],
  ["Ctrl+F", "edit.find", "sch"],
  ["Ctrl+F", "view.flip", "pcb"],

  ["L", "panel.layers", "pcb"],
  ["+", "layer.next", "pcb"],
  ["-", "layer.previous", "pcb"],
  ["*", "layer.nextSignal", "pcb"],
  ["Shift+*", "layer.previousSignal", "pcb"],
  ["Shift+S", "layer.single", "pcb"],

  ["Ctrl+A", "select.all"],
  ["Ctrl+H", "select.net", "pcb"],
  ["Shift+Tab", "select.next"],
  ["Shift+C", "filter.clear"],

  ["Ctrl+Home", "jump.absoluteOrigin"],
  ["Ctrl+End", "jump.origin"],
  ["Ctrl+M", "reports.measure"],
  ["F11", "panel.properties"],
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
