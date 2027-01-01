// Draws a board in space with WebGL2: its layers on the side that is seen, and its parts.
//
// The layers are the same shapes as in 2D, drawn on the face of the board, so they are as sharp
// from close by. What is seen of the board is marked in the stencil buffer, so nothing is drawn
// over a cutout. Repeated 3D component models are drawn with WebGL2 hardware instancing.

import type { Look } from "./looks";
import { CORNER, HOLE, type Camera, type Mesh, type Model, type Models, type Part } from "./solid";

const VERTEX = `#version 300 es
layout(location = 0) in vec3 at;
layout(location = 1) in vec3 normal;
uniform mat4 matrix;
uniform mat4 place; // of a model
uniform vec3 right;
uniform vec3 up;
uniform vec3 toward;
out float light;
out float shine;
void main() {
  // From above and a bit to the left, as seen on the screen, wherever the board is turned.
  vec3 way = mat3(place) * normal;
  vec3 seen = vec3(dot(way, right), dot(way, up), dot(way, toward));
  light = 0.45 + 0.55 * max(dot(seen, normalize(vec3(-0.35, 0.55, 0.9))), 0.0);
  // Halfway between the light and the eye.
  shine = 0.3 * pow(max(dot(seen, normalize(vec3(-0.2, 0.31, 1.0))), 0.0), 40.0);
  gl_Position = matrix * place * vec4(at, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
in float light;
in float shine;
uniform vec4 paint;
uniform bool plain; // not lit, for what layers are drawn on
out vec4 result;
void main() {
  // Many parts are black. Without some light of their own, their sides would look the same.
  vec3 color = plain ? paint.rgb : paint.rgb * light + 0.14 * (light - 0.45) + shine;
  result = vec4(color * paint.a, paint.a);
}`;

/** Hardware-instanced shader for repeated 3D component models (one draw call per model patch). */
const INSTANCED_VERTEX = `#version 300 es
layout(location = 0) in vec3 at;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec4 col0;
layout(location = 3) in vec4 col1;
layout(location = 4) in vec4 col2;
layout(location = 5) in vec4 col3;
layout(location = 6) in vec4 paint;
uniform mat4 matrix;
uniform vec3 right;
uniform vec3 up;
uniform vec3 toward;
out float light;
out float shine;
out vec4 colorOut;
void main() {
  mat4 place = mat4(col0, col1, col2, col3);
  vec3 way = mat3(place) * normal;
  vec3 seen = vec3(dot(way, right), dot(way, up), dot(way, toward));
  light = 0.45 + 0.55 * max(dot(seen, normalize(vec3(-0.35, 0.55, 0.9))), 0.0);
  shine = 0.3 * pow(max(dot(seen, normalize(vec3(-0.2, 0.31, 1.0))), 0.0), 40.0);
  colorOut = paint;
  gl_Position = matrix * place * vec4(at, 1.0);
}`;

const INSTANCED_FRAGMENT = `#version 300 es
precision highp float;
in float light;
in float shine;
in vec4 colorOut;
out vec4 result;
void main() {
  vec3 color = colorOut.rgb * light + 0.14 * (light - 0.45) + shine;
  result = vec4(color * colorOut.a, colorOut.a);
}`;

const layerVertex = (stateWidth: number) => `#version 300 es
layout(location = 0) in vec2 a; // as in renderer.ts
layout(location = 1) in vec2 b;
layout(location = 2) in vec2 c;
layout(location = 3) in float hole;
layout(location = 4) in vec4 color;
layout(location = 5) in uint object;
uniform mat4 matrix;
uniform float height;
uniform float scale;
uniform bool hasStates;
uniform highp usampler2D states;
out vec2 local;
out float strength;
flat out vec4 box;
flat out uint state;
void main() {
  bool real = object < 0xfffffffeu;
  state = real && hasStates
    ? texelFetch(states, ivec2(object % ${stateWidth}u, object / ${stateWidth}u), 0).r
    : 0u;
  strength = color.a;
  vec2 at;
  if (hole < 0.0) {
    at = gl_VertexID == 0 ? a : gl_VertexID == 1 ? b : c;
    box = vec4(0.0);
    local = vec2(0.0);
  } else {
    float halfLength = length(b);
    vec2 along = halfLength > 0.0 ? b / halfLength : vec2(1.0, 0.0);
    vec2 size = max(vec2(halfLength, c.x), vec2(0.5 / scale));
    box = vec4(size, min(c.y, min(size.x, size.y)), hole);
    vec2 unit = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
    local = unit * (size + 1.5 / scale);
    at = a + along * local.x + vec2(-along.y, along.x) * local.y;
  }
  gl_Position = matrix * vec4(at, height, 1.0);
}`;

