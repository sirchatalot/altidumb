// Draws a board in space with WebGL2: its layers on the side that is seen, and its parts.
//
// The layers are the same shapes as in 2D, drawn on the face of the board, so they are as sharp from close
// by. What is seen of the board is marked in the stencil buffer, so nothing is drawn over a cutout.

import { CORNER, type Camera, type Mesh, type Model, type Models, type Part, type Vector } from "./solid";

const VERTEX = `#version 300 es
layout(location = 0) in vec3 at;
layout(location = 1) in vec3 normal;
uniform mat4 matrix;
uniform mat4 place; // of a model
uniform vec3 right;
uniform vec3 up;
uniform vec3 toward;
out float light;
void main() {
  // From above and a bit to the left, as seen on the screen, wherever the board is turned.
  vec3 way = mat3(place) * normal;
  vec3 seen = vec3(dot(way, right), dot(way, up), dot(way, toward));
  light = 0.45 + 0.55 * max(dot(seen, normalize(vec3(-0.35, 0.55, 0.9))), 0.0);
  gl_Position = matrix * place * vec4(at, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
in float light;
uniform vec4 paint;
uniform bool plain; // not lit, for what layers are drawn on
out vec4 result;
void main() {
  // Many parts are black. Without some light of their own, their sides would look the same.
  vec3 color = plain ? paint.rgb : paint.rgb * light + 0.14 * (light - 0.45);
  result = vec4(color * paint.a, paint.a);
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
uniform highp usampler2D states;
out vec2 local;
out float strength;
flat out vec4 box;
flat out uint state;
void main() {
  bool real = object < 0xfffffffeu;
  state = real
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

type Color = [number, number, number];

/** A green board with gold on its pads, which is what most look like. */
const MASK: Color = [0.03, 0.27, 0.13];
const COVERED_COPPER: Color = [0.07, 0.38, 0.18];
const LAMINATE: Color = [0.55, 0.5, 0.33];
const GOLD: Color = [0.85, 0.68, 0.32];
const PRINT: Color = [0.94, 0.94, 0.92];
const HOLE: Color = [0.07, 0.07, 0.07];
const BACKGROUND: Color = [0.33, 0.36, 0.4];

/** Numbers of layers, on each side. */
export const SIDES = {
  top: { copper: 1, overlay: 33, openings: 37 },
  bottom: { copper: 32, overlay: 34, openings: 38 },
};
export const THROUGH = 74;
const HOLES = [81, 82];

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
  /** Draws the shapes of a layer with the program in use. */
  drawLayer: (id: number) => void;
}

interface Loaded {
  vertices: WebGLVertexArrayObject;
  buffer: WebGLBuffer;
}

/** Where what isn't a model is. */
const HERE = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);

export class Stage {
  private solids: Compiled;
  private layers: Compiled;
  private board: Loaded;
  private mesh: Mesh | null = null;
  private models = new Map<Model, Loaded>();

  constructor(private back: Backstage) {
    const { stateWidth, flags } = back;
    this.solids = back.compile(VERTEX, FRAGMENT);
    this.layers = back.compile(
      layerVertex(stateWidth),
      layerFragment(flags.selected, flags.highlighted),
    );
    this.board = this.room();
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

  private loadModel(model: Model): Loaded {
    const known = this.models.get(model);
    if (known) return known;
    const { gl } = this.back;
    const loaded = this.room();
    gl.bufferData(gl.ARRAY_BUFFER, model.corners, gl.STATIC_DRAW);
    this.models.set(model, loaded);
    return loaded;
  }

  private load(mesh: Mesh) {
    if (this.mesh === mesh) return;
    const { gl } = this.back;
    this.mesh = mesh;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.board.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.corners, gl.STATIC_DRAW);
  }

  draw(mesh: Mesh, models: Models, camera: Camera, reach: number, dim: number) {
    const { gl } = this.back;
    this.load(mesh);
    const { width, height } = gl.canvas;
    gl.viewport(0, 0, width, height);
    gl.clearColor(...BACKGROUND, 1);
    gl.clearStencil(0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
    const matrix = camera.matrix(width, height, reach);
    const side = camera.isBelow ? SIDES.bottom : SIDES.top;
    const face = camera.isBelow ? mesh.bottom : mesh.top;

    this.startSolids(matrix, camera);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.STENCIL_TEST);
    gl.stencilFunc(gl.ALWAYS, 1, 0xff);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
    this.drawSection(face, [...MASK, 1], true);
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
    gl.bindTexture(gl.TEXTURE_2D, this.back.states);
    const paint = (ids: number[], color: Color, fade = 0, sharp = false) => {
      gl.uniform3f(layers.at("paint"), ...color);
      gl.uniform1f(layers.at("dim"), fade);
      gl.uniform1i(layers.at("sharp"), sharp ? 1 : 0);
      for (const id of ids) this.back.drawLayer(id);
    };
    const copper = [side.copper, THROUGH];
    gl.stencilFunc(gl.EQUAL, 1, 0xff);
    paint(copper, COVERED_COPPER, dim);
    // Where the mask is open is marked, because only there is copper bare.
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.INCR);
    paint([side.openings], LAMINATE, 0, true);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    gl.stencilFunc(gl.EQUAL, 2, 0xff);
    paint(copper, GOLD, dim);
    gl.stencilFunc(gl.LEQUAL, 1, 0xff);
    paint([side.overlay], PRINT);
    paint(HOLES, HOLE);
    gl.disable(gl.STENCIL_TEST);

    this.startSolids(matrix, camera);
    gl.enable(gl.DEPTH_TEST);
    for (const part of mesh.parts) this.drawPart(part, models, false);
    // What can be seen through doesn't hide what is behind it.
    gl.depthMask(false);
    for (const part of mesh.parts) this.drawPart(part, models, true);
    gl.depthMask(true);
    gl.disable(gl.DEPTH_TEST);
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

  /** Draws what can be seen through of a part, or the rest of it. */
  private drawPart(part: Part, models: Models, clear: boolean) {
    const [r, g, b, opacity] = part.color;
    const lit = (c: number) => (this.back.isSelected(part.object) ? c * 0.4 + 0.6 : c);
    const color = ([r, g, b]: Vector, opacity: number): Parameters<Stage["drawSection"]>[1] => {
      return [lit(r), lit(g), lit(b), opacity];
    };
    const model = this.modelOf(part, models);
    if (!model || !part.model) {
      if (opacity < 1 === clear) this.drawSection(part, color([r, g, b], opacity));
      return;
    }
    const patches = model.patches.filter((patch) => patch.opacity * opacity < 1 === clear);
    if (patches.length === 0) return;
    const { gl } = this.back;
    const [x, y, z, middle] = part.model.frame;
    const place = new Float32Array([...x, 0, ...y, 0, ...z, 0, ...middle, 1]);
    gl.bindVertexArray(this.loadModel(model).vertices);
    gl.uniformMatrix4fv(this.solids.at("place"), false, place);
    for (const patch of patches) {
      this.drawSection(patch, color(patch.color ?? [r, g, b], patch.opacity * opacity));
    }
    gl.uniformMatrix4fv(this.solids.at("place"), false, HERE);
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
