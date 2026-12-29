import assert from "node:assert/strict";
import { test } from "node:test";
import type { Solid } from "../src/api.ts";
import { Camera, CORNER, HOLE, mesh, unpack, type Mesh, type Part, type Vector } from "../src/solid.ts";

type Vector2 = [number, number];

const near = (a: number, b: number, slack = 1e-6) =>
  assert.ok(Math.abs(a - b) <= slack, `${a} instead of ${b}`);
const nearPoint = (a: readonly number[], b: readonly number[]) => a.forEach((v, i) => near(v, b[i]));

/** A board of 1000 by 500 with a hole of 100 by 100, clockwise, and a part on each side. */
const solid: Solid = [
  {
    board: {
      rings: [
        [0, 0, 1000, 0, 1000, 500, 0, 500],
        [400, 200, 400, 300, 500, 300, 500, 200],
      ],
      triangles: [
        [0, 0, 1000, 0, 1000, 200, 0, 0, 1000, 200, 0, 200],
        [0, 300, 1000, 300, 1000, 500, 0, 300, 1000, 500, 0, 500],
        [0, 200, 400, 200, 400, 300, 0, 200, 400, 300, 0, 300],
        // Clockwise, as those of an outline can be.
        [500, 200, 1000, 300, 1000, 200, 500, 200, 500, 300, 1000, 300],
      ].flat(),
    },
    holes: [],
    bodies: [
      {
        object: 7,
        shape: {
          // Clockwise as well.
          rings: [[100, 100, 100, 200, 200, 200, 200, 100]],
          triangles: [100, 100, 200, 100, 200, 200, 100, 100, 200, 200, 100, 200],
        },
        low: 0,
        high: 40,
        color: [255, 0, 0],
        opacity: 1,
        is_bottom: false,
        model: null,
      },
      {
        object: 9,
        shape: {
          rings: [[600, 100, 700, 100, 700, 200, 600, 200]],
          triangles: [600, 100, 700, 100, 700, 200, 600, 100, 700, 200, 600, 200],
        },
        low: 5,
        high: 25,
        color: [0, 0, 255],
        opacity: 0.5,
        is_bottom: true,
        // Turned over, with its middle at that of the block.
        model: { id: "M", frame: [[1, 0, 0], [0, -1, 0], [0, 0, -1], [650, 150, -5]] },
      },
    ],
  },
  60,
];
const area: [number, number, number, number] = [0, 0, 1000, 500];

/** The volume that triangles enclose, if all of them face outwards. */
function volume({ corners }: Mesh, sections: Pick<Part, "first" | "count">[]): number {
  let six = 0;
  for (const { first, count } of sections) {
    for (let i = first; i < first + count; i += 3) {
      const [a, b, c] = [i, i + 1, i + 2].map((n) => corners.slice(n * CORNER, n * CORNER + 3));
      six += a[0] * (b[1] * c[2] - b[2] * c[1]);
      six += a[1] * (b[2] * c[0] - b[0] * c[2]);
      six += a[2] * (b[0] * c[1] - b[1] * c[0]);
      // The surface faces the way that its corners go around.
      const [u, v] = [b, c].map((p) => [p[0] - a[0], p[1] - a[1], p[2] - a[2]]);
      const across = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      const normal = corners.slice(i * CORNER + 3, i * CORNER + 6);
      assert.ok(across[0] * normal[0] + across[1] * normal[1] + across[2] * normal[2] > 0);
    }
  }
  return six / 6;
}

test("boards and parts are closed, and have the volume they should", () => {
  const made = mesh(solid, area);
  near(volume(made, [made.top, made.bottom, made.sides]), (1000 * 500 - 100 * 100) * 60, 1);
  near(volume(made, [made.parts[0]]), 100 * 100 * 40, 1);
  near(volume(made, [made.parts[1]]), 100 * 100 * 20, 1);
});

test("parts stand on their side of the board", () => {
  const made = mesh(solid, area);
  const heights = made.parts.map(({ first, count }) => {
    const z = Array.from({ length: count }, (_, i) => made.corners[(first + i) * CORNER + 2]);
    return [Math.min(...z), Math.max(...z)];
  });
  assert.deepEqual(heights, [
    [30, 70],
    [-55, -35],
  ]);
});

test("a footprint, which has no board, gets one", () => {
  const made = mesh([{ board: { rings: [], triangles: [] }, bodies: [], holes: [] }, 62], [0, 0, 10, 20]);
  near(volume(made, [made.top, made.bottom, made.sides]), 10 * 20 * 62, 0.01);
});

