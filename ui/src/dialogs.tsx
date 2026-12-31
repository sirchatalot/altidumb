import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { api, type Found, type Point } from "./api";
import { active, attempt, dialog, fileName, goTo, searchablePaths } from "./app";
import { clampDialogPosition, clampDialogSize } from "./dialogGeometry";
import type { Space } from "./space";
import { length, parseLength } from "./units";
import { t } from "./language";

const close = () => {
  dialog.value = null;
};

interface DialogProps {
  title: string;
  /** For dialogs with a table. */
  wide?: boolean;
  /** Drag the title bar to move the dialog. A string key remembers its placement per dialog kind. */
  movable?: boolean | string;
  /** Drag the bottom-right corner handle to resize the dialog. */
  resizable?: boolean;
  /** What Enter and OK do. Without it there is only a button to close. */
  accept?: () => void;
  onClose?: () => void;
  /** The main button's name, and any others before Cancel. */
  buttons?: [string, ...ReactNode[]];
  /** What the button is called that closes it. */
  cancel?: string;
  children: ReactNode;
}

const MIN_DIALOG_WIDTH = 420;
const MIN_DIALOG_HEIGHT = 240;

// Remember where the user moved or resized dialogs, keyed per dialog kind.
const savedGeometry = new Map<string, { at?: Point; size?: Point }>();

const geometryKey = (movable?: boolean | string, resizable?: boolean): string | null =>
  typeof movable === "string" ? movable : movable || resizable ? "default" : null;

function applyPosition(box: HTMLDialogElement, x: number, y: number, key: string | null) {
  const [left, top] = clampDialogPosition(
    x,
    y,
    box.offsetWidth,
    box.offsetHeight,
    window.innerWidth,
    window.innerHeight,
  );
  if (key) savedGeometry.set(key, { ...savedGeometry.get(key), at: [left, top] });
  Object.assign(box.style, { margin: "0", inset: `${top}px auto auto ${left}px` });
}

function applySize(box: HTMLDialogElement, width: number, height: number, key: string | null) {
  const rect = box.getBoundingClientRect();
  const [w, h] = clampDialogSize(
    width,
    height,
    rect.left,
    rect.top,
    MIN_DIALOG_WIDTH,
    MIN_DIALOG_HEIGHT,
    window.innerWidth,
    window.innerHeight,
  );
  if (key) savedGeometry.set(key, { ...savedGeometry.get(key), size: [w, h] });
  Object.assign(box.style, { width: `${w}px`, height: `${h}px` });
}

export function Dialog(props: DialogProps) {
  const {
    title,
    wide,
    movable,
    resizable,
    accept,
    onClose = close,
    buttons = [t("OK")],
    cancel = t("Cancel"),
    children,
  } = props;
  const element = useRef<HTMLDialogElement>(null);
  const form = useRef<HTMLFormElement>(null);
  const drag = useRef<Point | null>(null);
  const resize = useRef<{ x: number; y: number; width: number; height: number } | null>(null);
  const key = geometryKey(movable, resizable);
  useEffect(() => {
    const box = element.current!;
    box.showModal();
    const saved = key ? savedGeometry.get(key) : undefined;
    if (resizable && saved?.size) applySize(box, ...saved.size, key);
    if (movable && saved?.at) applyPosition(box, ...saved.at, key);
  }, [key, movable, resizable]);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (accept) accept();
    else onClose();
  };
  const classes = [wide && "wide", resizable && "resizable"].filter(Boolean).join(" ") || undefined;
  return (
    <dialog
      ref={element}
      className={classes}
      onCancel={onClose}
      onKeyDown={(event) => {
        // Fields and buttons do this themselves. After a click beside them, the form wouldn't hear Enter.
        const isField = (event.target as Element).closest("input, select, textarea, button, a") !== null;
        if (event.key === "Enter" && !isField && !event.defaultPrevented) form.current!.requestSubmit();
      }}
    >
      <form ref={form} onSubmit={submit}>
        <h2
          className={movable ? "movable" : undefined}
          onPointerDown={(e) => {
            if (!movable || e.button !== 0) return;
            const box = element.current!.getBoundingClientRect();
            drag.current = [e.clientX - box.left, e.clientY - box.top];
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            if (!drag.current) return;
            applyPosition(element.current!, e.clientX - drag.current[0], e.clientY - drag.current[1], key);
          }}
          onLostPointerCapture={() => (drag.current = null)}
        >{title}</h2>
        {children}
        <footer>
          <button type="submit" className="main">
            {buttons[0]}
          </button>
          {buttons.slice(1)}
          {accept && (
            <button type="button" onClick={onClose}>
              {cancel}
            </button>
          )}
        </footer>
        {resizable && (
          <div
            className="resize-handle"
            aria-hidden="true"
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              const box = element.current!;
              const rect = box.getBoundingClientRect();
              // Anchor top-left before resizing so the dialog grows from the dragged corner.
              applyPosition(box, rect.left, rect.top, key);
              resize.current = { x: e.clientX, y: e.clientY, width: rect.width, height: rect.height };
              e.currentTarget.setPointerCapture(e.pointerId);
            }}
            onPointerMove={(e) => {
              if (!resize.current) return;
              const { x, y, width, height } = resize.current;
              applySize(element.current!, width + (e.clientX - x), height + (e.clientY - y), key);
            }}
            onLostPointerCapture={() => (resize.current = null)}
          />
        )}
      </form>
    </dialog>
  );
}

