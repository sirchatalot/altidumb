// All texts that the interface shows, as the keys of the files in ui/src/languages. The test of the languages uses it.
// `node scripts/texts.mjs` lists what each language doesn't have yet, and what it has too much.

import { readdirSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";

const SOURCE = fileURLToPath(new URL("../ui/src/", import.meta.url));
const LANGUAGES = join(SOURCE, "languages");
/** The functions of menus.ts that make items, and translate their labels. */
const ITEMS = new Set(["item", "menu", "recentMenu"]);

const filesIn = (folder) =>
  readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return filesIn(path);
    return /\.tsx?$/.test(entry.name) ? [path] : [];
  });

/** What an expression says, if it is the same each time: one text, or two if there is a condition. */
function saidBy(node) {
  if (node?.type === "ConditionalExpression") return [...saidBy(node.consequent), ...saidBy(node.alternate)];
  if (node?.type === "Literal" && typeof node.value === "string") return [node.value];
  if (node?.type === "TemplateLiteral" && node.expressions.length === 0) return [node.quasis[0].value.cooked];
  return [];
}

function* calls(node) {
  if (!node || typeof node !== "object") return;
  if (node.type === "CallExpression" && node.callee.type === "Identifier") yield node;
  for (const child of Object.values(node)) yield* calls(child);
}

/** Each text with the first file that it is in. */
export function texts() {
  const found = new Map();
  const add = (text, file) => found.has(text) || found.set(text, file);
  for (const path of filesIn(SOURCE)) {
    const name = path.slice(SOURCE.length);
    if (name === "language.ts") continue;
    for (const { callee, arguments: given } of calls(parseSync(path, readFileSync(path, "utf8")).program)) {
      if (callee.name === "t") saidBy(given[0]).forEach((text) => add(text, name));
      if (callee.name === "plural") add(`${saidBy(given[1])}|${saidBy(given[2])}`, name);
      if (callee.name === "menuLabel" || (name === "menus.ts" && ITEMS.has(callee.name))) {
        saidBy(given[0]).forEach((text) => add(text.replace("&", ""), name));
      }
    }
  }
  const engine = readFileSync(join(LANGUAGES, "engine.txt"), "utf8").split("\n");
  engine.filter((line) => line && !line.startsWith("#")).forEach((line) => add(line, "engine.txt"));
  return found;
}

/** Attributes, properties and functions whose texts the user sees. */
const SHOWN = new Set(["title", "aria-label", "placeholder", "alt", "label", "text", "prompt", "heading"]);
const SHOWING = new Set(["space.choose", "tell", "askYesNo", "askForText", "Error"]);
/** What is the same in every language, or data. The duel is a surprise that has little to read. */
const SAME = /^(Altidumb|https:\/\/\S+|Shift\+\w)$/;
/** Names that new components start with. */
const NAMES = new Set(["commands.tsx: Component", "commands.tsx: PCBCOMPONENT"]);
const WITHOUT_TEXTS = new Set(["DuelView.tsx", "duel.ts", "bench.ts", "renderer.ts", "language.ts"]);

/** Words that stand in the source as they are, in a place where the user sees them. */
export function untranslated() {
  const found = [];
  for (const path of filesIn(SOURCE)) {
    const name = path.slice(SOURCE.length);
    if (WITHOUT_TEXTS.has(name)) continue;
    const source = readFileSync(path, "utf8");
    const look = (node, isShown) => {
      if (!node || typeof node !== "object") return;
      if (Array.isArray(node)) return node.forEach((child) => look(child, isShown));
      const say = (text) => {
        const words = text.replace(/&\w+;/g, "").trim();
        if (/[A-Za-z]{3}/.test(words) && !SAME.test(words)) found.push(`${name}: ${words}`);
      };
      const { type } = node;
      if (type === "JSXText") return say(node.value);
      if (isShown && type === "Literal" && typeof node.value === "string") return say(node.value);
      if (isShown && type === "TemplateLiteral") return say(node.quasis.map((part) => part.value.cooked).join(" "));
      if (type === "ThrowStatement") return look(node.argument, true);
      if (type === "JSXAttribute" || type === "Property") {
        const key = node.name?.name ?? node.key?.name;
        return look(node.value, SHOWN.has(key));
      }
      if (type === "CallExpression" || type === "NewExpression") {
        const { callee } = node;
        const called = source.slice(callee.start, callee.end);
        // What a function is given is shown only if the function shows it.
        look(callee, false);
        return node.arguments.forEach((given, i) => look(given, SHOWING.has(called) && i < 2));
      }
      if (type === "ConditionalExpression") {
        look(node.test, false);
        return [node.consequent, node.alternate].forEach((child) => look(child, isShown));
      }
      const goesOn = ["LogicalExpression", "JSXExpressionContainer", "ArrayExpression"].includes(type);
      Object.values(node).forEach((child) => look(child, isShown && goesOn));
    };
    look(parseSync(path, source).program, false);
  }
  return found.filter((text) => !NAMES.has(text));
}

/** The translations of each language, by its code. */
export const languages = () =>
  new Map(
    readdirSync(LANGUAGES)
      .filter((name) => name.endsWith(".json"))
      .map((name) => [basename(name, ".json"), JSON.parse(readFileSync(join(LANGUAGES, name), "utf8"))]),
  );

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const wanted = texts();
  console.log(`${wanted.size} texts`);
  for (const [code, own] of languages()) {
    const missing = [...wanted.keys()].filter((text) => !(text in own));
    const extra = Object.keys(own).filter((text) => !wanted.has(text));
    console.log(`\n${code}: ${missing.length} missing, ${extra.length} too many`);
    missing.forEach((text) => console.log(`  - ${JSON.stringify(text)} (${wanted.get(text)})`));
    extra.forEach((text) => console.log(`  + ${JSON.stringify(text)}`));
  }
}
