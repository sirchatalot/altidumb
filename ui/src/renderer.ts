// Draws the shapes packed by the `scene` crate.

const FLOATS_PER_SHAPE = 7;

const VERTEX = `#version 300 es
layout(location = 0) in vec2 center;
layout(location = 1) in vec2 axis;
layout(location = 2) in vec3 size; // half width, corner radius, hole radius
uniform vec2 viewCenter;
uniform vec2 viewport; // in pixels
uniform float scale;   // pixels per mil
out vec2 local;
flat out vec2 halfSize;
flat out float corner;
flat out float hole;
flat out float coverage;
void main() {
  float halfLength = length(axis);
  vec2 along = halfLength > 0.0 ? axis / halfLength : vec2(1.0, 0.0);
  vec2 trueSize = vec2(halfLength, size.x) * scale;
  // Shapes thinner than a pixel stay one pixel wide but fade, so they don't flicker or vanish.
  halfSize = max(trueSize, vec2(0.5));
  coverage = clamp(trueSize.y / 0.5, 0.3, 1.0);
  corner = min(size.y * scale, min(halfSize.x, halfSize.y));
  hole = size.z * scale;
  vec2 unit = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
  local = unit * (halfSize + 1.0);
  vec2 offset = along * local.x + vec2(-along.y, along.x) * local.y;
  gl_Position = vec4(((center - viewCenter) * scale + offset) * 2.0 / viewport, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
flat in vec2 halfSize;
flat in float corner;
flat in float hole;
flat in float coverage;
uniform vec4 color;
out vec4 result;
void main() {
  vec2 q = abs(local) - halfSize + corner;
  float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
  if (hole > 0.0) edge = max(edge, hole - length(local));
  float alpha = clamp(0.5 - edge, 0.0, 1.0) * coverage * color.a;
  if (alpha <= 0.0) discard;
  result = vec4(color.rgb * alpha, alpha);
}`;

export interface View {
  x: number;
  y: number;
  /** Device pixels per mil. */
  scale: number;
}

interface Batch {
  color: Float32Array;
  count: number;
  vertices: WebGLVertexArrayObject;
  buffer: WebGLBuffer;
}

export class Renderer {
  private gl: WebGL2RenderingContext;
  private uniforms: Record<"viewCenter" | "viewport" | "scale" | "color", WebGLUniformLocation>;
  private groups: Record<"board" | "overlay", Batch[]> = { board: [], overlay: [] };

  constructor(private canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { antialias: false, alpha: false });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;
    const program = link(gl);
    const uniform = (name: string) => gl.getUniformLocation(program, name)!;
    this.uniforms = {
      viewCenter: uniform("viewCenter"),
      viewport: uniform("viewport"),
      scale: uniform("scale"),
      color: uniform("color"),
    };
    gl.useProgram(program);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0, 0, 0, 1);
  }

  /** Replaces everything in a group with packed layers. */
  load(group: "board" | "overlay", data: ArrayBuffer) {
    const { gl } = this;
    const words = new Uint32Array(data);
    const batches = this.groups[group];
    const layers = words[0];
    let at = 1;
    for (let i = 0; i < layers; i++) {
      const color = new Float32Array(data, at * 4, 4);
      const count = words[at + 4];
      const shapes = new Float32Array(data, (at + 5) * 4, count * FLOATS_PER_SHAPE);
      at += 5 + shapes.length;
      const batch = (batches[i] ??= this.createBatch());
      batch.color = color;
      batch.count = count;
      gl.bindBuffer(gl.ARRAY_BUFFER, batch.buffer);
      gl.bufferData(gl.ARRAY_BUFFER, shapes, group === "board" ? gl.STATIC_DRAW : gl.STREAM_DRAW);
    }
    for (const unused of batches.splice(layers)) {
      gl.deleteBuffer(unused.buffer);
      gl.deleteVertexArray(unused.vertices);
    }
  }

  private createBatch(): Batch {
    const { gl } = this;
    const vertices = gl.createVertexArray()!;
    const buffer = gl.createBuffer()!;
    gl.bindVertexArray(vertices);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    const stride = FLOATS_PER_SHAPE * 4;
    [2, 2, 3].reduce((offset, size, location) => {
      gl.enableVertexAttribArray(location);
      gl.vertexAttribPointer(location, size, gl.FLOAT, false, stride, offset);
      gl.vertexAttribDivisor(location, 1);
      return offset + size * 4;
    }, 0);
    return { color: new Float32Array(4), count: 0, vertices, buffer };
  }

  draw(view: View) {
    const { gl, canvas, uniforms } = this;
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.uniform2f(uniforms.viewCenter, view.x, view.y);
    gl.uniform2f(uniforms.viewport, canvas.width, canvas.height);
    gl.uniform1f(uniforms.scale, view.scale);
    for (const batch of [...this.groups.board, ...this.groups.overlay]) {
      gl.uniform4fv(uniforms.color, batch.color);
      gl.bindVertexArray(batch.vertices);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, batch.count);
    }
  }

  /** Waits until everything drawn so far has really been drawn. For measuring only. */
  finish(): Uint8Array {
    const pixel = new Uint8Array(4);
    const { gl, canvas } = this;
    gl.readPixels(canvas.width / 2, canvas.height / 2, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
    return pixel;
  }

  get description(): string {
    const info = this.gl.getExtension("WEBGL_debug_renderer_info");
    return String(this.gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : this.gl.RENDERER));
  }
}

function link(gl: WebGL2RenderingContext): WebGLProgram {
  const program = gl.createProgram()!;
  for (const [type, source] of [
    [gl.VERTEX_SHADER, VERTEX],
    [gl.FRAGMENT_SHADER, FRAGMENT],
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
  return program;
}