/** Asks whether to save changes. */
export function askToSave(name: string): Promise<boolean | null> {
  return new Promise((resolve) => {
    const answer = (value: boolean | null) => {
      close();
      resolve(value);
    };
    dialog.value = (
      <Dialog
        title={t("Save Changes")}
        accept={() => answer(true)}
        onClose={() => answer(null)}
        buttons={[t("Yes"), <button key="no" type="button" onClick={() => answer(false)}>{t("No")}</button>]}
      >
        <p>{t("Save changes to {name}?", { name })}</p>
      </Dialog>
    );
  });
}

/** Asks yes or no. */
export function askYesNo(title: string, question: string): Promise<boolean> {
  return new Promise((resolve) => {
    const answer = (value: boolean) => {
      close();
      resolve(value);
    };
    dialog.value = (
      <Dialog title={title} accept={() => answer(true)} onClose={() => answer(false)}>
        <p>{question}</p>
      </Dialog>
    );
  });
}

/** Says something that needs no answer. */
export function tell(title: string, text: string): Promise<void> {
  return new Promise((resolve) => {
    const onClose = () => {
      close();
      resolve();
    };
    dialog.value = (
      <Dialog title={title} onClose={onClose}>
        <p>{text}</p>
      </Dialog>
    );
  });
}

/** Asks for one or more texts. Gives null if the user cancels. */
export function askForText(
  title: string,
  fields: { label: string; text?: string; optional?: boolean }[],
): Promise<string[] | null> {
  return new Promise((resolve) => {
    const answer = (value: string[] | null) => {
      close();
      resolve(value);
    };
    dialog.value = <TextDialog title={title} fields={fields} answer={answer} />;
  });
}

function TextDialog(props: {
  title: string;
  fields: { label: string; text?: string; optional?: boolean }[];
  answer: (texts: string[] | null) => void;
}) {
  const { title, fields, answer } = props;
  const [texts, setTexts] = useState(() => fields.map((f) => f.text ?? ""));
  const accept = () => {
    if (texts.every((text, i) => fields[i].optional || text.trim() !== "")) answer(texts);
  };
  return (
    <Dialog title={title} accept={accept} onClose={() => answer(null)}>
      {fields.map(({ label }, index) => (
        <label key={label}>
          {label}
          <input
            autoFocus={index === 0}
            value={texts[index]}
            onFocus={(event) => event.target.select()}
            onChange={(event) => setTexts(texts.with(index, event.target.value))}
          />
        </label>
      ))}
    </Dialog>
  );
}

