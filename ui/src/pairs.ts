// Finds differential pairs by the names of their nets.

import type { Pair } from "./api.ts";

/** What the two nets of a pair end with, the positive one first. */
const ENDINGS = [
  ["_P", "_N"],
  ["+", "-"],
  ["_H", "_L"],
  ["_DP", "_DM"],
  ["P", "N"],
];

/** Pairs that the names suggest, of nets that aren't in one yet. */
export function pairsByName(nets: string[], pairs: Pair[]): Pair[] {
  const taken = new Set(pairs.flatMap((p) => [p.positive, p.negative]).map((n) => n.toLowerCase()));
  const names = new Set(pairs.map((p) => p.name.toLowerCase()));
  const byName = new Map(nets.map((net) => [net.toLowerCase(), net]));
  const found: Pair[] = [];
  for (const [positive, negative] of ENDINGS) {
    for (const net of nets) {
      const key = net.toLowerCase();
      const start = net.slice(0, -positive.length);
      if (!key.endsWith(positive.toLowerCase()) || start === "" || taken.has(key)) continue;
      const other = byName.get((start + negative).toLowerCase());
      if (!other || taken.has(other.toLowerCase())) continue;
      const name = start.replace(/_$/, "");
      if (names.has(name.toLowerCase())) continue;
      taken.add(key).add(other.toLowerCase());
      names.add(name.toLowerCase());
      found.push({ name, positive: net, negative: other });
    }
  }
  return found;
}