test("a camera turns the board as asked", () => {
  const camera = new Camera();
  camera.look(90);
  // The board turns counterclockwise, so what was on the right is at the top.
  nearPoint(camera.toScreen([1, 0, 0]), [0, 1]);
  camera.look(0, 90);
  // Tilted back, its top side can only just be seen, and heights go up.
  nearPoint(camera.toScreen([0, 0, 1]), [0, 1]);
  camera.look(0, 45);
  assert.ok(!camera.isBelow);
  assert.ok(camera.toScreen([0, 0, 1])[1] > 0.7);
  camera.look(0);
  camera.rotate(0, 180, 0);
  assert.ok(camera.isBelow);
  nearPoint(camera.toScreen([1, 0, 0]), [-1, 0]);
  nearPoint(camera.toScreen([0, 1, 0]), [0, 1]);
});

test("what a camera turns or zooms around stays where it is", () => {
  for (const distance of [Infinity, 2000]) {
    const camera = new Camera();
    camera.distance = distance;
    camera.at = [500, 250, 0];
    camera.scale = 2;
    const point: Vector = [120, 340, 30];
    const before = camera.toScreen(point);
    camera.rotate(20, -35, 70, point);
    nearPoint(camera.toScreen(point), before);
    camera.zoom(5, point);
    nearPoint(camera.toScreen(point), before);
    // And it is found again from there.
    nearPoint(camera.toBoard(before, 30), point);
  }
});

test("many small turns leave a right angle right", () => {
  const camera = new Camera();
  for (let i = 0; i < 10_000; i++) camera.rotate(0.7, 0.3, -0.2);
  const { right, up, toward } = camera;
  const dot = (a: Vector, b: Vector) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  for (const [a, b] of [[right, up], [up, toward], [toward, right]]) near(dot(a, b), 0);
  for (const a of [right, up, toward]) near(dot(a, a), 1);
});

test("all of a board fits, however it is turned", () => {
  for (const distance of [Infinity, 2000]) {
    const camera = new Camera();
    camera.distance = distance;
    for (const [turn, tilt] of [[0, 0], [90, 0], [45, 55], [10, 89], [0, 180]]) {
      camera.look(turn, tilt);
      camera.scale = camera.fit(area, 60, 800, 600);
      let most = 0;
      for (const x of [0, 1000]) {
        for (const y of [0, 500]) {
          for (const z of [-30, 30]) {
            const [across, up] = camera.toScreen([x, y, z]);
            most = Math.max(most, Math.abs(across) / 400, Math.abs(up) / 300);
          }
        }
      }
      near(most, 1);
    }
  }
});

test("the matrix agrees with where points are on the screen", () => {
  const camera = new Camera();
  camera.look(30, 50);
  camera.at = [100, 200, 5];
  camera.scale = 3;
  const m = camera.matrix(800, 600, 5000);
  const [x, y, z] = [420, -60, 33];
  const row = (i: number) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i];
  const [across, up] = camera.toScreen([x, y, z]);
  near(row(0) * 400, across, 1e-3);
  near(row(1) * 300, up, 1e-3);
  near(row(3), 1);
  // What is nearer to the viewer has less depth, and everything within reach has some between -1 and 1.
  const depth = (point: Vector) => m[2] * point[0] + m[6] * point[1] + m[10] * point[2] + m[14];
  assert.ok(depth([420, -60, 60]) < depth([420, -60, 33]));
  near(depth(camera.at), 0);
  assert.ok(Math.abs(depth([4000, 200, 5])) < 1);
});

test("with perspective, what is nearer looks larger, and is found where it is seen", () => {
  const camera = new Camera();
  camera.look(30, 50);
  camera.at = [100, 200, 5];
  camera.scale = 3;
  camera.distance = 2000;
  const m = camera.matrix(800, 600, 5000);
  const seen = ([x, y, z]: Vector) => {
    const row = (i: number) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i];
    return [row(0) / row(3), row(1) / row(3), row(2) / row(3)];
  };
  for (const point of [[420, -60, 33], [100, 200, 5], [-300, 500, -31]] as Vector[]) {
    const [across, up] = camera.toScreen(point);
    const [x, y, depth] = seen(point);
    near(x * 400, across, 1e-2);
    near(y * 300, up, 1e-2);
    assert.ok(Math.abs(depth) < 1);
    nearPoint(camera.toBoard([across, up], point[2]), point);
  }
  const length = (a: Vector, b: Vector) => {
    const [from, to] = [camera.toScreen(a), camera.toScreen(b)];
    return Math.hypot(to[0] - from[0], to[1] - from[1]);
  };
  camera.look(0);
  camera.at = [0, 0, 0];
  assert.ok(length([0, 0, 200], [100, 0, 200]) > length([0, 0, 0], [100, 0, 0]) * 1.3);
  assert.ok(seen([0, 0, 0]).length === 3);
  // A part is found by the ray through where it is seen.
  const made = mesh(solid, area);
  camera.at = [500, 250, 0];
  camera.scale = 1;
  const top = camera.toScreen([150, 150, 90]);
  assert.equal(camera.partAt(made, top)?.object, 7);
});

