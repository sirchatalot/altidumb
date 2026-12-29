// Two robots made of parts settle who gets the last routing channel. A bow to the robot fighting games of the
// nineties. Help, About, and a code that everybody knows open it.

const CODE = ["ArrowUp", "ArrowUp", "ArrowDown", "ArrowDown", "ArrowLeft", "ArrowRight", "ArrowLeft", "ArrowRight", "b", "a"];

/** How far somebody is with the code after another key. It is all there at `UNLOCKED`. */
export function enter(progress: number, key: string): number {
  const typed = key.length === 1 ? key.toLowerCase() : key;
  if (CODE[progress] === typed) return progress + 1;
  // A third Up may be the second one of a new try.
  if (typed === "ArrowUp") return progress === 2 ? 2 : 1;
  return 0;
}
export const UNLOCKED = CODE.length;

export const [WIDTH, HEIGHT] = [420, 190];
type Hit = "punch" | "kick";
export type Act = "stand" | "walk" | Hit | "hurt" | "down";

export interface Fighter {
  x: number;
  health: number;
  act: Act;
  /** Milliseconds since that began. */
  since: number;
}

export interface Duel {
  you: Fighter;
  foe: Fighter;
}

export interface Wish {
  move: -1 | 0 | 1;
  hit: Hit | null;
}

/** How long a hit takes, when it lands, how far it reaches and what it does. */
export const HITS: Record<Hit, { takes: number; lands: number; reach: number; harm: number }> = {
  punch: { takes: 280, lands: 110, reach: 64, harm: 7 },
  kick: { takes: 460, lands: 210, reach: 82, harm: 12 },
};
const HURT = 240;
const SPEED = 0.13;
/** They can't walk through each other. */
const CLOSEST = 46;

export const newDuel = (): Duel => ({
  you: { x: 110, health: 100, act: "stand", since: 0 },
  foe: { x: 310, health: 100, act: "stand", since: 0 },
});

export const winner = ({ you, foe }: Duel): "you" | "foe" | null =>
  foe.health <= 0 ? "you" : you.health <= 0 ? "foe" : null;

const isBusy = ({ act, since }: Fighter) =>
  act === "down" || (act === "hurt" && since < HURT) || ((act === "punch" || act === "kick") && since < HITS[act].takes);

/** What the other robot wants. It isn't very bright, but it means it. */
export function idea({ you, foe }: Duel, ms: number, roll: () => number): Wish {
  const away = foe.x - you.x;
  const eager = ms / 1000;
  if (away > HITS.kick.reach - 6) return { move: roll() < 0.85 ? -1 : 0, hit: null };
  if (roll() < eager * 2.2) return { move: 0, hit: roll() < 0.6 ? "punch" : "kick" };
  return { move: roll() < 0.3 ? 1 : 0, hit: null };
}

function act(fighter: Fighter, { move, hit }: Wish, ms: number): Fighter {
  if (isBusy(fighter)) return { ...fighter, since: fighter.since + ms };
  if (hit) return { ...fighter, act: hit, since: 0 };
  const x = Math.max(24, Math.min(WIDTH - 24, fighter.x + move * SPEED * ms));
  const now = move === 0 ? "stand" : "walk";
  return { ...fighter, x, act: now, since: fighter.act === now ? fighter.since + ms : 0 };
}

/** Whether a hit lands in this step, and what it does to the other one. */
function struck(from: Fighter, before: Fighter, to: Fighter, way: 1 | -1): Fighter {
  if (from.act !== "punch" && from.act !== "kick") return to;
  const { lands, reach, harm } = HITS[from.act];
  const last = before.act === from.act && before.since <= from.since ? before.since : -1;
  const isNow = last < lands && from.since >= lands;
  if (!isNow || Math.abs(from.x - to.x) > reach || to.act === "down") return to;
  const health = Math.max(0, to.health - harm);
  const x = Math.max(24, Math.min(WIDTH - 24, to.x + way * 16));
  return { x, health, act: health === 0 ? "down" : "hurt", since: 0 };
}

/** The duel some milliseconds later. */
export function fight(duel: Duel, wish: Wish, ms: number, roll: () => number): Duel {
  if (winner(duel)) {
    const { you, foe } = duel;
    return { you: { ...you, since: you.since + ms }, foe: { ...foe, since: foe.since + ms } };
  }
  let you = act(duel.you, wish, ms);
  let foe = act(duel.foe, idea(duel, ms, roll), ms);
  if (foe.x - you.x < CLOSEST) {
    you = { ...you, x: Math.min(you.x, duel.you.x) };
    foe = { ...foe, x: Math.max(foe.x, duel.foe.x) };
  }
  return { you: struck(foe, duel.foe, you, -1), foe: struck(you, duel.you, foe, 1) };
}
