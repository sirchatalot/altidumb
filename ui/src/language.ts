// Texts in the user's language. The English text is the key, so that code stays readable, and what has no translation
// is shown in English. Names from files, such as those of nets and layers, are never translated.
//
// The language is chosen before anything else is loaded (see main.tsx), so `t` can be used everywhere, also for constants.

/** Codes, and what the languages call themselves. */
export const LANGUAGES = [
  ["en", "English"],
  ["en-AU", "Australian English"],
  ["de", "Deutsch"],
  ["es", "Español"],
  ["fr", "Français"],
  ["pt", "Português (Brasil)"],
  ["uk", "Українська"],
  ["zh", "简体中文"],
  ["ja", "日本語"],
  ["ko", "한국어"],
  ["tok", "toki pona"],
] as const;

export type Language = (typeof LANGUAGES)[number][0];

/** Translations by their English texts. */
export type Texts = Record<string, string>;

type Values = Record<string, string | number>;

let texts: Texts = {};
let current: Language = "en";
let plurals = new Intl.PluralRules("en");
/** What the engine says with something in between, such as a name, by how the English text begins. */
let patterns: { form: RegExp; names: string[]; text: string }[] | null = null;

export const isLanguage = (value: unknown): value is Language => LANGUAGES.some(([code]) => code === value);

/** The first of the system's languages that there are texts for. */
export function systemLanguage(wanted: readonly string[]): Language {
  const codes = wanted.map((name) =>
    /^en-au(?:-|$)/i.test(name) ? "en-AU" : name.toLowerCase().split("-")[0],
  );
  return codes.find(isLanguage) ?? "en";
}

/** Where the browser keeps the user's settings: see settings.ts, which can't be loaded before the language is known. */
export const PREFERENCES = "preferences";

/** The language that the user chose in Preferences, or that of the system. */
export function wantedLanguage(storage: Pick<Storage, "getItem">, system: readonly string[]): Language {
  try {
    const chosen = JSON.parse(storage.getItem(PREFERENCES) ?? "{}")?.language;
    if (isLanguage(chosen)) return chosen;
  } catch {
    // Settings that can't be read count as none.
  }
  return systemLanguage(system);
}

export const language = () => current;

/** Whether choosing `chosen` (or `""` for the system language) differs from the running language. */
export function languageNeedsRestart(
  chosen: Language | "",
  running: Language,
  system: readonly string[],
): boolean {
  return (chosen === "" ? systemLanguage(system) : chosen) !== running;
}

/** Changes the language for all that is asked for afterwards. */
export function speak(code: Language, translations: Texts) {
  current = code;
  texts = translations;
  plurals = new Intl.PluralRules(code);
  patterns = null;
  known.clear();
}

const fill = (text: string, values: Values) =>
  text.replace(/\{(\w+)\}/g, (all, name: string) => (name in values ? String(values[name]) : all));

/** A text in the user's language. `values` replace names in braces: `t("Save changes to {name}?", { name })`. */
export function t(text: string, values?: Values): string {
  const found = texts[text] ?? text;
  return values ? fill(found, values) : found;
}

/**
 * A text that depends on a number, which it calls `{n}`: `plural(count, "{n} object", "{n} objects")`.
 * Its key is both forms with a `|` in between. A translation has as many as its language needs, in the order of `FORMS`.
 */
export function plural(n: number, one: string, others: string, values?: Values): string {
  const translated = texts[`${one}|${others}`]?.split("|");
  const forms = translated ?? [one, others];
  const at = translated ? FORMS[current].indexOf(plurals.select(n)) : n === 1 ? 0 : 1;
  return fill(forms[at] ?? forms[forms.length - 1], { n, ...values });
}