test("a click finds the part in front", () => {
  const made = mesh(solid, area);
  const camera = new Camera();
  camera.look(0);
  const at = (point: Vector) => camera.partAt(made, camera.toScreen(point))?.object;
  assert.equal(at([150, 150, 0]), 7);
  assert.equal(at([300, 150, 0]), undefined);
  assert.equal(at([650, 150, 0]), undefined, "it is behind the board");
  camera.rotate(0, 180, 0);
  assert.equal(at([650, 150, 0]), 9);
  assert.equal(at([150, 150, 0]), undefined);
  // Along the board, the side of a part is seen.
  camera.look(0, 90);
  assert.equal(at([150, 0, 50]), 7);
  assert.equal(at([150, 0, 90]), undefined);
});

/** One model with two colors: a triangle at the height 20, and another at 10. */
function packed(): ArrayBuffer {
  const words = new DataView(new ArrayBuffer(4 * (3 + 2 * (2 + 3 * CORNER))));
  let at = 0;
  const int = (value: number) => words.setInt32((at += 4) - 4, value, true);
  const float = (value: number) => words.setFloat32((at += 4) - 4, value, true);
  int(1);
  words.setUint8(at, "M".charCodeAt(0));
  at += 4;
  int(2);
  for (const [color, z] of [[0x80ff8000, 20], [0, 10]]) {
    int(color);
    int(3);
    for (const [x, y] of [[-40, -40], [40, -40], [40, 40]]) [x, y, z, 0, 0, 1].forEach(float);
  }
  return words.buffer;
}

test("models are unpacked, and are clicked by their own shape", () => {
  const models = unpack(packed());
  const model = models.get("M")!;
  assert.deepEqual(model.patches, [
    { color: [1, 128 / 255, 0], opacity: 128 / 255, first: 0, count: 3 },
    { color: null, opacity: 1, first: 3, count: 3 },
  ]);
  assert.equal(model.corners.length, 6 * CORNER);
  assert.equal(model.corners[2], 20);
  const made = mesh(solid, area);
  // From the bottom side of the board, 30 below its middle, and 5 more.
  assert.deepEqual(made.parts[1].model?.frame[3], [650, 150, -35]);
  const camera = new Camera();
  camera.look(0);
  camera.rotate(0, 180, 0);
  const at = (point: Vector) => camera.partAt(made, camera.toScreen(point), models)?.object;
  // The model is a triangle, and its Y points the other way. The block is there in both places.
  assert.equal(at([670, 140, 0]), 9);
  assert.equal(at([630, 120, 0]), undefined);
  assert.equal(camera.partAt(made, camera.toScreen([630, 120, 0]))?.object, 9);
});

test("holes are open on the sides that they reach", () => {
  const hole = { object: 1, at: [50, 60] as Vector2, size: [40, 20] as Vector2, corner: 10, plated: true };
  const [own, thickness] = solid;
  const { holes } = mesh(
    [
      {
        ...own,
        holes: [
          { ...hole, angle: 0, from: 0, to: null },
          { ...hole, angle: Math.PI / 2, from: 0, to: 12, plated: false },
          { ...hole, angle: 0, from: 12, to: null },
          { ...hole, angle: 0, from: 12, to: 20 },
        ],
      },
      thickness,
    ],
    [0, 0, 1, 1],
  );
  const half = thickness / 2;
  const rows = (all: Float32Array) =>
    Array.from({ length: all.length / HOLE }, (_, i) => [...all.slice(i * HOLE, (i + 1) * HOLE)]);
  const [through, blind, ...none] = rows(holes.top);
  assert.equal(none.length, 0);
  nearPoint(through, [50, 60, 1, 0, 20, 10, 10, 1, half, -half]);
  nearPoint(blind, [50, 60, 0, 1, 20, 10, 10, 0, half, half - 12]);
  const [again, below, ...others] = rows(holes.bottom);
  assert.equal(others.length, 0);
  nearPoint(again, [50, 60, 1, 0, 20, 10, 10, 1, -half, half]);
  nearPoint(below, [50, 60, 1, 0, 20, 10, 10, 1, -half, half - 12]);
});
