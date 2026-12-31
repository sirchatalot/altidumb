// Optional Nyan Cat overlay that infrequently zips across the window from left to right.

import { useEffect, useState } from "react";
import { nextNyanDelay, nextNyanTop, NYAN_DURATION_MS } from "./nyan";
import { settings } from "./settings";

interface Flight {
  id: number;
  top: number;
}

const RAINBOW = ["#ff2a2a", "#ff9900", "#ffee00", "#33dd22", "#1e90ff", "#7b3fe4"];

/** Original code-drawn pixel-art cat with rainbow trail. */
function NyanSprite() {
  return (
    <svg
      width="168"
      height="54"
      viewBox="0 0 42 14"
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      {/* Wavy rainbow trail */}
      <g className="nyan-trail">
        {RAINBOW.map((fill, i) => (
          <g key={fill} fill={fill}>
            <rect x="0" y={2 + i * 1.6} width="5" height="1.7" />
            <rect x="5" y={2.5 + i * 1.6} width="5" height="1.7" />
            <rect x="10" y={2 + i * 1.6} width="5" height="1.7" />
            <rect x="15" y={2.5 + i * 1.6} width="5" height="1.7" />
          </g>
        ))}
      </g>
      {/* Tail */}
      <rect x="18" y="8" width="2" height="1" fill="#1a1a1a" />
      <rect x="17" y="7" width="2" height="1" fill="#9a9a9a" />
      {/* Feet */}
      <rect x="21" y="11" width="2" height="2" fill="#8c8c8c" />
      <rect x="25" y="11" width="2" height="2" fill="#8c8c8c" />
      <rect x="30" y="11" width="2" height="2" fill="#8c8c8c" />
      <rect x="34" y="11" width="2" height="2" fill="#8c8c8c" />
      {/* Pastry body */}
      <rect x="20" y="2" width="13" height="9" fill="#1a1a1a" />
      <rect x="21" y="3" width="11" height="7" fill="#f3c68f" />
      <rect x="22" y="4" width="9" height="5" fill="#ff8fc7" />
      {/* Sprinkles */}
      <rect x="23" y="5" width="1" height="1" fill="#ff2f92" />
      <rect x="26" y="4" width="1" height="1" fill="#ff2f92" />
      <rect x="28" y="6" width="1" height="1" fill="#ff2f92" />
      <rect x="24" y="7" width="1" height="1" fill="#ff2f92" />
      <rect x="29" y="5" width="1" height="1" fill="#ff2f92" />
      {/* Cat head & ears */}
      <rect x="32" y="3" width="2" height="2" fill="#1a1a1a" />
      <rect x="38" y="3" width="2" height="2" fill="#1a1a1a" />
      <rect x="31" y="4" width="10" height="7" fill="#1a1a1a" />
      <rect x="32" y="5" width="8" height="5" fill="#a2a2a2" />
      <rect x="33" y="4" width="1" height="1" fill="#a2a2a2" />
      <rect x="38" y="4" width="1" height="1" fill="#a2a2a2" />
      {/* Eyes, cheeks, mouth */}
      <rect x="34" y="6" width="1" height="1" fill="#1a1a1a" />
      <rect x="38" y="6" width="1" height="1" fill="#1a1a1a" />
      <rect x="33" y="8" width="1" height="1" fill="#ff8fab" />
      <rect x="39" y="8" width="1" height="1" fill="#ff8fab" />
      <rect x="36" y="8" width="1" height="1" fill="#1a1a1a" />
    </svg>
  );
}

export function NyanCat() {
  const enabled = settings.use().nyanCat;
  const [flight, setFlight] = useState<Flight | null>(null);

  useEffect(() => {
    if (!enabled) {
      setFlight(null);
      return;
    }
    let nextId = 1;
    let waitTimer: ReturnType<typeof setTimeout> | null = null;
    let endTimer: ReturnType<typeof setTimeout> | null = null;
    const scheduleNext = () => {
      waitTimer = setTimeout(() => {
        setFlight({ id: nextId++, top: nextNyanTop() });
        endTimer = setTimeout(() => {
          setFlight(null);
          scheduleNext();
        }, NYAN_DURATION_MS + 100);
      }, nextNyanDelay());
    };
    scheduleNext();
    return () => {
      if (waitTimer !== null) clearTimeout(waitTimer);
      if (endTimer !== null) clearTimeout(endTimer);
    };
  }, [enabled]);

  if (!enabled || !flight) return null;
  return (
    <div
      key={flight.id}
      className="nyan-cat"
      style={{ top: `${flight.top}vh`, animationDuration: `${NYAN_DURATION_MS}ms` }}
      aria-hidden="true"
    >
      <NyanSprite />
    </div>
  );
}
