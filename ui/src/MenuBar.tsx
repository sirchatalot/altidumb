import { useLayoutEffect, useRef, useState } from "react";
import { active, documents } from "./app";
import { commands, run } from "./commands";
import { keysFor } from "./keymap";
import { choose, closeMenu, isUsable, menuSet, openFromBar, openMenu, point, type OpenMenu } from "./menu";
import { bars, splitLabel, type Entry } from "./menus";
import { t } from "./language";

function Label({ text }: { text: string }) {
  const [before, letter, after] = splitLabel(text);
  return (
    <span>
      {before}
      {letter && <u>{letter}</u>}
      {after}
    </span>
  );
}

export function MenuBar() {
  active.use();
  documents.use();
  const open = openMenu.use();
  return (
    <nav className="menu-bar" role="menubar">
      {bars[menuSet()].map((menu, index) => (
        <button
          key={menu.label}
          role="menuitem"
          data-menu={index}
          className={open?.bar === index ? "open" : ""}
          onPointerDown={(event) => {
            event.preventDefault();
            if (open?.bar === index) closeMenu();
            else openFromBar(index);
          }}
          // Once one menu is open, moving along the bar opens the others.
          onPointerEnter={() => {
            if (open && open.bar !== null && open.bar !== index) openFromBar(index);
          }}
        >
          <Label text={menu.label} />
        </button>
      ))}
      {/* As in Altium, at the right end of the bar, whatever is open. */}
      <button className="gear" title={t("Preferences")} aria-label={t("Preferences")} onClick={() => run("tools.preferences")}>
        <Gear />
      </button>
    </nav>
  );
}

/** A wheel with eight teeth. */
function Gear() {
  const teeth = [0, 45, 90, 135, 180, 225, 270, 315];
  return (
    <svg viewBox="-8 -8 16 16">
      {teeth.map((turn) => (
        <rect key={turn} x={-1.3} y={-7} width={2.6} height={3} transform={`rotate(${turn})`} />
      ))}
      <path d="M0-5a5 5 0 1 0 0 10a5 5 0 1 0 0-10zM0-2.2a2.2 2.2 0 1 1 0 4.4a2.2 2.2 0 1 1 0-4.4z" fillRule="evenodd" />
    </svg>
  );
}

/** Draws whichever menu is open, on top of everything. */
export function MenuLayer() {
  const open = openMenu.use();
  if (!open) return null;
  let at = open.at;
  if (!at) {
    const button = document.querySelector(`[data-menu="${open.bar}"]`)?.getBoundingClientRect();
    at = { x: button?.left ?? 0, y: button?.bottom ?? 0 };
  }
  return (
    <div
      className="menu-layer"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) closeMenu();
      }}
      // Lets the pointer reach the menu bar while a menu from it is open.
      style={open.bar === null ? undefined : { top: at.y }}
    >
      <MenuList
        open={open}
        level={0}
        items={open.items}
        at={open.bar === null ? at : { x: at.x, y: 0 }}
      />
    </div>
  );
}

interface ListProps {
  open: OpenMenu;
  level: number;
  items: Entry[];
  at: { x: number; y: number };
}

function MenuList({ open, level, items, at }: ListProps) {
  const list = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState(at);
  const [child, setChild] = useState({ x: 0, y: 0 });
  const chosen = open.path[level];
  const space = active.use();
  const editor = space?.editor ?? "sch";

  // Moves the menu if it would leave the window.
  useLayoutEffect(() => {
    const box = list.current!.getBoundingClientRect();
    const layer = list.current!.closest(".menu-layer")!.getBoundingClientRect();
    setPlace({
      x: Math.max(0, Math.min(at.x, layer.width - box.width - 4)),
      y: Math.max(0, Math.min(at.y, layer.height - box.height - 4)),
    });
  }, [at.x, at.y, items]);

  useLayoutEffect(() => {
    const row = list.current!.querySelector<HTMLElement>(`[data-index="${chosen}"]`);
    if (row) setChild({ x: place.x + row.offsetWidth, y: place.y + row.offsetTop - 5 });
  }, [chosen, place.x, place.y]);

  const item = items[chosen];
  const submenu = item && item !== "-" && open.path.length > level + 1 ? item.items : undefined;
  return (
    <>
      <div ref={list} className="menu" role="menu" style={{ left: place.x, top: place.y }}>
        {items.map((entry, index) => {
          if (entry === "-") return <hr key={index} />;
          const enabled = entry.items ? entry.items.length > 0 : isUsable(entry);
          const command = entry.command ? commands[entry.command] : undefined;
          const keys = entry.command ? keysFor(entry.command, editor) : undefined;
          return (
            <div
              key={index}
              role="menuitem"
              aria-disabled={!enabled}
              data-index={index}
              className={`menu-item${index === chosen ? " chosen" : ""}`}
              onPointerMove={() => point(open, level, index, items)}
              onPointerUp={() => choose(entry)}
            >
              <span className="check">{command?.checked?.(space) ? "\u2713" : ""}</span>
              <Label text={entry.label} />
              <span className="keys">{entry.items ? "\u25b8" : keys}</span>
            </div>
          );
        })}
      </div>
      {submenu && <MenuList open={open} level={level + 1} items={submenu} at={child} />}
    </>
  );
}
