import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { api, type Found, type Point } from "./api";
import { active, attempt, dialog, fileName, goTo, searchablePaths } from "./app";
import type { Space } from "./space";
import { length, parseLength } from "./units";

const close = () => {
  dialog.value = null;
};

interface DialogProps {
  title: string;
  /** What Enter and OK do. Without it there is only a button to close. */
  accept?: () => void;
  onClose?: () => void;
  children: ReactNode;
}

function Dialog({ title, accept, onClose = close, children }: DialogProps) {
  const element = useRef<HTMLDialogElement>(null);
  useEffect(() => element.current!.showModal(), []);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (accept) accept();
    else onClose();
  };
  return (
    <dialog ref={element} onCancel={onClose}>
      <form onSubmit={submit}>
        <h2>{title}</h2>
        {children}
        <footer>
          <button type="submit" className="main">
            OK
          </button>
          {accept && (
            <button type="button" onClick={onClose}>
              Cancel
            </button>
          )}
        </footer>
      </form>
    </dialog>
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
    <Dialog title="Jump To Location" accept={accept}>
      <label>
        X-Location
        <input autoFocus value={x} aria-invalid={at[0] === null} onChange={(e) => setX(e.target.value)} />
      </label>
      <label>
        Y-Location
        <input value={y} aria-invalid={at[1] === null} onChange={(e) => setY(e.target.value)} />
      </label>
    </Dialog>
  );
}

export function MeasureDialog(props: { from: Point; to: Point; close: () => void }) {
  const [dx, dy] = [props.to[0] - props.from[0], props.to[1] - props.from[1]];
  const both = (mils: number) => `${length(mils, "mil")} (${length(mils, "mm")})`;
  return (
    <Dialog title="Measure Distance" onClose={props.close}>
      <table>
        <tbody>
          <tr>
            <th>Distance</th>
            <td>{both(Math.hypot(dx, dy))}</td>
          </tr>
          <tr>
            <th>X Distance</th>
            <td>{both(Math.abs(dx))}</td>
          </tr>
          <tr>
            <th>Y Distance</th>
            <td>{both(Math.abs(dy))}</td>
          </tr>
        </tbody>
      </table>
    </Dialog>
  );
}

export function FindDialog() {
  const here = active.value?.place.path;
  const [text, setText] = useState("");
  const [everywhere, setEverywhere] = useState(true);
  const [found, setFound] = useState<Found[] | null>(null);
  const [searching, setSearching] = useState(false);

  const search = async () => {
    setSearching(true);
    try {
      setFound(await api.findText(text, everywhere || !here ? searchablePaths() : [here]));
    } finally {
      setSearching(false);
    }
  };
  const show = (item: Found) => {
    close();
    attempt(goTo(item.place, [item.object]));
  };
  return (
    <Dialog title="Find Text" accept={() => text && attempt(search())}>
      <label>
        Text To Find
        <input autoFocus value={text} onChange={(event) => setText(event.target.value)} />
      </label>
      <label>
        Sheet Scope
        <select
          value={everywhere ? "all" : "one"}
          onChange={(event) => setEverywhere(event.target.value === "all")}
        >
          <option value="all">Project and Open Documents</option>
          <option value="one">Current Document</option>
        </select>
      </label>
      <p className="hint">
        {searching
          ? "Searching"
          : found
            ? `${found.length} found. Double-click one to go there.`
            : "Use * for any text and ? for any letter."}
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