/** Which forms of a word go with numbers, in the order that translations have them. Those left out are like the last. */
export const FORMS: Record<Language, Intl.LDMLPluralRule[]> = {
  en: ["one", "other"],
  "en-AU": ["one", "other"],
  de: ["one", "other"],
  es: ["one", "other"],
  fr: ["one", "other"],
  pt: ["one", "other"],
  uk: ["one", "few", "many"],
  zh: ["other"],
  ja: ["other"],
  ko: ["other"],
  tok: ["other"],
};

/** The parts of an English text with names in braces, for finding it again when they are filled in. */
function pattern(text: string) {
  const names: string[] = [];
  const parts = text.split(/\{(\w*)\}/);
  const form = parts.map((part, i) => {
    if (i % 2 === 0) return part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    names.push(part);
    return "(.*?)";
  });
  return { form: new RegExp(`^${form.join("")}$`, "s"), names };
}

/** What was looked for lately, because lists of messages are drawn again and again. */
const known = new Map<string, string>();

/** A message from the engine, which is always in English, and has names and numbers filled in already. */
export function told(message: string): string {
  if (current === "en") return message;
  const before = texts[message] ?? known.get(message);
  if (before !== undefined) return before;
  if (known.size > 10_000) known.clear();
  const found = filled(message);
  known.set(message, found);
  return found;
}

function filled(message: string): string {
  patterns ??= Object.entries(texts)
    .filter(([english]) => /\{\w*\}/.test(english) && !english.includes("|"))
    // The longest first, because others may begin like them.
    .sort(([a], [b]) => b.length - a.length)
    .map(([english, text]) => ({ ...pattern(english), text }));
  for (const { form, names, text } of patterns) {
    const found = form.exec(message);
    if (!found) continue;
    // What is called {what} is something the engine says too, such as "Pad 1 on Top Layer".
    const own = (name: string, value: string) => (name.startsWith("what") ? told(value) : value);
    return fill(text, Object.fromEntries(names.map((name, i) => [name, own(name, found[i + 1])])));
  }
  return message;
}

/** Sections of properties whose rows are called what the file calls them. */
const FROM_FILES = new Set(["Parameters", "Footprints", "Pins", "Sheet Entries", "Columns"]);

/** What one of the choices for a row of properties is called. Layers and nets have the names that the file gives them. */
export const choiceName = (row: string, choice: string) =>
  (row === "Layer" || row === "Net") && choice !== "No Net" ? choice : t(choice);

/** What a row of properties is called. */
export const rowName = (section: string, row: string) => (FROM_FILES.has(section) ? row : told(row));

/**
 * The label of a menu item, with `&` before the letter that chooses it. The letter is the same in every language, because
 * Altium's documentation and the user's fingers know it. If the translation doesn't have it, it comes after it in brackets.
 */
export function menuLabel(label: string): string {
  const at = label.indexOf("&");
  const english = label.replace("&", "");
  const text = t(english);
  if (at < 0 || text === english) return text === english ? label : text;
  const letter = english[at];
  // One character at a time, because some become two in capitals.
  const own = text.split("").findIndex((character) => character.toUpperCase() === letter.toUpperCase());
  if (own >= 0) return `${text.slice(0, own)}&${text.slice(own)}`;
  const [, name, dots] = /^(.*?)(\.*)$/s.exec(text)!;
  return `${name} (&${letter.toUpperCase()})${dots}`;
}

const files: Record<Exclude<Language, "en">, () => Promise<{ default: Texts }>> = {
  "en-AU": () => import("./languages/en-AU.json"),
  de: () => import("./languages/de.json"),
  es: () => import("./languages/es.json"),
  fr: () => import("./languages/fr.json"),
  pt: () => import("./languages/pt.json"),
  uk: () => import("./languages/uk.json"),
  zh: () => import("./languages/zh.json"),
  ja: () => import("./languages/ja.json"),
  ko: () => import("./languages/ko.json"),
  tok: () => import("./languages/tok.json"),
};

export async function loadLanguage(code: Language) {
  document.documentElement.lang = code;
  speak(code, code === "en" ? {} : (await files[code]()).default);
  document.title = t("Altidumb");
}
