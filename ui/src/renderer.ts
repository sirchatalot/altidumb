// Draws scenes packed by the `scene` crate with WebGL2.

import type { Look as BoardLook } from "./looks";
import type { Colored, Rect } from "./api";
import {
  partitionShapeRuns,
  triangleEdges,
  readScene,
  SHAPE_BYTES,
  type RunKind,
  type Scene,
  type ScenePicture,
} from "./scene";
import type { Camera, Mesh, Models } from "./solid";
import { Stage } from "./stage";

/** Width of the texture that holds the state of each object. */
const STATE_WIDTH = 2048;

/** How wide the color of a net is on sheets, in mils, as in PDFs that Altium exported. */
const BAND = 50;

export const SELECTED = 1;
export const HIGHLIGHTED = 2;
/** Not drawn, because it is being moved. */
export const HIDDEN = 16;
/** Covered with a pattern, because it breaks a design rule. */
export const VIOLATING = 32;
/** On the net that the pointer is on. */
export const LIVE = 64;

/** Lean shader for filled triangles (polygon pours, planes, stroke glyphs): 3 vertices, no SDF, no discard. */
const TRI_VERTEX = `#version 300 es
layout(location = 0) in vec2 a;
layout(location = 1) in vec2 b;
layout(location = 2) in vec2 c;
layout(location = 4) in vec4 color;
layout(location = 5) in uint object;
uniform vec2 center;
uniform vec2 viewport;
uniform float scale;
uniform float mirror;
uniform highp usampler2D states;
uniform highp sampler2D colors;
uniform bool hasStates;
uniform bool colored;
uniform int live; // 0: normal, 2: hovered net
out vec4 shade;
flat out uint state;
void main() {
  bool real = object < 0xfffffffeu;
  state = real
    ? (hasStates ? texelFetch(states, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0).r : 0u)
    : ${(SELECTED | HIGHLIGHTED) << 2}u | (object == 0xfffffffeu ? ${SELECTED}u : 0u);
  if ((state & ${HIDDEN}u) != 0u || (live > 0 && (state & ${LIVE}u) == 0u)) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }
  shade = color;
  if (colored && real) {
    vec4 own = texelFetch(colors, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0);
    if (own.a > 0.0) shade.rgb = own.rgb;
  }
  vec2 at = ((gl_VertexID == 0 ? a : gl_VertexID == 1 ? b : c) - center) * scale;
  gl_Position = vec4(at * vec2(mirror, 1.0) * 2.0 / viewport, 0.0, 1.0);
}`;

const TRI_FRAGMENT = `#version 300 es
precision highp float;
in vec4 shade;
flat in uint state;
uniform float opacity;
uniform float dim;
uniform bool lit;
uniform bool darken;
uniform int tint;
uniform bool whiten;
uniform bool hasViolations;
uniform highp int live;
uniform float pixels;
out vec4 result;
void main() {
  float alpha = shade.a * opacity;
  vec3 color = shade.rgb;
  if (tint == 1) color = vec3(dot(color, vec3(0.3, 0.5, 0.2)) * 0.45 + 0.08);
  if (tint == 2) color = vec3(0.11);
  if (whiten && (state & ${SELECTED}u) != 0u) color = mix(color, vec3(1.0), 0.65);
  if (hasViolations && (state & ${VIOLATING}u) != 0u) {
    vec2 at = mod(gl_FragCoord.xy / pixels, 14.0) - 7.0;
    float ring = abs(length(at) - 4.5);
    float cross = length(at) < 4.5 ? min(abs(at.x - at.y), abs(at.x + at.y)) * 0.7 : 9.0;
    color = mix(vec3(0.0, 1.0, 0.0), color * 0.6, clamp(min(ring, cross) - 0.2, 0.0, 1.0));
  }
  if (live == 2 && tint == 0) color = mix(color, vec3(1.0), 0.3);
  if (live == 0 && dim > 0.0 && (state & 12u) == 0u && !(lit && (state & ${HIGHLIGHTED}u) != 0u)) {
    if (darken) color *= 1.0 - dim;
    else alpha *= 1.0 - dim;
  }
  result = vec4(color * alpha, alpha);
}`;

/** Analytic SDF shader for tracks, pads, vias, arcs, and rounded boxes: 4 vertices per instance. */
const BOX_VERTEX = `#version 300 es
layout(location = 0) in vec2 a; // center
layout(location = 1) in vec2 b; // half axis along length
layout(location = 2) in vec2 c; // half width and corner radius
layout(location = 3) in float hole; // hole radius
layout(location = 4) in vec4 color;
layout(location = 5) in uint object;
uniform vec2 center;
uniform vec2 viewport;
uniform float scale;
uniform float mirror;
uniform highp usampler2D states;
uniform highp sampler2D colors;
uniform bool hasStates;
uniform bool colored;
uniform int live;   // 0: normal, 1: rim around hovered net, 2: hovered net
uniform float rim;  // rim width in device pixels
out vec2 local;
out vec4 shade;
flat out vec4 box; // half size, corner radius and hole radius
flat out uint state;
void main() {
  bool real = object < 0xfffffffeu;
  state = real
    ? (hasStates ? texelFetch(states, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0).r : 0u)
    : ${(SELECTED | HIGHLIGHTED) << 2}u | (object == 0xfffffffeu ? ${SELECTED}u : 0u);
  if ((state & ${HIDDEN}u) != 0u || (live > 0 && (state & ${LIVE}u) == 0u)) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }
  shade = color;
  if (colored && real) {
    vec4 own = texelFetch(colors, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0);
    if (own.a > 0.0) shade.rgb = own.rgb;
  }
  float halfLength = length(b);
  vec2 along = halfLength > 0.0 ? b / halfLength : vec2(1.0, 0.0);
  vec2 trueSize = vec2(halfLength, c.x) * scale;
  // Lines thinner than a pixel stay a pixel wide but fade, so they don't flicker or vanish.
  vec2 size = max(trueSize, vec2(0.5));
  shade.a *= clamp(trueSize.y / 0.5, 0.45, 1.0);
  float corner = min(c.y * scale, min(size.x, size.y));
  if (live == 1) {
    if (c.x == 0.0) {
      size = trueSize;
      shade.a = 1.0;
    }
    size += rim;
    corner += rim;
  }
  box = vec4(size, corner, hole * scale);
  vec2 unit = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
  local = unit * (size + 1.0);
  vec2 at = (a - center) * scale + along * local.x + vec2(-along.y, along.x) * local.y;
  gl_Position = vec4(at * vec2(mirror, 1.0) * 2.0 / viewport, 0.0, 1.0);
}`;

