// All commands with the keys that start them, for Help, Shortcut Keys.

import { SHORTCUTS } from "./keymap.ts";
import { bars, type Entry } from "./menus.ts";
import { t } from "./language.ts";

export interface Shortcut {
  /** Where it is in the menus, without marks. */
  name: string;
  /** Keys that are pressed together, or letters one after another. */
  keys: string[];
  where: "Everywhere" | "Schematic" | "PCB";
}

const plain = (label: string) => label.replace("&", "").replace(/\.\.\.$/, "");
const letter = (label: string) => /&(\w)/.exec(label)?.[1].toUpperCase();

/** What a command without a menu item is called: `edit.farLeft` is Edit, Far Left. */
function spelled(command: string): string {
  const [group, name] = command.split(".");
  const words = (text: string) => {
    const apart = text.replace(/([a-z])([A-Z0-9])/g, "$1 $2");
    return apart.charAt(0).toUpperCase() + apart.slice(1);
  };
  return `${words(group)} » ${words(name)}`;
}

function walk(entries: Entry[], path: string[], keys: string[] | null, add: (command: string, name: string, keys: string | null) => void) {
  for (const entry of entries) {
    if (entry === "-") continue;
    const own = letter(entry.label);
    const typed = keys && own ? [...keys, own] : null;
    const names = [...path, plain(entry.label)];
    if (entry.items) walk(entry.items, names, typed, add);
    else if (entry.command) add(entry.command, names.join(" » "), typed?.join(", ") ?? null);
  }
}

/** Every command of sheets or boards that has keys. */
function of(editor: "sch" | "pcb"): Map<string, { name: string; keys: string[] }> {
  const found = new Map<string, { name: string; keys: string[] }>();
  walk(bars[editor], [], [], (command, name, keys) => {
    const known = found.get(command);
    if (known) return;
    found.set(command, { name, keys: keys ? [keys] : [] });
  });
  for (const [keys, command, only] of SHORTCUTS) {
    if (only && only !== editor) continue;
    const known = found.get(command) ?? { name: spelled(command), keys: [] };
    // The short way comes first.
    known.keys = [...known.keys.filter((k) => !k.includes(", ")), keys, ...known.keys.filter((k) => k.includes(", "))];
    found.set(command, known);
  }
  return found;
}

/** In the order of the menus, with what works in both editors once. */
export function shortcuts(): Shortcut[] {
  const [sheets, boards] = [of("sch"), of("pcb")];
  const same = (command: string) => {
    const [a, b] = [sheets.get(command), boards.get(command)];
    return a && b && a.name === b.name && a.keys.join() === b.keys.join();
  };
  const list = (all: typeof sheets, where: Shortcut["where"], skip: boolean) =>
    [...all]
      .filter(([command, { keys }]) => keys.length > 0 && !(skip && same(command)))
      .map(([command, own]): Shortcut => ({ ...own, where: same(command) ? "Everywhere" : where }));
  return [...list(sheets, "Schematic", false), ...list(boards, "PCB", true)];
}

/** Those that have every word that was typed. */
export function matching(all: readonly Shortcut[], text: string): Shortcut[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const has = ({ name, keys, where }: Shortcut) => {
    const own = `${name} ${keys.join(" ")} ${t(where)}`.toLowerCase();
    return words.every((word) => own.includes(word));
  };
  return all.filter(has);
}
