// Lists everything that is part of the program, with its licences: node scripts/licenses.mjs OUT

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const out = process.argv[2];
if (!out) throw new Error("usage: node scripts/licenses.mjs OUT");

/** The licence files in a folder. */
function texts(folder) {
  const names = readdirSync(folder).filter((n) => /^(licen[cs]e|copying|notice|unlicense)/i.test(n));
  const files = names.map((name) => join(folder, name)).filter((path) => /\.(html|rs)$/.test(path) === false);
  return files.flatMap((path) => {
    try {
      return [readFileSync(path, "utf8").replaceAll("\r\n", "\n").trim()];
    } catch {
      return []; // A folder.
    }
  });
}

const metadata = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    maxBuffer: 1 << 28,
    encoding: "utf8",
  }),
);
const own = new Set(metadata.workspace_members);
const crates = metadata.packages
  .filter((p) => !own.has(p.id))
  .map((p) => ({
    name: p.name,
    version: p.version,
    license: p.license ?? "see its licence file",
    source: p.repository ?? `https://crates.io/crates/${p.name}`,
    texts: texts(dirname(p.manifest_path)),
  }));

const lock = JSON.parse(readFileSync("package-lock.json", "utf8"));
const packages = Object.entries(lock.packages)
  .filter(([path, p]) => path && !p.dev && !p.optional && existsSync(path))
  .map(([path, p]) => ({
    name: path.replace(/^.*node_modules\//, ""),
    version: p.version,
    license: p.license ?? "see its licence file",
    source: `https://www.npmjs.com/package/${path.replace(/^.*node_modules\//, "")}`,
    texts: texts(path),
  }));

const all = [...crates, ...packages].sort((a, b) => a.name.localeCompare(b.name));
if (crates.length < 100 || packages.length < 3) throw new Error("something is missing from the list");
const lines = [
  "Altidumb is licensed under MIT or Apache-2.0. It contains or is built with the software below,",
  "some of it only on one system. Source code is at the addresses given.",
  "",
  ...all.map((p) => `${p.name} ${p.version}: ${p.license}\n    ${p.source}`),
  "",
];
// Most texts are the same, so each is there once.
const byText = new Map();
for (const p of all) {
  for (const text of p.texts) byText.set(text, [...(byText.get(text) ?? []), p.name]);
}
for (const [text, names] of byText) {
  lines.push("=".repeat(80), [...new Set(names)].join(", "), "=".repeat(80), "", text, "");
}
writeFileSync(out, lines.join("\n"));
console.log(`${all.length} packages, ${byText.size} licence texts`);