const BOX_FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
in vec4 shade;
flat in vec4 box;
flat in uint state;
uniform float opacity;
uniform float dim;
uniform bool lit;
uniform bool darken;
uniform int tint;
uniform bool whiten;
uniform bool hasViolations;
uniform highp int live;
uniform float pixels;
out vec4 result;
void main() {
  vec2 q = abs(local) - box.xy + box.z;
  float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - box.z;
  if (box.w > 0.0) edge = max(edge, box.w - length(local));
  float alpha = shade.a * opacity * clamp(0.5 - edge, 0.0, 1.0);
  if (alpha <= 0.0) discard;
  vec3 color = shade.rgb;
  if (tint == 1) color = vec3(dot(color, vec3(0.3, 0.5, 0.2)) * 0.45 + 0.08);
  if (tint == 2) color = vec3(0.11);
  if (whiten && (state & ${SELECTED}u) != 0u) color = mix(color, vec3(1.0), 0.65);
  if (hasViolations && (state & ${VIOLATING}u) != 0u) {
    vec2 at = mod(gl_FragCoord.xy / pixels, 14.0) - 7.0;
    float ring = abs(length(at) - 4.5);
    float cross = length(at) < 4.5 ? min(abs(at.x - at.y), abs(at.x + at.y)) * 0.7 : 9.0;
    color = mix(vec3(0.0, 1.0, 0.0), color * 0.6, clamp(min(ring, cross) - 0.2, 0.0, 1.0));
  }
  if (live == 1) color = vec3(1.0);
  if (live == 2 && tint == 0) color = mix(color, vec3(1.0), 0.3);
  if (live == 0 && dim > 0.0 && (state & 12u) == 0u && !(lit && (state & ${HIGHLIGHTED}u) != 0u)) {
    if (darken) color *= 1.0 - dim;
    else alpha *= 1.0 - dim;
  }
  result = vec4(color * alpha, alpha);
}`;

/** Unified shader for layers that interleave triangles and boxes (schematics, overlays), keeping exact painter's order. */
const SHAPE_VERTEX = `#version 300 es
layout(location = 0) in vec2 a; // center of a box, or first point of a triangle
layout(location = 1) in vec2 b; // from the center to one end, or second point
layout(location = 2) in vec2 c; // half width and corner radius, or third point
layout(location = 3) in float hole; // radius, or negative for a triangle
layout(location = 4) in vec4 color;
layout(location = 5) in uint object;
uniform vec2 center;
uniform vec2 viewport;
uniform float scale;
uniform float mirror;
uniform highp usampler2D states;
uniform highp sampler2D colors;
uniform bool hasStates;
uniform bool colored;
uniform int live;   // 0: normal, 1: rim around hovered net, 2: hovered net
uniform float rim;  // rim width in device pixels
out vec2 local;
out vec4 shade;
flat out vec4 box; // half size, corner radius and hole radius, or zeros for a triangle
flat out uint state;
void main() {
  bool real = object < 0xfffffffeu;
  state = real
    ? (hasStates ? texelFetch(states, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0).r : 0u)
    : ${(SELECTED | HIGHLIGHTED) << 2}u | (object == 0xfffffffeu ? ${SELECTED}u : 0u);
  if ((state & ${HIDDEN}u) != 0u || (live > 0 && ((state & ${LIVE}u) == 0u || (live == 1 && hole < 0.0)))) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }
  shade = color;
  if (colored && real) {
    vec4 own = texelFetch(colors, ivec2(object % ${STATE_WIDTH}u, object / ${STATE_WIDTH}u), 0);
    if (own.a > 0.0) shade.rgb = own.rgb;
  }
  vec2 at;
  if (hole < 0.0) {
    at = ((gl_VertexID == 0 ? a : gl_VertexID == 1 ? b : c) - center) * scale;
    box = vec4(0.0);
    local = vec2(0.0);
  } else {
    float halfLength = length(b);
    vec2 along = halfLength > 0.0 ? b / halfLength : vec2(1.0, 0.0);
    vec2 trueSize = vec2(halfLength, c.x) * scale;
    vec2 size = max(trueSize, vec2(0.5));
    shade.a *= clamp(trueSize.y / 0.5, 0.45, 1.0);
    float corner = min(c.y * scale, min(size.x, size.y));
    if (live == 1) {
      size += rim;
      corner += rim;
    }
    box = vec4(size, corner, hole * scale);
    vec2 unit = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
    local = unit * (size + 1.0);
    at = (a - center) * scale + along * local.x + vec2(-along.y, along.x) * local.y;
  }
  gl_Position = vec4(at * vec2(mirror, 1.0) * 2.0 / viewport, 0.0, 1.0);
}`;

const SHAPE_FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
in vec4 shade;
flat in vec4 box;
flat in uint state;
uniform float opacity;
uniform float dim;
uniform bool lit;
uniform bool darken;
uniform int tint;
uniform bool whiten;
uniform bool hasViolations;
uniform highp int live;
uniform float pixels;
out vec4 result;
void main() {
  float alpha = shade.a * opacity;
  if (box.x > 0.0) {
    vec2 q = abs(local) - box.xy + box.z;
    float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - box.z;
    if (box.w > 0.0) edge = max(edge, box.w - length(local));
    alpha *= clamp(0.5 - edge, 0.0, 1.0);
  }
  if (alpha <= 0.0) discard;
  vec3 color = shade.rgb;
  if (tint == 1) color = vec3(dot(color, vec3(0.3, 0.5, 0.2)) * 0.45 + 0.08);
  if (tint == 2) color = vec3(0.11);
  if (whiten && (state & ${SELECTED}u) != 0u) color = mix(color, vec3(1.0), 0.65);
  if (hasViolations && (state & ${VIOLATING}u) != 0u) {
    vec2 at = mod(gl_FragCoord.xy / pixels, 14.0) - 7.0;
    float ring = abs(length(at) - 4.5);
    float cross = length(at) < 4.5 ? min(abs(at.x - at.y), abs(at.x + at.y)) * 0.7 : 9.0;
    color = mix(vec3(0.0, 1.0, 0.0), color * 0.6, clamp(min(ring, cross) - 0.2, 0.0, 1.0));
  }
  if (live == 1) color = vec3(1.0);
  if (live == 2 && tint == 0) color = mix(color, vec3(1.0), 0.3);
  if (live == 0 && dim > 0.0 && (state & 12u) == 0u && !(lit && (state & ${HIGHLIGHTED}u) != 0u)) {
    if (darken) color *= 1.0 - dim;
    else alpha *= 1.0 - dim;
  }
  result = vec4(color * alpha, alpha);
}`;

