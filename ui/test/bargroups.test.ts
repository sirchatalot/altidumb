import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { GROUPS, itemOf, nameOf, shownOf, used } from "../src/bargroups.ts";

const sets = Object.keys(GROUPS) as (keyof typeof GROUPS)[];

test("everything on the Active Bar is in the menus, too, and only once on the bar", () => {
  const commands = readFileSync(new URL("../src/commands.tsx", import.meta.url), "utf8");
  for (const set of sets) {
    const all = GROUPS[set].flat();
    assert.ok(all.length > 20, set);
    assert.equal(new Set(all).size, all.length, set);
    for (const command of all) {
      const item = itemOf(set, command);
      assert.ok(item, `${command} in ${set}`);
      assert.ok(!nameOf(command, item).includes("&"));
      assert.ok(commands.includes(`"${command}"`) || command.startsWith("align."), command);
    }
  }
});

test("a button has the command of its group that was used last", () => {
  const [move, select] = GROUPS.pcb;
  let last: ReadonlySet<string> = new Set();
  assert.equal(shownOf(select, last), "select.inside");
  last = used(select, "select.lasso", last);
  last = used(move, "edit.drag", last);
  assert.deepEqual([shownOf(select, last), shownOf(move, last)], ["select.lasso", "edit.drag"]);
  last = used(select, "select.line", last);
  assert.deepEqual([shownOf(select, last), shownOf(move, last)], ["select.line", "edit.drag"]);
});
