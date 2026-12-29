// Finds components by what somebody types.

import type { ListedComponent } from "./api";

/** Everything about a component that is searched, in small letters. */
export function textOf({ name, description, library, parameters }: ListedComponent): string {
  const values = parameters.map(([key, value]) => `${key}=${value}`);
  return [name, description, library.split(/[\\/]/).pop(), ...values].join("\n").toLowerCase();
}

/**
 * Components that have every word somewhere, in their order, but first those whose names begin with what was typed, and
 * then those that have it in their names. A word such as value=10k finds a parameter.
 */
export function search(all: ListedComponent[], texts: string[], typed: string): ListedComponent[] {
  const wanted = typed.trim().toLowerCase();
  if (!wanted) return all;
  const words = wanted.split(/\s+/);
  const ranks: ListedComponent[][] = [[], [], []];
  all.forEach((component, i) => {
    if (!words.every((word) => texts[i].includes(word))) return;
    const name = component.name.toLowerCase();
    ranks[name.startsWith(wanted) ? 0 : words.every((word) => name.includes(word)) ? 1 : 2].push(component);
  });
  return ranks.flat();
}