const PICTURE_VERTEX = `#version 300 es
uniform vec2 center;
uniform vec2 viewport;
uniform float scale;
uniform float mirror;
uniform vec4 bounds;
out vec2 uv;
void main() {
  uv = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  vec2 at = (mix(bounds.xy, bounds.zw, uv) - center) * scale;
  gl_Position = vec4(at * vec2(mirror, 1.0) * 2.0 / viewport, 0.0, 1.0);
}`;

const PICTURE_FRAGMENT = `#version 300 es
precision highp float;
in vec2 uv;
uniform sampler2D picture;
uniform vec2 turn; // the cosine and the sine of how far it is turned
out vec4 result;
void main() {
  vec2 from = uv - 0.5;
  vec2 at = vec2(from.x * turn.x + from.y * turn.y, from.y * turn.x - from.x * turn.y) + 0.5;
  vec4 color = texture(picture, vec2(at.x, 1.0 - at.y));
  result = vec4(color.rgb * color.a, color.a);
}`;

// Lines or dots one device pixel wide, fading out as they get close together.
const GRID_FRAGMENT = `#version 300 es
precision highp float;
in vec2 uv;
uniform vec4 bounds;
uniform vec2 offset; // of the grid's lines from the scene's origin
uniform vec2 gridStep;
uniform float multiplier;
uniform float scale;
uniform int fineStyle;   // 0 none, 1 lines, 2 dots
uniform int coarseStyle; // 0 none, 1 lines, 2 dots
uniform vec4 color;
uniform vec4 coarseColor;
out vec4 result;
float gridLevel(vec2 at, vec2 pitch, int style) {
  if (style == 0) return 0.0;
  vec2 away = abs(fract(at / pitch + 0.5) - 0.5) * pitch * scale;
  float dense = min(pitch.x, pitch.y) * scale;
  float visible = clamp((dense - 5.0) / 15.0, 0.0, 1.0);
  if (style == 2) {
    return clamp(1.2 - max(away.x, away.y), 0.0, 1.0) * visible;
  }
  return clamp(1.0 - min(away.x, away.y), 0.0, 1.0) * visible;
}
void main() {
  vec2 at = mix(bounds.xy, bounds.zw, uv) - offset;
  float fa = gridLevel(at, gridStep, fineStyle) * color.a;
  float ca = gridLevel(at, gridStep * multiplier, coarseStyle) * coarseColor.a;
  if (fa <= 0.0 && ca <= 0.0) discard;
  vec3 rgb = mix(color.rgb * fa, coarseColor.rgb * ca, step(fa, ca));
  float alpha = max(fa, ca);
  result = vec4(rgb, alpha);
}`;

export interface View {
  /** Middle of the screen, relative to the scene's origin. */
  x: number;
  y: number;
  /** Device pixels per mil. */
  scale: number;
  /** Seen from below, as after flipping a board. */
  mirrored: boolean;
}

export interface LayerStyle {
  id: number;
  opacity: number;
  /** 0: own color, 1: gray, 2: one dark color. */
  tint: 0 | 1 | 2;
  /** Whether objects have the colors of their nets. */
  colored: boolean;
  /** Whether what is highlighted fades here like everything else. */
  unlit?: boolean;
  /** Whether nothing fades here. */
  bright?: boolean;
  /** Whether the net under the pointer lights up here. */
  live?: boolean;
}

export interface Grid {
  /** Drawn just above this layer, or below everything if there is no such layer. */
  above: number | null;
  /** Drawn inside this area, or everywhere. */
  area: Rect | null;
  offset: [number, number];
  pitch: number;
  /** Optional vertical pitch when Step Y differs from Step X. */
  pitchY?: number;
  /** Fine and coarse display styles ("dots", "lines", or "none"). */
  fine?: "dots" | "lines" | "none";
  coarse?: "dots" | "lines" | "none";
  multiplier?: number;
  /** Red, green, blue and opacity, from 0 to 1. */
  color: [number, number, number, number];
  coarseColor?: [number, number, number, number];
}

