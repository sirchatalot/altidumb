// Which menus are open, and what typing does to them.
//
// Pressing P, W quickly has to work even before the P menu has been drawn, so this doesn't depend
// on what is on the screen.

import { active, attempt } from "./app";
import { isEnabled, run } from "./commands";
import { keyName } from "./keys";
import { shortcut } from "./keymap";
import { bars, letterOf, popups, type Entry, type Item, type MenuSet } from "./menus";
import { Signal } from "./signal";
import type { Space } from "./space";

export interface OpenMenu {
  items: Entry[];
  /** Where the menu's corner goes. Null if it hangs from the menu bar. */
  at: { x: number; y: number } | null;
  /** For a menu from the bar, which one. */
  bar: number | null;
  /** The chosen item at each level. Every one but the last has its submenu open. */
  path: number[];
  /** Where the pointer was when a key opened it, until the pointer moves away from there. */
  still?: { x: number; y: number };
}

export const openMenu = new Signal<OpenMenu | null>(null);

const lastPointer = { x: 200, y: 200 };
window.addEventListener("pointermove", (event) => {
  lastPointer.x = event.clientX;
  lastPointer.y = event.clientY;
});

/** Where the pointer was the last time it moved. */
export const lastPlace = () => ({ ...lastPointer });

export const menuSet = (): MenuSet => (active.value ? menuOf(active.value) : "none");

/** The menus of a document, whether it is in front or not. */
export function menuOf(space: Space): Exclude<MenuSet, "none"> {
  if (space.kind === "schematic") return "sch";
  if (space.kind === "board") return "pcb";
  if (space.kind === "drawing") return "draft";
  return space.editor === "sch" ? "schlib" : "pcblib";
}

export function openFromBar(index: number, still?: OpenMenu["still"]) {
  const { items } = bars[menuSet()][index];
  openMenu.value = { items: items ?? [], at: null, bar: index, path: [-1], still };
}

export function openAt(items: Entry[], at: { x: number; y: number }) {
  openMenu.value = { items, at, bar: null, path: [-1], still: { ...lastPointer } };
}

export function closeMenu() {
  openMenu.value = null;
}

/** The items of the innermost open menu. */
function innermost(menu: OpenMenu): Entry[] {
  return menu.path.slice(0, -1).reduce<Entry[]>((items, index) => {
    const item = items[index];
    return item === "-" ? [] : (item.items ?? []);
  }, menu.items);
}

/** Points at an item, opening its submenu if it has one. */
export function point(menu: OpenMenu, level: number, index: number, items: Entry[]) {
  // The menu may have opened under the pointer. A hand that shakes while typing isn't pointing.
  const { still } = menu;
  if (still && Math.hypot(lastPointer.x - still.x, lastPointer.y - still.y) < 12) return;
  if (!still && menu.path[level] === index) return;
  enter(menu, level, index, items);
}

function enter(menu: OpenMenu, level: number, index: number, items: Entry[], still?: OpenMenu["still"]) {
  const item = items[index];
  const path = [...menu.path.slice(0, level), index];
  if (item !== "-" && item.items?.length) path.push(-1);
  // A menu that a key opened can come up under the pointer too.
  openMenu.value = { ...menu, path, still };
}

export function isUsable(item: Item): boolean {
  return item.command === undefined ? item.act !== undefined : isEnabled(item.command);
}

export function choose(item: Item) {
  if (item.items) return;
  if (!isUsable(item)) return;
  closeMenu();
  if (item.act) attempt(Promise.resolve(item.act()));
  else run(item.command!);
}

