// Draws the duel of duel.ts: robots of chips, resistors and LEDs.

import { useEffect, useRef, useState } from "react";
import { fight, HEIGHT, HITS, newDuel, WIDTH, winner, type Fighter, type Wish } from "./duel";

type Spot = [number, number];
const FLOOR = HEIGHT - 26;

/** A limb is a resistor: a line with a zigzag in its middle. */
function limb([ax, ay]: Spot, [bx, by]: Spot): string {
  const [dx, dy] = [bx - ax, by - ay];
  const long = Math.hypot(dx, dy) || 1;
  const [nx, ny] = [(-dy / long) * 4, (dx / long) * 4];
  const at = (t: number, side: number) => `${ax + dx * t + nx * side},${ay + dy * t + ny * side}`;
  const teeth = [0.3, 0.38, 0.46, 0.54, 0.62, 0.7].map((t, i) => at(t, i % 2 === 0 ? 1 : -1));
  return [at(0, 0), at(0.25, 0), ...teeth, at(0.75, 0), at(1, 0)].join(" ");
}

function Robot({ fighter, name, color, way }: { fighter: Fighter; name: string; color: string; way: 1 | -1 }) {
  const { x, act, since } = fighter;
  // How far a hit is stretched out: it goes there and back.
  const reach = act === "punch" || act === "kick" ? Math.max(0, Math.sin((Math.PI * since) / HITS[act].takes)) : 0;
  const swing = act === "walk" ? Math.sin(since / 70) * 9 : 0;
  const lean = act === "hurt" ? -12 : act === "down" ? -Math.min(86, since / 4) : reach * 6;
  const punch = act === "punch" ? reach * 34 : 0;
  const kick = act === "kick" ? reach : 0;
  return (
    <g transform={`translate(${x} ${FLOOR}) scale(${way} 1) rotate(${lean})`} stroke={color}>
      <polyline points={limb([-6, -38], [-12 - swing, 0])} />
      <polyline points={limb([6, -38], [12 + swing + kick * 48, -kick * 40])} />
      <polyline points={limb([-13, -74], [-4 + punch * 0.2, -52])} />
      <rect x={-16} y={-84} width={32} height={46} rx={2} fill="#1b1b1b" />
      {[0, 1, 2, 3].map((i) => (
        <path key={i} d={`M-16 ${-78 + i * 11}h-5M16 ${-78 + i * 11}h5`} stroke="#c9c9c9" />
      ))}
      <polyline points={limb([13, -74], [24 + punch, -60])} />
      <rect x={20 + punch} y={-65} width={10} height={10} fill="#d8a200" stroke="none" />
      <circle cx={0} cy={-94} r={9} fill={act === "down" ? "#333" : color} fillOpacity={act === "hurt" ? 1 : 0.6} />
      <text x={0} y={-58} textAnchor="middle" fill="#ddd" stroke="none" fontSize={8} transform={`scale(${way} 1)`}>
        {name}
      </text>
    </g>
  );
}

function Fuse({ x, health, color, name }: { x: number; health: number; color: string; name: string }) {
  return (
    <>
      <rect x={x} y={10} width={150} height={9} fill="#222" stroke="#777" />
      <rect x={x} y={10} width={1.5 * health} height={9} fill={color} />
      <text x={x} y={31} fill="#ddd" fontSize={9}>
        {name}
      </text>
    </>
  );
}

export function DuelView() {
  const [duel, setDuel] = useState(newDuel);
  const held = useRef(new Set<string>());
  useEffect(() => {
    let last = performance.now();
    let frame = 0;
    const draw = (now: number) => {
      // After a pause, such as in a window that was hidden, it goes on where it was.
      const ms = Math.min(50, now - last);
      last = now;
      const has = (key: string) => held.current.has(key);
      const hit = has("a") ? "punch" : has("b") ? "kick" : null;
      const move = (Number(has("ArrowRight")) - Number(has("ArrowLeft"))) as Wish["move"];
      setDuel((before) => {
        // A hit starts it again, once the other one lies there.
        const isOver = winner(before) !== null && before.you.since > 1200 && before.foe.since > 1200;
        return isOver && hit ? newDuel() : fight(before, { move, hit }, ms, Math.random);
      });
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    const watch = (event: KeyboardEvent) => {
      const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
      if (event.type === "keydown") held.current.add(key);
      else held.current.delete(key);
    };
    window.addEventListener("keydown", watch, true);
    window.addEventListener("keyup", watch, true);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("keydown", watch, true);
      window.removeEventListener("keyup", watch, true);
    };
  }, []);
  const won = winner(duel);
  return (
    <>
      <svg className="duel" viewBox={`0 0 ${WIDTH} ${HEIGHT}`}>
        {[0, 1, 2, 3, 4].map((i) => (
          <path key={i} d={`M0 ${50 + i * 22}h${60 + i * 50}l14 14h${WIDTH}`} stroke="#1d5a2c" />
        ))}
        <path d={`M0 ${FLOOR + 2}h${WIDTH}`} stroke="#d8a200" />
        <Fuse x={10} health={duel.you.health} color="#4f7bff" name="SHORTY" />
        <Fuse x={WIDTH - 160} health={duel.foe.health} color="#e23b2e" name="OPEN CIRCUIT" />
        <Robot fighter={duel.you} name="U1" color="#4f7bff" way={1} />
        <Robot fighter={duel.foe} name="U2" color="#e23b2e" way={-1} />
        {won && (
          <text x={WIDTH / 2} y={74} textAnchor="middle" fill="#ffef3a" fontSize={22}>
            {won === "you" ? "FULLY ROUTED" : "SHORTED"}
          </text>
        )}
      </svg>
      <p className="hint">One must route: 2097. Arrows walk, A punches, B kicks. A starts again.</p>
    </>
  );
}