export interface Look {
  background: [number, number, number];
  grid: Grid | null;
  /** How far to fade what isn't highlighted, from 0 to 1. */
  dim: number;
  /** Whether this is a board: selected objects turn white, and what fades turns black. */
  whiten: boolean;
  /** How wide the rim around the net under the pointer is, in pixels on the page. None if there is no such net. */
  rim?: number;
}

interface Batch {
  count: number;
  vertices: WebGLVertexArrayObject;
  buffer: WebGLBuffer;
}

interface ShapeRun {
  kind: RunKind;
  batch: Batch;
}

interface LayerBatch {
  id: number;
  runs: ShapeRun[];
  /** Source packed bytes, kept for building tiny per-net live hover subsets without redrawing the whole layer. */
  raw?: Uint8Array;
  edges?: LayerBatch;
}

interface Picture {
  before: number;
  bounds: Rect;
  turns: number;
  texture: WebGLTexture;
}

function sameNumbers(a: readonly number[], b: readonly number[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

export class Renderer {
  private gl: WebGL2RenderingContext;
  private triProgram: Program;
  private boxProgram: Program;
  private shapeProgram: Program;
  private pictureProgram: Program;
  private gridProgram: Program;
  private batches: LayerBatch[] = [];
  private batchesById = new Map<number, { batch: LayerBatch; index: number }>();
  private pictures: Picture[] = [];
  private loaded: Scene | null = null;
  private overlay: LayerBatch;
  private lastOverlay = new Uint8Array(0);
  /** Behind wires, in the colors of their nets. */
  private bands: LayerBatch;
  private states: WebGLTexture;
  private stateData = new Uint8Array(STATE_WIDTH);
  private stateRows = 0;
  private hasStates = false;
  private hasViolations = false;
  private prevSelected: readonly number[] = [];
  private prevHighlighted: readonly number[] = [];
  private prevHidden: readonly number[] = [];
  private prevViolating: readonly number[] = [];
  private liveObjects: readonly number[] = [];
  private liveBatches = new Map<number, LayerBatch>();
  private liveDirty = false;
  /** Colors that objects have instead of their own. */
  private colors: WebGLTexture;
  private isColored = false;
  /** Version counters for invalidating cached 3D model instance selection colors. */
  private sceneVersion = 0;
  private statesVersion = 0;
  /** For boards in space, once one is shown. */
  private stage: Stage | null = null;
  /** Called when something finishes loading and the picture should be redrawn. */
  onLoad: () => void = () => {};

  constructor(readonly canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false, stencil: true });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;
    this.triProgram = new Program(gl, TRI_VERTEX, TRI_FRAGMENT);
    this.boxProgram = new Program(gl, BOX_VERTEX, BOX_FRAGMENT);
    this.shapeProgram = new Program(gl, SHAPE_VERTEX, SHAPE_FRAGMENT);
    this.pictureProgram = new Program(gl, PICTURE_VERTEX, PICTURE_FRAGMENT);
    this.gridProgram = new Program(gl, PICTURE_VERTEX, GRID_FRAGMENT);
    this.overlay = { id: 0, runs: [] };
    this.bands = { id: 0, runs: [] };
    this.states = this.createTexture(gl.NEAREST);
    this.uploadStates();
    this.colors = this.createTexture(gl.NEAREST);
    this.setColors([]);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  }

  /** Frees the graphics memory now. Browsers allow only a few canvases to hold on to theirs. */
  dispose() {
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
  }

  /** Shows a drawing. What it has in common with the last one stays on the graphics card. */
  load(scene: Scene) {
    const { gl } = this;
    const last = new Map(this.loaded?.layers.map((layer, i) => [layer, this.batches[i]]));
    const batches = scene.layers.map((layer) => {
      const existing = last.get(layer);
      if (existing) {
        last.delete(layer);
        return existing;
      }
      const batch: LayerBatch = { id: layer.id, runs: [], raw: layer.shapes };
      this.fillRuns(batch, layer.shapes, gl.STATIC_DRAW);
      return batch;
    });
    for (const batch of last.values()) this.deleteLayerBatch(batch);
    this.batches = batches;
    this.batchesById = new Map(batches.map((batch, index) => [batch.id, { batch, index }]));
    this.sceneVersion++;
    if (this.liveObjects.length > 0) this.liveDirty = true;
    const { pictures } = scene;
    const areNew = pictures !== this.loaded?.pictures;
    this.loaded = scene;
    if (!areNew) return;
    for (const picture of this.pictures) gl.deleteTexture(picture.texture);
    this.pictures = [];
    for (const picture of pictures) void this.loadPicture(picture, pictures);
  }

  private async loadPicture({ before, bounds, turns, file }: ScenePicture, all: ScenePicture[]) {
    const { gl } = this;
    let image: ImageBitmap;
    try {
      image = await createImageBitmap(new Blob([file as BlobPart]), { premultiplyAlpha: "none" });
    } catch {
      return; // A kind of picture that can't be shown.
    }
    // Others may be on show by now.
    if (gl.isContextLost() || this.loaded?.pictures !== all) return;
    const texture = this.createTexture(gl.LINEAR_MIPMAP_LINEAR);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    this.pictures.push({ before, bounds, turns, texture });
    this.onLoad();
  }

  /** Sets which objects are selected, highlighted and hidden. */
  setStates(
    selected: readonly number[],
    highlighted: readonly number[],
    hidden: readonly number[] = [],
    violating: readonly number[] = [],
    live: readonly number[] = [],
  ) {
    const nonLiveChanged =
      !sameNumbers(selected, this.prevSelected) ||
      !sameNumbers(highlighted, this.prevHighlighted) ||
      !sameNumbers(hidden, this.prevHidden) ||
      !sameNumbers(violating, this.prevViolating);
    const liveChanged = !sameNumbers(live, this.liveObjects);
    if (!nonLiveChanged && !liveChanged && this.stateRows > 0) return;
    this.prevSelected = [...selected];
    this.prevHighlighted = [...highlighted];
    this.prevHidden = [...hidden];
    this.prevViolating = [...violating];
    this.liveObjects = [...live];
    this.hasViolations = violating.length > 0;
    this.hasStates =
      selected.length > 0 ||
      highlighted.length > 0 ||
      hidden.length > 0 ||
      violating.length > 0 ||
      live.length > 0;
    if (nonLiveChanged) this.statesVersion++;
    if (liveChanged) this.liveDirty = true;

    const last = (list: readonly number[]) => list.reduce((a, b) => Math.max(a, b), 0);
    const size = Math.max(...[selected, highlighted, hidden, violating, live].map(last)) + 1;
    const rows = Math.ceil(size / STATE_WIDTH);
    if (this.stateData.length < rows * STATE_WIDTH) {
      this.stateData = new Uint8Array(rows * STATE_WIDTH);
    } else {
      this.stateData.fill(0);
    }
    for (const object of selected) this.stateData[object] |= SELECTED;
    for (const object of highlighted) this.stateData[object] |= HIGHLIGHTED;
    for (const object of hidden) this.stateData[object] |= HIDDEN;
    for (const object of violating) this.stateData[object] |= VIOLATING;
    for (const object of live) this.stateData[object] |= LIVE;
    this.uploadStates();
  }

  /** Gives objects other colors, instead of those that were given before. */
  setColors(colored: readonly Colored[]) {
    const { gl } = this;
    const last = Math.max(0, ...colored.map((c) => c.objects.reduce((a, b) => Math.max(a, b), 0)));
    const rows = Math.ceil((last + 1) / STATE_WIDTH);
    const data = new Uint8Array(rows * STATE_WIDTH * 4);
    const bands = new Lines();
    for (const { color, objects, lines } of colored) {
      for (const object of objects) data.set([...color, 255], object * 4);
      for (const [a, b, c, d] of lines) bands.line([a, b], [c, d], BAND, [...color, 255]);
    }
    this.isColored = colored.length > 0;
    this.fillRuns(this.bands, bands.pack());
    gl.bindTexture(gl.TEXTURE_2D, this.colors);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, STATE_WIDTH, rows, 0, gl.RGBA, gl.UNSIGNED_BYTE, data);
  }

  private uploadStates() {
    const { gl } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.states);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    const rows = this.stateData.length / STATE_WIDTH;
    const { R8UI, RED_INTEGER, UNSIGNED_BYTE, TEXTURE_2D } = gl;
    if (rows === this.stateRows) {
      gl.texSubImage2D(TEXTURE_2D, 0, 0, 0, STATE_WIDTH, rows, RED_INTEGER, UNSIGNED_BYTE, this.stateData);
    } else {
      gl.texImage2D(TEXTURE_2D, 0, R8UI, STATE_WIDTH, rows, 0, RED_INTEGER, UNSIGNED_BYTE, this.stateData);
      this.stateRows = rows;
    }
  }

  /** Sets shapes drawn on top of everything. Skips GPU upload if bytes are unchanged. */
  setOverlay(shapes: Uint8Array) {
    if (shapes.byteLength === this.lastOverlay.byteLength) {
      let same = true;
      for (let i = 0; i < shapes.byteLength; i++) {
        if (shapes[i] !== this.lastOverlay[i]) {
          same = false;
          break;
        }
      }
      if (same) return;
    }
    this.lastOverlay = shapes.slice();
    this.fillRuns(this.overlay, shapes);
  }

  private fill(batch: Batch, shapes: Uint8Array, use: number = this.gl.STREAM_DRAW) {
    const { gl } = this;
    batch.count = shapes.byteLength / SHAPE_BYTES;
    gl.bindBuffer(gl.ARRAY_BUFFER, batch.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, shapes, use);
  }

  private fillRuns(layer: LayerBatch, shapes: Uint8Array, use: number = this.gl.STREAM_DRAW) {
    const parts = partitionShapeRuns(shapes);
    while (layer.runs.length > parts.length) {
      const dropped = layer.runs.pop()!;
      this.deleteBatch(dropped.batch);
    }
    for (let i = 0; i < parts.length; i++) {
      let run = layer.runs[i];
      if (!run) {
        run = { kind: parts[i].kind, batch: this.createBatch() };
        layer.runs.push(run);
      } else {
        run.kind = parts[i].kind;
      }
      this.fill(run.batch, parts[i].bytes, use);
    }
  }

  /** Rebuilds the tiny subset of shapes belonging to the hovered net so live highlighting never redraws entire layers. */
  private ensureLiveBatches() {
    if (!this.liveDirty) return;
    this.liveDirty = false;
    for (const batch of this.liveBatches.values()) this.deleteLayerBatch(batch);
    this.liveBatches.clear();
    if (this.liveObjects.length === 0) return;
    const wanted = new Set(this.liveObjects);
    for (const layer of this.batches) {
      const raw = layer.raw;
      if (!raw || raw.byteLength === 0) continue;
      const view = new DataView(raw.buffer, raw.byteOffset, raw.byteLength);
      const count = raw.byteLength / SHAPE_BYTES;
      const hits: number[] = [];
      for (let i = 0; i < count; i++) {
        if (wanted.has(view.getUint32(i * SHAPE_BYTES + 32, true))) hits.push(i);
      }
      if (hits.length === 0) continue;
      const subset = new Uint8Array(hits.length * SHAPE_BYTES);
      for (let k = 0; k < hits.length; k++) {
        const at = hits[k] * SHAPE_BYTES;
        subset.set(raw.subarray(at, at + SHAPE_BYTES), k * SHAPE_BYTES);
      }
      const batch: LayerBatch = { id: layer.id, runs: [] };
      this.fillRuns(batch, subset, this.gl.DYNAMIC_DRAW);
      const edges = triangleEdges(subset);
      if (edges.length) {
        batch.edges = { id: layer.id, runs: [] };
        this.fillRuns(batch.edges, edges, this.gl.DYNAMIC_DRAW);
      }
      this.liveBatches.set(layer.id, batch);
    }
  }

  /** Draws the layers in the order given directly onto the MSAA canvas. */
  draw(view: View, layers: readonly LayerStyle[], look: Look) {
    const { gl, canvas } = this;
    const { width, height } = canvas;
    if (width === 0 || height === 0) return;

    if (look.rim && this.liveObjects.length > 0) this.ensureLiveBatches();

    gl.viewport(0, 0, width, height);
    gl.clearColor(...look.background, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);

    if (look.grid?.above === null) this.drawGrid(view, look.grid, width, height);
    const shared = this.prepareShapePass(view, look, width, height);
    const byId = this.batchesById;
    const drawLive = Boolean(look.rim && this.liveObjects.length > 0 && this.liveBatches.size > 0);
    for (const style of layers) {
      const found = byId.get(style.id);
      if (!found) continue;
      if (this.pictures.length > 0 && this.drawPictures(view, found.index, width, height)) {
        shared.dirty = true;
      }
      const layerLook = style.bright ? { ...look, dim: 0 } : look;
      this.drawRunsInPass(found.batch, style, layerLook, 0, shared);
      if (drawLive && style.live) {
        const subset = this.liveBatches.get(style.id);
        if (subset) {
          if (style.id === 85) {
            // Ratsnest lines highlight white at normal width instead of bloated rims (#39).
            this.drawRunsInPass(subset, style, { ...look, rim: 0 }, 1, shared);
          } else {
            if (subset.edges) this.drawRunsInPass(subset.edges, style, look, 1, shared);
            this.drawRunsInPass(subset, style, look, 1, shared);
            this.drawRunsInPass(subset, style, look, 2, shared);
          }
        }
      }
      if (look.grid?.above === style.id) {
        this.drawGrid(view, look.grid, width, height);
        shared.dirty = true;
      }
      // The paper of a sheet is its first layer. On boards there are no bands.
      if (style.id === 0 && style.colored && this.bands.runs.length > 0) {
        this.drawRunsInPass(this.bands, { ...style, colored: false }, { ...look, dim: 0 }, 0, shared);
      }
    }
    if (this.pictures.length > 0 && this.drawPictures(view, this.batches.length, width, height)) {
      shared.dirty = true;
    }
    if (this.overlay.runs.length > 0) {
      this.drawRunsInPass(
        this.overlay,
        { id: 0, opacity: 1, tint: 0, colored: false },
        { ...look, dim: 0 },
        0,
        shared,
      );
    }
  }

  private prepareShapePass(view: View, look: Look, width: number, height: number) {
    return {
      view,
      look,
      width,
      height,
      program: null as Program | null,
      bound: new Set<Program>(),
      dirty: true,
    };
  }

  private bindShapeProgram(
    program: Program,
    hasRim: boolean,
    pass: ReturnType<Renderer["prepareShapePass"]>,
  ) {
    const { gl } = this;
    if (pass.dirty) {
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, this.colors);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.states);
      pass.bound.clear();
      pass.program = null;
      pass.dirty = false;
    }
    if (pass.program !== program) {
      program.use();
      pass.program = program;
    }
    if (!pass.bound.has(program)) {
      this.setView(program, pass.view, pass.width, pass.height);
      gl.uniform1i(program.at("hasStates"), this.hasStates ? 1 : 0);
      gl.uniform1i(program.at("whiten"), pass.look.whiten ? 1 : 0);
      gl.uniform1i(program.at("darken"), pass.look.whiten ? 1 : 0);
      gl.uniform1i(program.at("hasViolations"), this.hasViolations ? 1 : 0);
      gl.uniform1f(program.at("pixels"), devicePixelRatio);
      if (hasRim) gl.uniform1f(program.at("rim"), (pass.look.rim ?? 0) * devicePixelRatio);
      gl.uniform1i(program.at("states"), 0);
      gl.uniform1i(program.at("colors"), 1);
      pass.bound.add(program);
    }
  }

  private drawRunsInPass(
    layer: LayerBatch,
    style: LayerStyle,
    look: Look,
    live: number,
    pass: ReturnType<Renderer["prepareShapePass"]>,
  ) {
    const { gl } = this;
    for (const run of layer.runs) {
      if (run.batch.count === 0) continue;
      if (run.kind === "tri" && live === 1) continue;
      const p =
        run.kind === "tri"
          ? this.triProgram
          : run.kind === "box"
            ? this.boxProgram
            : this.shapeProgram;
      this.bindShapeProgram(p, run.kind !== "tri", pass);
      if (run.kind !== "tri") {
        gl.uniform1f(p.at("rim"), (look.rim ?? 0) * devicePixelRatio);
      }
      gl.uniform1f(p.at("opacity"), style.opacity);
      gl.uniform1i(p.at("tint"), style.tint);
      gl.uniform1f(p.at("dim"), look.dim);
      gl.uniform1i(p.at("lit"), style.unlit ? 0 : 1);
      gl.uniform1i(p.at("live"), live);
      gl.uniform1i(p.at("colored"), this.isColored && style.colored ? 1 : 0);
      gl.bindVertexArray(run.batch.vertices);
      if (run.kind === "tri") {
        gl.drawArraysInstanced(gl.TRIANGLES, 0, 3, run.batch.count);
      } else {
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, run.batch.count);
      }
    }
  }

  /** Draws a board in space, with everything on it within `reach` of the middle of the screen. */
  drawSolid(mesh: Mesh, models: Models, camera: Camera, reach: number, dim: number, look: BoardLook) {
    const { gl } = this;
    this.stage ??= new Stage({
      gl,
      compile: (vertex, fragment) => new Program(gl, vertex, fragment),
      states: this.states,
      stateWidth: STATE_WIDTH,
      flags: { selected: SELECTED, highlighted: HIGHLIGHTED },
      isSelected: (object) => (this.stateData[object] & SELECTED) !== 0,
      hasStates: () => this.hasStates,
      version: () => `${this.sceneVersion}:${this.statesVersion}`,
      drawLayer: (id) => {
        const layer = this.batchesById.get(id)?.batch;
        if (!layer) return;
        for (const run of layer.runs) {
          if (run.batch.count === 0) continue;
          gl.bindVertexArray(run.batch.vertices);
          if (run.kind === "tri") {
            gl.drawArraysInstanced(gl.TRIANGLES, 0, 3, run.batch.count);
          } else {
            gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, run.batch.count);
          }
        }
      },
    });
    this.stage.draw(mesh, models, camera, reach, dim, look);
  }

  private setView(program: Program, view: View, width: number, height: number) {
    const { gl } = this;
    gl.uniform2f(program.at("center"), view.x, view.y);
    gl.uniform2f(program.at("viewport"), width, height);
    gl.uniform1f(program.at("scale"), view.scale);
    gl.uniform1f(program.at("mirror"), view.mirrored ? -1 : 1);
  }

  private drawPictures(view: View, before: number, width: number, height: number): boolean {
    const { gl, pictureProgram } = this;
    let drew = false;
    for (const picture of this.pictures) {
      if (picture.before !== before) continue;
      if (!drew) {
        pictureProgram.use();
        this.setView(pictureProgram, view, width, height);
        gl.activeTexture(gl.TEXTURE0);
        gl.uniform1i(pictureProgram.at("picture"), 0);
        drew = true;
      }
      gl.uniform4f(pictureProgram.at("bounds"), ...picture.bounds);
      const [cos, sin] = [[1, 0], [0, 1], [-1, 0], [0, -1]][picture.turns % 4];
      gl.uniform2f(pictureProgram.at("turn"), cos, sin);
      gl.bindTexture(gl.TEXTURE_2D, picture.texture);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    return drew;
  }

  private drawGrid(view: View, grid: Grid, width: number, height: number) {
    const { gl, gridProgram } = this;
    const across = width / 2 / view.scale;
    const up = height / 2 / view.scale;
    const screen: Rect = [view.x - across, view.y - up, view.x + across, view.y + up];
    const area = grid.area ?? screen;
    const bounds: Rect = [
      Math.max(area[0], screen[0]),
      Math.max(area[1], screen[1]),
      Math.min(area[2], screen[2]),
      Math.min(area[3], screen[3]),
    ];
    if (bounds[0] >= bounds[2] || bounds[1] >= bounds[3]) return;
    const styleId = (style: Grid["fine"], fallback: number) =>
      style === undefined ? fallback : style === "none" ? 0 : style === "dots" ? 2 : 1;
    gridProgram.use();
    this.setView(gridProgram, view, width, height);
    gl.uniform4f(gridProgram.at("bounds"), ...bounds);
    gl.uniform2f(gridProgram.at("offset"), ...grid.offset);
    gl.uniform2f(gridProgram.at("gridStep"), grid.pitch, grid.pitchY ?? grid.pitch);
    gl.uniform1f(gridProgram.at("multiplier"), grid.multiplier ?? 10);
    gl.uniform1i(gridProgram.at("fineStyle"), styleId(grid.fine, 1));
    gl.uniform1i(gridProgram.at("coarseStyle"), styleId(grid.coarse, 0));
    gl.uniform4f(gridProgram.at("color"), ...grid.color);
    gl.uniform4f(gridProgram.at("coarseColor"), ...(grid.coarseColor ?? grid.color));
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }

  private createBatch(): Batch {
    const { gl } = this;
    const vertices = gl.createVertexArray()!;
    const buffer = gl.createBuffer()!;
    gl.bindVertexArray(vertices);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    [2, 2, 2, 1].reduce((offset, size, location) => {
      gl.vertexAttribPointer(location, size, gl.FLOAT, false, SHAPE_BYTES, offset);
      return offset + size * 4;
    }, 0);
    gl.vertexAttribPointer(4, 4, gl.UNSIGNED_BYTE, true, SHAPE_BYTES, 28);
    gl.vertexAttribIPointer(5, 1, gl.UNSIGNED_INT, SHAPE_BYTES, 32);
    for (let location = 0; location < 6; location++) {
      gl.enableVertexAttribArray(location);
      gl.vertexAttribDivisor(location, 1);
    }
    return { count: 0, vertices, buffer };
  }

  private deleteBatch(batch: Batch) {
    const { gl } = this;
    gl.deleteBuffer(batch.buffer);
    gl.deleteVertexArray(batch.vertices);
  }

  private deleteLayerBatch(batch: LayerBatch) {
    if (batch.edges) this.deleteLayerBatch(batch.edges);
    for (const run of batch.runs) this.deleteBatch(run.batch);
  }

  private createTexture(filter: number): WebGLTexture {
    const { gl } = this;
    const texture = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
    const near = filter === gl.NEAREST ? gl.NEAREST : gl.LINEAR;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, near);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return texture;
  }

  /** Waits until everything drawn so far has really been drawn. For measuring only. */
  finish() {
    const pixel = new Uint8Array(4);
    this.gl.readPixels(0, 0, 1, 1, this.gl.RGBA, this.gl.UNSIGNED_BYTE, pixel);
  }
}

