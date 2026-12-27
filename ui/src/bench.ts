// Measures drawing speed in the real app window: `npm run bench`.

import { invoke } from "@tauri-apps/api/core";
import type { Renderer, View } from "./renderer";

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

export async function benchmark(renderer: Renderer, canvas: HTMLCanvasElement, fit: View, loadMs: number) {
  // Milliseconds between frames while panning and zooming. Shows dropped frames, but can't go
  // below the display's refresh interval.
  const intervals: number[] = [];
  let last = await nextFrame();
  for (let i = 0; i < 480; i++) {
    const t = i / 480;
    const zoom = Math.exp(Math.sin(t * Math.PI * 4) ** 2 * 4);
    const view = { x: Math.sin(t * 20) * 2000, y: Math.cos(t * 17) * 1500, scale: fit.scale * zoom };
    renderer.draw(view);
    const now = await nextFrame();
    intervals.push(now - last);
    last = now;
  }

  // Milliseconds to draw one frame completely, without waiting for the display.
  const drawCost = (scale: number) => {
    const samples: number[] = [];
    for (let i = 0; i < 100; i++) {
      const start = performance.now();
      renderer.draw({ x: i, y: i, scale });
      renderer.finish();
      samples.push(performance.now() - start);
    }
    return summarize(samples);
  };

  // Milliseconds from a pointer position to its preview being drawn, including the trip to Rust.
  // The view stays still, as it does while routing.
  const view = { ...fit, scale: fit.scale * 6 };
  const total: number[] = [];
  const trip: number[] = [];
  let previewShapes = 0;
  for (let i = 0; i < 400; i++) {
    const x = Math.sin(i / 25) * 800;
    const y = Math.cos(i / 31) * 450;
    const start = performance.now();
    const data = await invoke<ArrayBuffer>("preview", { x, y });
    trip.push(performance.now() - start);
    renderer.load("overlay", data);
    renderer.draw(view);
    renderer.finish();
    total.push(performance.now() - start);
    previewShapes += new Uint32Array(data)[5];
    // Real pointer events arrive with gaps between them.
    if (i % 4 === 0) await nextFrame();
  }

  await invoke("finish_benchmark", {
    report: {
      renderer: renderer.description,
      canvas: `${canvas.width} x ${canvas.height}`,
      visible: document.visibilityState,
      boardLoadMs: round(loadMs),
      frameIntervalMs: summarize(intervals),
      drawWholeBoardMs: drawCost(fit.scale),
      drawZoomedInMs: drawCost(fit.scale * 10),
      previewTripMs: summarize(trip),
      previewTotalMs: summarize(total),
      previewShapes: Math.round(previewShapes / 400),
    },
  });
}