/** Asks for one of many names, such as a net's. */
export function JumpDialog(props: { title: string; items: string[]; choose: (item: string) => void }) {
  const { title, items, choose } = props;
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const found = useMemo(() => {
    const wanted = text.toLowerCase();
    const natural = new Intl.Collator(undefined, { numeric: true });
    const starts = (item: string) => (item.toLowerCase().startsWith(wanted) ? 0 : 1);
    return items
      .filter((item) => item.toLowerCase().includes(wanted))
      .sort((a, b) => starts(a) - starts(b) || natural.compare(a, b));
  }, [items, text]);
  const accept = (item = found[at]) => {
    if (item === undefined) return;
    close();
    choose(item);
  };
  return (
    <Dialog title={title} accept={() => accept()}>
      <input
        autoFocus
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setAt(0);
        }}
        onKeyDown={(event) => {
          const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
          if (!step) return;
          event.preventDefault();
          setAt(Math.max(0, Math.min(found.length - 1, at + step)));
        }}
      />
      <ul className="choices">
        {found.slice(0, 500).map((item, index) => (
          <li
            key={`${item}:${index}`}
            className={index === at ? "chosen" : ""}
            ref={(row) => {
              if (index === at) row?.scrollIntoView({ block: "nearest" });
            }}
            onClick={() => setAt(index)}
            onDoubleClick={() => accept(item)}
          >
            {item}
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

export function LocationDialog({ space }: { space: Space }) {
  const units = space.units.value;
  const [x, setX] = useState("0");
  const [y, setY] = useState("0");
  const at: [number | null, number | null] = [parseLength(x, units), parseLength(y, units)];
  const accept = () => {
    if (at[0] === null || at[1] === null) return;
    close();
    space.center(space.fromUser([at[0], at[1]]));
  };
  return (
    <Dialog title={t("Jump To Location")} accept={accept}>
      <label>
        {t("X-Location")}
        <input autoFocus value={x} aria-invalid={at[0] === null} onChange={(e) => setX(e.target.value)} />
      </label>
      <label>
        {t("Y-Location")}
        <input value={y} aria-invalid={at[1] === null} onChange={(e) => setY(e.target.value)} />
      </label>
    </Dialog>
  );
}

export function MeasureDialog(props: { from: Point; to: Point; close: () => void }) {
  const [dx, dy] = [props.to[0] - props.from[0], props.to[1] - props.from[1]];
  const both = (mils: number) => `${length(mils, "mil")} (${length(mils, "mm")})`;
  return (
    <Dialog movable="measure" title={t("Measure Distance")} onClose={props.close}>
      <table>
        <tbody>
          <tr>
            <th>{t("Distance")}</th>
            <td>{both(Math.hypot(dx, dy))}</td>
          </tr>
          <tr>
            <th>{t("X Distance")}</th>
            <td>{both(Math.abs(dx))}</td>
          </tr>
          <tr>
            <th>{t("Y Distance")}</th>
            <td>{both(Math.abs(dy))}</td>
          </tr>
        </tbody>
      </table>
    </Dialog>
  );
}

/** What was found last, and which of it was shown, for Find Next. */
let search: { found: Found[]; at: number } = { found: [], at: -1 };

/** Shows the next of what was found, and after the last one the first. */
export async function findNext() {
  if (search.found.length === 0) {
    dialog.value = <FindDialog />;
    return;
  }
  search.at = (search.at + 1) % search.found.length;
  const { place, object } = search.found[search.at];
  await goTo(place, [object]);
}

export function FindDialog() {
  const here = active.value?.place.path;
  const [text, setText] = useState("");
  const [everywhere, setEverywhere] = useState(true);
  const [found, setFound] = useState<Found[] | null>(null);
  const [searching, setSearching] = useState(false);

  const look = async () => {
    setSearching(true);
    try {
      const found = await api.findText(text, everywhere || !here ? searchablePaths() : [here]);
      search = { found, at: -1 };
      setFound(found);
    } finally {
      setSearching(false);
    }
  };
  const show = (item: Found) => {
    close();
    search.at = found?.indexOf(item) ?? -1;
    attempt(goTo(item.place, [item.object]));
  };
  return (
    <Dialog title={t("Find Text")} accept={() => text && attempt(look())}>
      <label>
        {t("Text To Find")}
        <input autoFocus value={text} onChange={(event) => setText(event.target.value)} />
      </label>
      <label>
        {t("Sheet Scope")}
        <select
          value={everywhere ? "all" : "one"}
          onChange={(event) => setEverywhere(event.target.value === "all")}
        >
          <option value="all">{t("Project and Open Documents")}</option>
          <option value="one">{t("Current Document")}</option>
        </select>
      </label>
      <p className="hint">
        {searching
          ? t("Searching")
          : found
            ? t("{found} found. Double-click one to go there. F3 shows the next.", { found: found.length })
            : t("Use * for any text and ? for any letter.")}
      </p>
      {found && found.length > 0 && (
        <ul className="choices">
          {found.map((item, index) => (
            <li key={index} onDoubleClick={() => show(item)} tabIndex={0}>
              {item.name}
              <small>
                {item.kind}, {fileName(item.place.path)}
              </small>
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}