class Program {
  private program: WebGLProgram;
  private uniforms = new Map<string, WebGLUniformLocation | null>();

  constructor(
    private gl: WebGL2RenderingContext,
    vertex: string,
    fragment: string,
  ) {
    const program = (this.program = gl.createProgram()!);
    for (const [type, source] of [
      [gl.VERTEX_SHADER, vertex],
      [gl.FRAGMENT_SHADER, fragment],
    ] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      const logs = gl.getAttachedShaders(program)!.map((s) => gl.getShaderInfoLog(s));
      throw new Error(`Shader failed: ${gl.getProgramInfoLog(program)} ${logs.join(" ")}`);
    }
  }

  use() {
    this.gl.useProgram(this.program);
  }

  at(name: string): WebGLUniformLocation | null {
    let location = this.uniforms.get(name);
    if (location === undefined) {
      location = this.gl.getUniformLocation(this.program, name);
      this.uniforms.set(name, location);
    }
    return location;
  }
}

/** Collects lines for {@link Renderer.setOverlay}. */
export class Lines {
  private shapes: { values: number[]; color: number[] }[] = [];

  line(from: [number, number], to: [number, number], width: number, color: number[]): this {
    const [dx, dy] = [(to[0] - from[0]) / 2, (to[1] - from[1]) / 2];
    const length = Math.hypot(dx, dy) || 1;
    const grow = (length + width / 2) / length;
    const middle = [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2];
    const half = width / 2;
    this.shapes.push({ values: [...middle, dx * grow, dy * grow, half, half, 0], color });
    return this;
  }