/** Handles a key while a menu is open. */
function menuKey(menu: OpenMenu, key: string) {
  const items = innermost(menu);
  const level = menu.path.length - 1;
  const at = menu.path[level];
  const step = (by: 1 | -1) => {
    for (let i = 1, next = at; i <= items.length; i++) {
      next = (next + by + items.length) % items.length;
      if (items[next] !== "-") {
        openMenu.value = { ...menu, path: [...menu.path.slice(0, level), next] };
        return;
      }
    }
  };
  const open = (index: number) => {
    const item = items[index];
    if (!item || item === "-") return;
    if (item.items?.length) enter(menu, level, index, items, { ...lastPointer });
    else if (isUsable(item)) choose(item);
    else closeMenu();
  };
  switch (key) {
    case "Esc":
      if (level === 0) closeMenu();
      else openMenu.value = { ...menu, path: menu.path.slice(0, level) };
      return;
    case "Up":
      return step(-1);
    case "Down":
      return step(1);
    case "Enter":
      return open(at);
    case "Right":
    case "Left": {
      const item = items[at];
      if (key === "Right" && item && item !== "-" && item.items) return open(at);
      if (key === "Left" && level > 0) {
        openMenu.value = { ...menu, path: menu.path.slice(0, level) };
        return;
      }
      if (menu.bar === null) return;
      const count = bars[menuSet()].length;
      return openFromBar((menu.bar + (key === "Right" ? 1 : -1) + count) % count);
    }
    default: {
      const index = items.findIndex((item) => item !== "-" && letterOf(item) === key);
      if (index >= 0) open(index);
    }
  }
}

/** Whether an event is meant for a text box or a dialog. */
export function isTyping(event: Event): boolean {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest("dialog, textarea, .route-properties")) return true;
  const field = target.closest("input, select");
  if (!field) return false;
  // Lists and boxes to tick keep the focus after they were used. A letter is a hotkey again then,
  // and must not choose something in the list.
  const isText = field instanceof HTMLInputElement && field.type !== "checkbox";
  return isText || (event instanceof KeyboardEvent && FIELD_KEYS.has(event.key));
}

/** What lists and boxes to tick react to, besides letters. */
const FIELD_KEYS = new Set([" ", "Enter", "Tab", "Escape", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]);

/** Changes to the selection, which make no sense while a tool is asking for a point. */
const SELECTION = /^(edit\.(clear|cut|duplicate|rotate|rotateBack|(far)?(left|right|up|down))|align\..*)$/i;

/** What only changes how things are shown, so it needs no tool to be ready for it. */
const LOOKING = /^(view|panel|grid|jump|connections)\./;

export function handleKey(event: KeyboardEvent) {
  // Outside 3D and tools with their own keypad shortcuts, use ordinary digits.
  const named = keyName(event);
  const key = active.value?.camera ? named : (named?.replace(/Num(?=\d$)/, "") ?? null);
  if (isTyping(event)) {
    const field = event.target as HTMLElement;
    if (key !== "Ctrl+S" || field.closest("dialog")) return;
    // What was typed in a panel is part of what the user wants to save.
    field.blur();
  }
  if (key === null) return;
  // A list would react to the letter as well.
  if (event.target instanceof HTMLSelectElement) event.target.blur();

  if (openMenu.value) {
    event.preventDefault();
    menuKey(openMenu.value, key.replace(/^(Shift|Alt)\+/, ""));
    return;
  }
  const space = active.value;
  const editor = space?.editor ?? "sch";
  const command = shortcut(key, editor);
  if (space?.busy && !(command && LOOKING.test(command))) {
    event.preventDefault();
    // What was meant for the tool must not reach the selection once the tool has ended.
    const isForTool = key === "Backspace" || (command !== undefined && SELECTION.test(command));
    space.later({ key, act: () => handleKey(event), isForTool });
    return;
  }
  if ((named && named !== key && space?.toolKey(named)) || space?.toolKey(key)) {
    event.preventDefault();
    return;
  }
  if (key === "Esc") {
    if (space?.choosing) space.cancelPick();
    else space?.leaveBorder();
    return;
  }
  if (command) {
    event.preventDefault();
    // A second Ctrl+W must not drop the route or wire under the pointer.
    if (space?.choosing && (key === "Ctrl+W" || SELECTION.test(command))) return;
    if (isEnabled(command)) run(command);
    return;
  }
  // A letter alone opens a menu at the pointer. With Alt it opens the one in the menu bar.
  const letter = key.replace(/^Alt\+/, "");
  if (!/^[A-Z]$/.test(letter)) return;
  const inBar = bars[menuSet()].findIndex((menu) => letterOf(menu) === letter);
  if (letter !== key && inBar >= 0) {
    event.preventDefault();
    openFromBar(inBar, { ...lastPointer });
    return;
  }
  const popup = space && letter === key ? popups(editor)[letter] : undefined;
  const items = popup ?? bars[menuSet()][inBar]?.items;
  if (items) {
    event.preventDefault();
    openAt(items, { ...lastPointer });
  }
}