const layerFragment = (selected: number, highlighted: number) => `#version 300 es
precision highp float;
in vec2 local;
in float strength;
flat in vec4 box;
flat in uint state;
uniform vec3 paint;
uniform float dim;  // how far to fade what isn't highlighted
uniform bool sharp; // whether edges aren't smooth, for what is marked in the stencil buffer
out vec4 result;
void main() {
  float alpha = strength;
  if (box.x > 0.0) {
    vec2 q = abs(local) - box.xy + box.z;
    float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - box.z;
    if (box.w > 0.0) edge = max(edge, box.w - length(local));
    // Pixels are as wide as the way that the edge changes from one to the next.
    alpha *= clamp(0.5 - edge / max(fwidth(edge), 1e-6), 0.0, 1.0);
  }
  if (sharp) alpha = alpha < 0.5 ? 0.0 : 1.0;
  if ((state & ${highlighted}u) == 0u) alpha *= 1.0 - dim;
  if (alpha <= 0.0) discard;
  vec3 color = (state & ${selected}u) != 0u ? mix(paint, vec3(1.0), 0.65) : paint;
  result = vec4(color * alpha, alpha);
}`;

/** A box with round corners, as holes have it: see `HOLE` in solid.ts. */
const HOLE_FIELDS = `
layout(location = 0) in vec4 place; // the middle, and which way it is long
layout(location = 1) in vec4 size;  // half its length and width, the radius of its corners, and if it is plated
layout(location = 2) in vec2 ends;  // heights
uniform mat4 matrix;
vec4 seen(vec2 own, float height) {
  vec2 at = place.xy + place.zw * own.x + vec2(-place.w, place.z) * own.y;
  return matrix * vec4(at, height, 1.0);
}`;

/** The opening of a hole, or its floor. */
const MOUTH_VERTEX = `#version 300 es
${HOLE_FIELDS}
uniform bool floors;
uniform float scale;
uniform float thickness;
out vec2 local;
flat out vec3 box;
flat out float plated;
void main() {
  box = size.xyz;
  plated = size.w;
  local = (vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0) * (size.xy + 1.5 / scale);
  gl_Position = seen(local, floors ? ends.y : ends.x);
  // One that goes through has no floor.
  if (floors && abs(ends.x - ends.y) >= thickness - 0.001) gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
}`;