  box([left, bottom, right, top]: Rect, width: number, color: number[]): this {
    return this.line([left, bottom], [right, bottom], width, color)
      .line([right, bottom], [right, top], width, color)
      .line([right, top], [left, top], width, color)
      .line([left, top], [left, bottom], width, color);
  }

  /** A line that ends where it says, and not half its width later. */
  strip(from: [number, number], to: [number, number], width: number, color: number[]): this {
    const middle = [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2];
    const along = [(to[0] - from[0]) / 2, (to[1] - from[1]) / 2];
    this.shapes.push({ values: [...middle, ...along, width / 2, 0, 0], color });
    return this;
  }

  /** A filled square, `size` wide. */
  handle(at: [number, number], size: number, color: number[]): this {
    this.shapes.push({ values: [...at, size / 2, 0, size / 2, 0, 0], color });
    return this;
  }

  /** An empty circle centered at `at` with stroke `width`. */
  ring(at: [number, number], radius: number, width: number, color: number[]): this {
    const outer = radius + width / 2;
    const hole = Math.max(0, radius - width / 2);
    this.shapes.push({ values: [...at, outer, 0, outer, outer, hole], color });
    return this;
  }

  /** Packs the lines, after `under`, which is drawn below them. */
  pack(under?: Uint8Array): Uint8Array {
    const start = under?.length ?? 0;
    const bytes = new Uint8Array(start + this.shapes.length * SHAPE_BYTES);
    if (under) bytes.set(under);
    const data = new DataView(bytes.buffer, start);
    this.shapes.forEach(({ values, color }, i) => {
      values.forEach((v, j) => data.setFloat32(i * SHAPE_BYTES + j * 4, v, true));
      color.forEach((v, j) => data.setUint8(i * SHAPE_BYTES + 28 + j, v));
      data.setUint32(i * SHAPE_BYTES + 32, 0xffffffff, true);
    });
    return bytes;
  }
}

