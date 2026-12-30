// Turns key presses into names like "Ctrl+Shift+G".

/** Shortcuts that belong to macOS. Every other Cmd shortcut works like the one with Ctrl. */
const RESERVED = new Set(["Q", "H", "M", ",", "`", "Tab", "Space"]);

const NAMES: Record<string, string> = {
  " ": "Space",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
  PageUp: "PgUp",
  PageDown: "PgDn",
  Escape: "Esc",
  // Laptops have no numeric keypad, so the main keys work as well.
  "=": "+",
  _: "-",
};

/** The name of a key press, or null if it means nothing to the editors. */
export function keyName(event: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta", "Dead"].includes(event.key)) return null;
  // Letters are where the user's keyboard has them. With Alt, or where they aren't Latin, their place decides.
  const letter = /^[A-Za-z]$/.test(event.key) ? event.key.toUpperCase() : /^Key([A-Z])$/.exec(event.code)?.[1];
  // Shift changes what these are, and how depends on the keyboard.
  const mark = event.shiftKey && { Comma: ",", Period: "." }[event.code];
  const digit = /^Digit(\d)$/.exec(event.code)?.[1];
  const keypad = /^Numpad\d$/.test(event.code) && /^\d$/.test(event.key) && `Num${event.key}`;
  let key = letter || mark || (event.key === "*" ? "*" : digit) || keypad || NAMES[event.key] || event.key;
  // Typing "+" and "*" on the main keys takes Shift, which isn't part of the shortcut.
  const typed = (key === "+" || key === "*") && !event.code.startsWith("Numpad");
  if (key.length === 1) key = key.toUpperCase();
  if (event.metaKey && RESERVED.has(key)) return null;
  const parts = [];
  if (event.ctrlKey || event.metaKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey && !typed) parts.push("Shift");
  return [...parts, key].join("+");
}