const MOUTH_FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
flat in vec3 box;
flat in float plated;
uniform vec3 paint;
uniform vec3 metal;
uniform bool floors;
uniform bool sharp; // marks it, and takes the board away
out vec4 result;
void main() {
  vec2 q = abs(local) - box.xy + box.z;
  float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - box.z;
  float alpha = clamp(0.5 - edge / max(fwidth(edge), 1e-6), 0.0, 1.0);
  if (sharp || floors) alpha = alpha < 0.5 ? 0.0 : 1.0;
  if (alpha <= 0.0) discard;
  result = vec4((floors && plated > 0.5 ? metal : paint) * alpha, alpha);
  gl_FragDepth = floors ? gl_FragCoord.z : 1.0;
}`;

/** How many points of the wall of a hole are on each of its four corners. */
const AROUND = 9;
const WALL_CORNERS = (4 * AROUND + 1) * 2;

const WALL_VERTEX = `#version 300 es
${HOLE_FIELDS}
uniform vec3 right;
uniform vec3 up;
uniform vec3 toward;
uniform vec3 paint;
uniform vec3 metal;
out vec3 color;
void main() {
  int point = (gl_VertexID / 2) % ${4 * AROUND};
  int corner = point / ${AROUND};
  float angle = (float(corner) + float(point % ${AROUND}) / ${AROUND - 1}.0) * ${Math.PI / 2};
  vec2 out_ = vec2(cos(angle), sin(angle));
  float round_ = min(size.z, min(size.x, size.y));
  vec2 middle = (size.xy - round_) * vec2(corner == 0 || corner == 3 ? 1.0 : -1.0, corner < 2 ? 1.0 : -1.0);
  gl_Position = seen(middle + out_ * round_, (gl_VertexID & 1) == 0 ? ends.x : ends.y);
  vec3 way = -vec3(place.zw * out_.x + vec2(-place.w, place.z) * out_.y, 0.0);
  vec3 lit = vec3(dot(way, right), dot(way, up), dot(way, toward));
  float light = 0.35 + 0.55 * max(dot(lit, normalize(vec3(-0.35, 0.55, 0.9))), 0.0);
  color = (size.w > 0.5 ? metal : paint) * light;
}`;

const WALL_FRAGMENT = `#version 300 es
precision highp float;
in vec3 color;
out vec4 result;
void main() {
  result = vec4(color, 1.0);
}`;

/** Marks what is seen of holes in the stencil buffer. The other bits are for the layers. */
const IN_HOLE = 0x80;

/** 16 floats for mat4 + 4 floats for RGBA paint color. */
const INSTANCE_FLOATS = 20;

type Color = [number, number, number];

const LAMINATE: Color = [0.55, 0.5, 0.33];
const BACKGROUND: Color = [0.33, 0.36, 0.4];

/** Numbers of layers, on each side. */
export const SIDES = {
  top: { copper: 1, overlay: 33, openings: 37 },
  bottom: { copper: 32, overlay: 34, openings: 38 },
};
export const THROUGH = 74;

export interface Compiled {
  use(): void;
  at(name: string): WebGLUniformLocation | null;
}

/** What the stage needs from the renderer that it is part of. */
export interface Backstage {
  gl: WebGL2RenderingContext;
  compile: (vertex: string, fragment: string) => Compiled;
  states: WebGLTexture;
  stateWidth: number;
  flags: { selected: number; highlighted: number };
  isSelected: (object: number) => boolean;
  /** Whether any objects currently have selection or highlight state flags set. */
  hasStates: () => boolean;
  /** Version token that changes whenever scene shapes or selection/highlight state change. */
  version: () => string;
  /** Draws the shapes of a layer with the program in use. */
  drawLayer: (id: number) => void;
}

interface Loaded {
  vertices: WebGLVertexArrayObject;
  buffer: WebGLBuffer;
}

interface ModelLoaded extends Loaded {
  instanceBuffer: WebGLBuffer;
}

interface Holes extends Loaded {
  count: number;
}

interface ModelPatchDraw {
  first: number;
  count: number;
  clear: boolean;
  instanceCount: number;
  buffer: WebGLBuffer;
  vao: WebGLVertexArrayObject;
}

interface ModelGroup {
  model: Model;
  vertexBuffer: WebGLBuffer;
  /** Precomputed 16-float matrices + source parts for this model. */
  entries: { part: Part; matrix: Float32Array }[];
  patches: ModelPatchDraw[];
  packedVersion: string;
}

/** Where what isn't a model is. */
const HERE = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);

export class Stage {
  private solids: Compiled;
  private instanced: Compiled;
  private layers: Compiled;
  private board: Loaded;
  private mesh: Mesh | null = null;
  private models = new Map<Model, ModelLoaded>();
  private modelGroups: ModelGroup[] = [];
  private modelGroupVersion = "";
  private plainParts: Part[] = [];
  private mouths: Compiled;
  private walls: Compiled;
  private holes: { top: Holes; bottom: Holes };

  constructor(private back: Backstage) {
    const { stateWidth, flags } = back;
    this.solids = back.compile(VERTEX, FRAGMENT);
    this.instanced = back.compile(INSTANCED_VERTEX, INSTANCED_FRAGMENT);
    this.layers = back.compile(
      layerVertex(stateWidth),
      layerFragment(flags.selected, flags.highlighted),
    );
    this.board = this.room();
    this.mouths = back.compile(MOUTH_VERTEX, MOUTH_FRAGMENT);
    this.walls = back.compile(WALL_VERTEX, WALL_FRAGMENT);
    this.holes = { top: this.roomForHoles(), bottom: this.roomForHoles() };
  }

  private roomForHoles(): Holes {
    const { gl } = this.back;
    const [vertices, buffer] = [gl.createVertexArray()!, gl.createBuffer()!];
    gl.bindVertexArray(vertices);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    [4, 4, 2].reduce((offset, size, location) => {
      gl.vertexAttribPointer(location, size, gl.FLOAT, false, HOLE * 4, offset * 4);
      gl.enableVertexAttribArray(location);
      gl.vertexAttribDivisor(location, 1);
      return offset + size;
    }, 0);
    return { vertices, buffer, count: 0 };
  }

  /** Room for corners on the graphics card. */
  private room(): Loaded {
    const { gl } = this.back;
    const [vertices, buffer] = [gl.createVertexArray()!, gl.createBuffer()!];
    gl.bindVertexArray(vertices);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    for (const location of [0, 1]) {
      gl.vertexAttribPointer(location, 3, gl.FLOAT, false, CORNER * 4, location * 12);
      gl.enableVertexAttribArray(location);
    }
    return { vertices, buffer };
  }

  private modelOf(part: Part, models: Models): Model | null {
    return (part.model && models.get(part.model.id)) ?? null;
  }

  private loadModelBuffer(model: Model): WebGLBuffer {
    const known = this.models.get(model);
    if (known) return known.buffer;
    const { gl } = this.back;
    const base = this.room();
    gl.bufferData(gl.ARRAY_BUFFER, model.corners, gl.STATIC_DRAW);
    const loaded: ModelLoaded = { ...base, instanceBuffer: base.buffer };
    this.models.set(model, loaded);
    return loaded.buffer;
  }

  private createPatchVao(vertexBuffer: WebGLBuffer, instanceBuffer: WebGLBuffer): WebGLVertexArrayObject {
    const { gl } = this.back;
    const vao = gl.createVertexArray()!;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, vertexBuffer);
    for (const location of [0, 1]) {
      gl.vertexAttribPointer(location, 3, gl.FLOAT, false, CORNER * 4, location * 12);
      gl.enableVertexAttribArray(location);
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceBuffer);
    const stride = INSTANCE_FLOATS * 4;
    for (let i = 0; i < 5; i++) {
      const loc = 2 + i;
      gl.vertexAttribPointer(loc, 4, gl.FLOAT, false, stride, i * 16);
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribDivisor(loc, 1);
    }
    return vao;
  }

  private load(mesh: Mesh) {
    if (this.mesh === mesh) return;
    const { gl } = this.back;
    this.mesh = mesh;
    this.modelGroupVersion = "";
    gl.bindBuffer(gl.ARRAY_BUFFER, this.board.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.corners, gl.STATIC_DRAW);
    for (const side of ["top", "bottom"] as const) {
      const holes = this.holes[side];
      gl.bindBuffer(gl.ARRAY_BUFFER, holes.buffer);
      gl.bufferData(gl.ARRAY_BUFFER, mesh.holes[side], gl.STATIC_DRAW);
      holes.count = mesh.holes[side].length / HOLE;
    }
  }

  private ensureModelGroups(mesh: Mesh, models: Models) {
    const token = `${models.size}`;
    if (this.modelGroupVersion === token) return;
    this.modelGroupVersion = token;
    const grouped = new Map<Model, { part: Part; matrix: Float32Array }[]>();
    const plain: Part[] = [];
    for (const part of mesh.parts) {
      const model = this.modelOf(part, models);
      if (!model || !part.model) {
        plain.push(part);
        continue;
      }
      const [x, y, z, middle] = part.model.frame;
      const matrix = new Float32Array([...x, 0, ...y, 0, ...z, 0, ...middle, 1]);
      let list = grouped.get(model);
      if (!list) {
        list = [];
        grouped.set(model, list);
      }
      list.push({ part, matrix });
    }
    const { gl } = this.back;
    for (const group of this.modelGroups) {
      for (const patch of group.patches) {
        gl.deleteBuffer(patch.buffer);
        gl.deleteVertexArray(patch.vao);
      }
    }
    this.plainParts = plain;
    this.modelGroups = [...grouped.entries()].map(([model, entries]) => ({
      model,
      vertexBuffer: this.loadModelBuffer(model),
      entries,
      patches: [],
      packedVersion: "",
    }));
  }

  private ensurePackedGroup(group: ModelGroup, version: string) {
    if (group.packedVersion === version) return;
    group.packedVersion = version;
    const { gl } = this.back;
    for (const old of group.patches) {
      gl.deleteBuffer(old.buffer);
      gl.deleteVertexArray(old.vao);
    }
    group.patches = [];
    const scratch = new Float32Array(group.entries.length * INSTANCE_FLOATS);
    for (const clear of [false, true]) {
      for (const patch of group.model.patches) {
        let count = 0;
        for (const { part, matrix: place } of group.entries) {
          const alpha = patch.opacity * part.color[3];
          if ((alpha < 1) !== clear) continue;
          const base = count * INSTANCE_FLOATS;
          scratch.set(place, base);
          const sel = this.back.isSelected(part.object);
          const rgb = patch.color ?? [part.color[0], part.color[1], part.color[2]];
          scratch[base + 16] = sel ? rgb[0] * 0.4 + 0.6 : rgb[0];
          scratch[base + 17] = sel ? rgb[1] * 0.4 + 0.6 : rgb[1];
          scratch[base + 18] = sel ? rgb[2] * 0.4 + 0.6 : rgb[2];
          scratch[base + 19] = alpha;
          count++;
        }
        if (count === 0) continue;
        const buffer = gl.createBuffer()!;
        gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
        gl.bufferData(gl.ARRAY_BUFFER, scratch.subarray(0, count * INSTANCE_FLOATS), gl.STATIC_DRAW);
        const vao = this.createPatchVao(group.vertexBuffer, buffer);
        group.patches.push({ first: patch.first, count: patch.count, clear, instanceCount: count, buffer, vao });
      }
    }
  }

  /**
   * Opens the holes on the side that is seen. Where they are, the board is taken away again, so that what is
   * on the other side can be seen through them, and then their walls and floors are drawn.
   */
  private drawHoles(mesh: Mesh, camera: Camera, matrix: Float32Array, metal: Color) {
    const { gl } = this.back;
    const { mouths, walls } = this;
    const { vertices, count } = this.holes[camera.isBelow ? "bottom" : "top"];
    if (count === 0) return;
    gl.bindVertexArray(vertices);
    mouths.use();
    gl.uniformMatrix4fv(mouths.at("matrix"), false, matrix);
    gl.uniform1f(mouths.at("scale"), camera.scale);
    gl.uniform1f(mouths.at("thickness"), mesh.thickness);
    gl.uniform3f(mouths.at("metal"), ...metal);
    const draw = (paint: Color, sharp: boolean, floors: boolean) => {
      gl.uniform3f(mouths.at("paint"), ...paint);
      gl.uniform1i(mouths.at("sharp"), sharp ? 1 : 0);
      gl.uniform1i(mouths.at("floors"), floors ? 1 : 0);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    };
    // Only where the board is, which can end in the middle of a hole.
    gl.stencilFunc(gl.NOTEQUAL, IN_HOLE, 0x7f);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    draw(BACKGROUND, false, false);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.ALWAYS);
    gl.colorMask(false, false, false, false);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
    draw(BACKGROUND, true, false);
    gl.colorMask(true, true, true, true);
    gl.depthFunc(gl.LESS);

    gl.stencilFunc(gl.EQUAL, IN_HOLE, 0xff);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    draw(LAMINATE, false, true);
    walls.use();
    gl.uniformMatrix4fv(walls.at("matrix"), false, matrix);
    gl.uniform3f(walls.at("right"), ...camera.right);
    gl.uniform3f(walls.at("up"), ...camera.up);
    gl.uniform3f(walls.at("toward"), ...camera.toward);
    gl.uniform3f(walls.at("paint"), ...LAMINATE);
    gl.uniform3f(walls.at("metal"), ...metal);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, WALL_CORNERS, count);
    gl.disable(gl.DEPTH_TEST);
  }

  draw(mesh: Mesh, models: Models, camera: Camera, reach: number, dim: number, look: Look) {
    const { gl } = this.back;
    this.load(mesh);
    this.ensureModelGroups(mesh, models);

    const { width, height } = gl.canvas;
    gl.viewport(0, 0, width, height);
    gl.clearColor(...BACKGROUND, 1);
    gl.clearStencil(0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
    const matrix = camera.matrix(width, height, reach);
    const side = SIDES[camera.isBelow ? "bottom" : "top"];
    const face = camera.isBelow ? mesh.bottom : mesh.top;

    this.startSolids(matrix, camera);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.STENCIL_TEST);
    gl.stencilFunc(gl.ALWAYS, 1, 0xff);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
    this.drawSection(face, [...look.mask, 1], true);
    gl.disable(gl.STENCIL_TEST);
    this.drawSection(mesh.sides, [...LAMINATE, 1]);

    // Nothing of a board is in front of the side that is seen, so its layers need no depth.
    gl.disable(gl.DEPTH_TEST);
    gl.enable(gl.STENCIL_TEST);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    const { layers } = this;
    layers.use();
    gl.uniformMatrix4fv(layers.at("matrix"), false, matrix);
    gl.uniform1f(layers.at("height"), ((camera.isBelow ? -1 : 1) * mesh.thickness) / 2);
    gl.uniform1f(layers.at("scale"), camera.scale);
    gl.uniform1i(layers.at("hasStates"), this.back.hasStates() ? 1 : 0);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.back.states);
    const paint = (ids: number[], color: Color, fade = 0, sharp = false) => {
      gl.uniform3f(layers.at("paint"), ...color);
      gl.uniform1f(layers.at("dim"), fade);
      gl.uniform1i(layers.at("sharp"), sharp ? 1 : 0);
      for (const id of ids) this.back.drawLayer(id);
    };
    const copper = [side.copper, THROUGH];
    gl.stencilFunc(gl.EQUAL, 1, 0xff);
    paint(copper, look.over, dim);
    // Where the mask is open is marked, because only there is copper bare.
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.INCR);
    paint([side.openings], LAMINATE, 0, true);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    gl.stencilFunc(gl.EQUAL, 2, 0xff);
    paint(copper, look.metal, dim);
    gl.stencilFunc(gl.LEQUAL, 1, 0xff);
    paint([side.overlay], look.print);
    this.drawHoles(mesh, camera, matrix, look.metal);
    gl.disable(gl.STENCIL_TEST);

    gl.enable(gl.DEPTH_TEST);
    this.drawParts(matrix, camera, false);
    // What can be seen through doesn't hide what is behind it.
    gl.depthMask(false);
    this.drawParts(matrix, camera, true);
    gl.depthMask(true);
    gl.disable(gl.DEPTH_TEST);
  }

  private drawParts(matrix: Float32Array, camera: Camera, clear: boolean) {
    const { gl } = this.back;
    // 1. Extruded bodies stored directly in `this.board`.
    let solidsStarted = false;
    for (const part of this.plainParts) {
      const [r, g, b, opacity] = part.color;
      if ((opacity < 1) !== clear) continue;
      if (!solidsStarted) {
        this.startSolids(matrix, camera);
        solidsStarted = true;
      }
      const lit = (c: number) => (this.back.isSelected(part.object) ? c * 0.4 + 0.6 : c);
      this.drawSection(part, [lit(r), lit(g), lit(b), opacity]);
    }

    // 2. Hardware-instanced 3D STEP models with static cached instance buffers.
    if (this.modelGroups.length === 0) return;
    const version = this.back.version();
    let instStarted = false;
    for (const group of this.modelGroups) {
      this.ensurePackedGroup(group, version);
      for (const patch of group.patches) {
        if (patch.clear !== clear) continue;
        if (!instStarted) {
          this.instanced.use();
          gl.uniformMatrix4fv(this.instanced.at("matrix"), false, matrix);
          gl.uniform3f(this.instanced.at("right"), ...camera.right);
          gl.uniform3f(this.instanced.at("up"), ...camera.up);
          gl.uniform3f(this.instanced.at("toward"), ...camera.toward);
          instStarted = true;
        }
        gl.bindVertexArray(patch.vao);
        gl.drawArraysInstanced(gl.TRIANGLES, patch.first, patch.count, patch.instanceCount);
      }
    }
  }

  private startSolids(matrix: Float32Array, { right, up, toward }: Camera) {
    const { gl } = this.back;
    const { solids } = this;
    solids.use();
    gl.uniformMatrix4fv(solids.at("matrix"), false, matrix);
    gl.uniform3f(solids.at("right"), ...right);
    gl.uniform3f(solids.at("up"), ...up);
    gl.uniform3f(solids.at("toward"), ...toward);
    gl.uniformMatrix4fv(solids.at("place"), false, HERE);
    gl.bindVertexArray(this.board.vertices);
  }

  private drawSection(
    { first, count }: Pick<Part, "first" | "count">,
    color: [number, number, number, number],
    plain = false,
  ) {
    const { gl } = this.back;
    gl.uniform4f(this.solids.at("paint"), ...color);
    gl.uniform1i(this.solids.at("plain"), plain ? 1 : 0);
    gl.drawArrays(gl.TRIANGLES, first, count);
  }
}