/** The shapes of a packed scene, for drawing them somewhere else. */
export class Ghost {
  private shapes: Uint8Array;

  /** `bright` ones look as if they were selected. */
  constructor(scene: ArrayBuffer, bright = false) {
    const parts = readScene(scene).layers.map((layer) => layer.shapes);
    this.shapes = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    parts.reduce((to, part) => (this.shapes.set(part, to), to + part.length), 0);
    // They aren't objects of the page.
    const all = new DataView(this.shapes.buffer);
    const number = bright ? 0xfffffffe : 0xffffffff;
    for (let i = 0; i < all.byteLength; i += SHAPE_BYTES) all.setUint32(i + 32, number, true);
  }

  /** The shapes, moved by a distance. */
  at(dx: number, dy: number): Uint8Array {
    const bytes = this.shapes.slice();
    const data = new DataView(bytes.buffer);
    const move = (at: number, by: number) =>
      data.setFloat32(at, data.getFloat32(at, true) + by, true);
    for (let i = 0; i < bytes.length; i += SHAPE_BYTES) {
      // Boxes have one position. Triangles have three, and a negative seventh number.
      const points = data.getFloat32(i + 24, true) < 0 ? 3 : 1;
      for (let point = 0; point < points; point++) {
        move(i + point * 8, dx);
        move(i + point * 8 + 4, dy);
      }
    }
    return bytes;
  }
}
