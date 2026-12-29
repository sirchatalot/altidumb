import assert from "node:assert/strict";
import { test } from "node:test";
import { enter, fight, newDuel, UNLOCKED, WIDTH, winner, type Wish } from "../src/duel.ts";

const arrows = (text: string) =>
  [...text].map((c) => ({ U: "ArrowUp", D: "ArrowDown", L: "ArrowLeft", R: "ArrowRight" })[c] ?? c);
const typed = (keys: string[]) => keys.reduce(enter, 0);

test("only the code opens it", () => {
  assert.equal(typed(arrows("UUDDLRLRba")), UNLOCKED);
  assert.equal(typed(arrows("UUDDLRLRBA")), UNLOCKED, "with Shift or Caps Lock");
  assert.equal(typed(arrows("UUUDDLRLRba")), UNLOCKED, "one Up too many");
  assert.equal(typed(arrows("xUUDUUDDLRLRba")), UNLOCKED, "after a false start");
  assert.notEqual(typed(arrows("UUDDLRLRab")), UNLOCKED);
  assert.notEqual(typed(arrows("UUDDLRRLba")), UNLOCKED);
});

/** The same numbers each time. */
function dice(seed: number) {
  let state = seed;
  return () => ((state = (state * 48271) % 2147483647) / 2147483647);
}

function play(seed: number, plan: (roll: () => number) => Wish) {
  const [roll, own] = [dice(seed), dice(seed + 1)];
  let duel = newDuel();
  let ms = 0;
  while (!winner(duel) && ms < 120_000) {
    duel = fight(duel, plan(own), 16, roll);
    ms += 16;
    for (const { x, health } of [duel.you, duel.foe]) {
      assert.ok(x >= 24 && x <= WIDTH - 24 && health >= 0 && health <= 100);
    }
    assert.ok(duel.foe.x > duel.you.x, "nobody walks through the other");
  }
  return winner(duel);
}

test("a duel ends, and can go either way", () => {
  const results = { you: 0, foe: 0 };
  for (let seed = 1; seed <= 60; seed++) {
    const won = play(seed, (roll) => ({ move: 1, hit: roll() < 0.035 ? (roll() < 0.5 ? "punch" : "kick") : null }));
    assert.ok(won, "it takes less than two minutes");
    results[won]++;
  }
  assert.ok(results.you > 5 && results.foe > 5, JSON.stringify(results));
  // Whoever only stands there loses.
  assert.equal(play(3, () => ({ move: 0, hit: null })), "foe");
});
