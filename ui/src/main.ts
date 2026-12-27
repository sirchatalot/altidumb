import { invoke } from "@tauri-apps/api/core";
import { benchmark } from "./bench";
import { Renderer, type View } from "./renderer";

const BOARD = { width: 10_000, height: 8_000 };

const canvas = document.querySelector<HTMLCanvasElement>("#canvas")!;
const status = document.querySelector<HTMLElement>("#status")!;
const renderer = new Renderer(canvas);
const view: View = { x: 0, y: 0, scale: 1 };

let drawQueued = false;
function redraw() {
  if (drawQueued) return;
  drawQueued = true;
  requestAnimationFrame(() => {
    drawQueued = false;
    renderer.draw(view);
  });
}

function resize() {
  canvas.width = Math.round(canvas.clientWidth * devicePixelRatio);
  canvas.height = Math.round(canvas.clientHeight * devicePixelRatio);
  redraw();
}

function fit() {
  view.x = view.y = 0;
  view.scale = 0.95 * Math.min(canvas.width / BOARD.width, canvas.height / BOARD.height);
  redraw();
}

/** Board position under a mouse event. Up is positive on the board. */
function toBoard(event: MouseEvent): [number, number] {
  const px = event.offsetX * devicePixelRatio - canvas.width / 2;
  const py = event.offsetY * devicePixelRatio - canvas.height / 2;
  return [view.x + px / view.scale, view.y - py / view.scale];
}

// One request at a time. Positions that arrive meanwhile replace each other, so the preview
// follows the newest one instead of falling behind.
let wanted: [number, number] | null = null;
let asking = false;
async function showPreview(at: [number, number]) {
  wanted = at;
  if (asking) return;
  asking = true;
  try {
    while (wanted) {
      const [x, y] = wanted;
      wanted = null;
      renderer.load("overlay", await invoke<ArrayBuffer>("preview", { x, y }));
      redraw();
    }
  } finally {
    asking = false;
  }
}

// As in Altium: hold the right button to pan, Ctrl and wheel to zoom at the pointer, wheel to
// scroll, Shift and wheel to scroll sideways. A trackpad pinch arrives as Ctrl and wheel.
canvas.addEventListener("pointermove", (event) => {
  if (event.buttons & 2) {
    view.x -= (event.movementX * devicePixelRatio) / view.scale;
    view.y += (event.movementY * devicePixelRatio) / view.scale;
    redraw();
    return;
  }
  const at = toBoard(event);
  status.textContent = `X:${at[0].toFixed(0)}mil  Y:${at[1].toFixed(0)}mil`;
  void showPreview(at);
});
canvas.addEventListener("pointerdown", (event) => canvas.setPointerCapture(event.pointerId));
canvas.addEventListener("contextmenu", (event) => event.preventDefault());
canvas.addEventListener(
  "wheel",
  (event) => {
    event.preventDefault();
    if (event.ctrlKey || event.metaKey) {
      const before = toBoard(event);
      view.scale = Math.min(200, Math.max(0.01, view.scale * Math.exp(-event.deltaY / 200)));
      const after = toBoard(event);
      view.x += before[0] - after[0];
      view.y += before[1] - after[1];
    } else {
      const [dx, dy] = event.shiftKey && !event.deltaX ? [event.deltaY, 0] : [event.deltaX, event.deltaY];
      view.x += (dx * devicePixelRatio) / view.scale;
      view.y -= (dy * devicePixelRatio) / view.scale;
    }
    redraw();
  },
  { passive: false },
);

async function start() {
  resize();
  new ResizeObserver(resize).observe(canvas);
  const began = performance.now();
  renderer.load("board", await invoke<ArrayBuffer>("board_scene"));
  fit();
  renderer.draw(view);
  renderer.finish();
  const loadMs = performance.now() - began;
  status.textContent = "Ready";
  if (await invoke<boolean>("benchmarking")) {
    status.textContent = "Measuring drawing speed";
    await benchmark(renderer, canvas, { ...view }, loadMs);
  }
}

start().catch((error) => {
  status.textContent = `Error: ${error}`;
  void invoke("finish_benchmark", { report: { error: String(error) } });
});
