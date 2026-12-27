// Measures drawing speed in the real app window: `npm run bench -- FILE`.

import { api, type Point } from "./api";
import { active } from "./app";

const round = (n: number) => Math.round(n * 100) / 100;

function summarize(samples: number[]) {
  const sorted = [...samples].sort((a, b) => a - b);
  const at = (p: number) => round(sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))]);
  return { count: sorted.length, median: at(0.5), p95: at(0.95), p99: at(0.99), max: at(1) };
}

/** The next display refresh. macOS stops these for a hidden window, which would hang the test. */
const nextFrame = () =>
  new Promise<number>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("the window must stay visible")), 3000);
    requestAnimationFrame((time) => {
      clearTimeout(timer);
      resolve(time);
    });
  });

async function measure() {
  while (!active.value?.measuring.renderer) await nextFrame();
  const space = active.value;
  const { renderer, view } = space.measuring;
  space.fit();
  const fit = { ...view };

  // Milliseconds between frames while panning and zooming. Shows dropped frames, but can't go
  // below the display's refresh interval.
  const intervals: number[] = [];
  let last = await nextFrame();
  for (let i = 0; i < 480; i++) {
    const t = i / 480;
    view.scale = fit.scale * Math.exp(Math.sin(t * Math.PI * 4) ** 2 * 4);
    view.x = fit.x + (Math.sin(t * 20) * 600) / fit.scale;
    space.drawNow();
    const now = await nextFrame();
    intervals.push(now - last);
    last = now;
  }

  // Milliseconds to draw one frame completely, without waiting for the display.
  const drawCost = (scale: number) => {
    const samples: number[] = [];
    for (let i = 0; i < 100; i++) {
      const start = performance.now();
      Object.assign(view, fit, { x: fit.x + i, scale });
      space.drawNow();
      renderer.finish();
      samples.push(performance.now() - start);
    }
    return summarize(samples);
  };

  // Milliseconds from a click to the selection being drawn, including both trips to Rust.
  Object.assign(view, fit, { scale: fit.scale * 4 });
  const clicks: number[] = [];
  const shown = space.layers.map((l) => l.id);
  for (let i = 0; i < 200; i++) {
    const at: Point = [fit.x + Math.sin(i / 9) * 1200, fit.y + Math.cos(i / 13) * 700];
    const start = performance.now();
    const [found] = await api.hit(space.place, at, 4 / view.scale, shown);
    await space.select(found ? [found.object] : []);
    space.drawNow();
    renderer.finish();
    clicks.push(performance.now() - start);
    if (i % 4 === 0) await nextFrame();
  }
  return {
    file: space.place.path,
    canvas: `${renderer.canvas.width} x ${renderer.canvas.height}`,
    frameIntervalMs: summarize(intervals),
    drawWholeMs: drawCost(fit.scale),
    drawZoomedInMs: drawCost(fit.scale * 10),
    clickToSelectionMs: summarize(clicks),
  };
}

export async function benchmark() {
  const report = await measure().catch((error) => ({ error: String(error) }));
  await api.finishBenchmark(report);
}
