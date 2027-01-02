// The drawing of a page, as the canvas has it. After an edit, only what changed is sent.

/** Bytes that a shape takes. */
export const SHAPE_BYTES = 36;
const NEW = 0xffffffff;

/** Draw these edges under the live copper. Its fill covers shared edges inside a custom pad. */
export function triangleEdges(shapes: Uint8Array): Uint8Array {
  const stride = SHAPE_BYTES / 4;
  const values = new Float32Array(shapes.buffer, shapes.byteOffset, shapes.byteLength / 4);
  const words = new Uint32Array(shapes.buffer, shapes.byteOffset, values.length);
  let count = 0;
  for (let i = 0; i < values.length; i += stride) {
    if (values[i + 6] < 0) count++;
  }
  const edges = new Float32Array(3 * count * stride);
  const ids = new Uint32Array(edges.buffer);
  let offset = 0;
  for (let i = 0; i < values.length; i += stride) {
    if (values[i + 6] >= 0) continue;
    for (let j = 0; j < 6; j += 2) {
      const a = i + j;
      const b = i + (j + 2) % 6;
      // A zero-width line. The shader gives it the outline width in screen pixels.
      edges[offset] = (values[a] + values[b]) / 2;
      edges[offset + 1] = (values[a + 1] + values[b + 1]) / 2;
      edges[offset + 2] = (values[b] - values[a]) / 2;
      edges[offset + 3] = (values[b + 1] - values[a + 1]) / 2;
      ids[offset + 7] = 0xffffffff;
      ids[offset + 8] = words[i + 8];
      offset += stride;
    }
  }
  return new Uint8Array(edges.buffer);
}

export interface SceneLayer {
  id: number;
  shapes: Uint8Array;
}

export interface ScenePicture {
  /** The index of the layer that it is under. */
  before: number;
  bounds: [number, number, number, number];
  /** Quarters of a turn counterclockwise. */
  turns: number;
  file: Uint8Array;
}

export interface Scene {
  /** What to ask for changes since. */
  number: number;
  layers: SceneLayer[];
  pictures: ScenePicture[];
}

/** Reads numbers one after the other. */
class Reader {
  private buffer: ArrayBuffer;
  private data: DataView;
  private at: number;
  constructor(buffer: ArrayBuffer, at = 0) {
    this.buffer = buffer;
    this.data = new DataView(buffer);
    this.at = at;
  }
  word = () => this.data.getUint32((this.at += 4) - 4, true);
  float = () => this.data.getFloat32((this.at += 4) - 4, true);
  bytes(length: number): Uint8Array {
    const bytes = new Uint8Array(this.buffer, this.at, length);
    this.at += Math.ceil(length / 4) * 4;
    return bytes;
  }
}

function readPictures(from: Reader): ScenePicture[] {
  return Array.from({ length: from.word() }, () => {
    const before = from.word();
    from.word(); // The object, which only the engine needs.
    const bounds: ScenePicture["bounds"] = [from.float(), from.float(), from.float(), from.float()];
    const turns = from.word();
    return { before, bounds, turns, file: from.bytes(from.word()) };
  });
}

/** Reads what `Scene::encode` in Rust writes. */
export function readScene(buffer: ArrayBuffer, start = 0, number = 0): Scene {
  const from = new Reader(buffer, start);
  const layers = Array.from({ length: from.word() }, () => {
    const id = from.word() | 0;
    return { id, shapes: from.bytes(from.word() * SHAPE_BYTES) };
  });
  return { number, layers, pictures: readPictures(from) };
}

/**
 * Reads the answer of `page_scene`: a number for the drawing, whether it is only what `Scene::encode_since` writes, and
 * the drawing. Layers and pictures that are the same as in the older one are the same objects.
 */
export function updateScene(older: Scene | null, buffer: ArrayBuffer): Scene {
  const from = new Reader(buffer);
  const number = from.word();
  if (from.word() === 0) return readScene(buffer, 8, number);
  // Changes are only sent to those who said what they have.
  const last = older!;
  const layers = Array.from({ length: from.word() }, () => readLayer(from, last));
  const areSame = from.word() !== 0;
  return { number, layers, pictures: areSame ? last.pictures : readPictures(from) };
}

function readLayer(from: Reader, older: Scene): SceneLayer {
  const id = from.word() | 0;
  const before: SceneLayer | undefined = older.layers[from.word()];
  const count = from.word();
  const stretches = Array.from({ length: from.word() }, () => [from.word(), from.word(), from.word()]);
  const [first] = stretches;
  const isWhole = stretches.length === 1 && first[0] === 0 && first[2] === 0;
  if (before && ((isWhole && before.shapes.length === count * SHAPE_BYTES) || count + before.shapes.length === 0)) {
    return before;
  }
  const shapes = new Uint8Array(count * SHAPE_BYTES);
  // All machines that this runs on have the small end first, as the numbers here do.
  const words = new Uint32Array(shapes.buffer);
  let at = 0;
  for (const [start, length, shift] of stretches) {
    const size = length * SHAPE_BYTES;
    if (start === NEW) shapes.set(from.bytes(size), at);
    else shapes.set(before.shapes.subarray(start * SHAPE_BYTES, start * SHAPE_BYTES + size), at);
    if (shift !== 0) {
      const step = SHAPE_BYTES / 4;
      for (let i = at / 4 + step - 1; i < (at + size) / 4; i += step) words[i] += shift;
    }
    at += size;
  }
  return { id, shapes };
}

export type RunKind = "tri" | "box" | "mixed";

/**
 * Splits packed 36-byte shapes into contiguous triangle (`hole < 0`) and box (`hole >= 0`) runs
 * without ever reordering a single shape. Layers with at most 3 runs (typical PCB copper, plane,
 * and mask layers) use the lean 3-vertex triangle and 4-vertex SDF box shaders; interleaved
 * layers (schematics, drag overlays) stay in a single mixed batch to preserve exact painter's order.
 */
export function partitionShapeRuns(shapes: Uint8Array): { kind: RunKind; bytes: Uint8Array }[] {
  const count = shapes.byteLength / SHAPE_BYTES;
  if (count === 0) return [];
  const view = new DataView(shapes.buffer, shapes.byteOffset, shapes.byteLength);
  const runs: { kind: "tri" | "box"; start: number; end: number }[] = [];
  let current: "tri" | "box" = view.getFloat32(24, true) < 0 ? "tri" : "box";
  let runStart = 0;
  for (let i = 1; i < count; i++) {
    const kind: "tri" | "box" = view.getFloat32(i * SHAPE_BYTES + 24, true) < 0 ? "tri" : "box";
    if (kind !== current) {
      runs.push({ kind: current, start: runStart, end: i });
      if (runs.length >= 3) return [{ kind: "mixed", bytes: shapes }];
      current = kind;
      runStart = i;
    }
  }
  runs.push({ kind: current, start: runStart, end: count });
  return runs.map((r) => ({
    kind: r.kind,
    bytes: shapes.subarray(r.start * SHAPE_BYTES, r.end * SHAPE_BYTES),
  }));
}
