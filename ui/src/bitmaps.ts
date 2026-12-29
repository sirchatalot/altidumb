// Turns pictures into Windows bitmaps, which is what sheets keep.

/** Points of a picture: red, green, blue and opacity for each, from the top left. */
export interface Pixels {
  width: number;
  height: number;
  data: Uint8ClampedArray | Uint8Array;
}

/** A bitmap with 24 bits for each point, as Altium writes them. What can be seen through becomes white. */
export function bitmap({ width, height, data }: Pixels): Uint8Array<ArrayBuffer> {
  const start = 54;
  // Rows are as long as a number of four bytes, and go from the bottom to the top.
  const row = Math.ceil((width * 3) / 4) * 4;
  const out = new Uint8Array(start + row * height);
  const numbers = new DataView(out.buffer);
  out.set([0x42, 0x4d]);
  numbers.setUint32(2, out.length, true);
  numbers.setUint32(10, start, true);
  numbers.setUint32(14, 40, true);
  numbers.setInt32(18, width, true);
  numbers.setInt32(22, height, true);
  numbers.setUint16(26, 1, true);
  numbers.setUint16(28, 24, true);
  // 96 points in an inch.
  numbers.setInt32(38, 3780, true);
  numbers.setInt32(42, 3780, true);
  for (let y = 0; y < height; y++) {
    let to = start + (height - 1 - y) * row;
    for (let from = y * width * 4; from < (y + 1) * width * 4; from += 4) {
      const opacity = data[from + 3] / 255;
      for (const color of [2, 1, 0]) out[to++] = Math.round(data[from + color] * opacity + 255 * (1 - opacity));
    }
  }
  return out;
}

/** The size that a picture is kept in: its own, unless a side is longer than `most`. */
export function reduced(width: number, height: number, most: number): [number, number] {
  const by = Math.min(1, most / Math.max(width, height));
  return [Math.max(1, Math.round(width * by)), Math.max(1, Math.round(height * by))];
}

/** The second corner of a box with some proportions, as large as the pointer asks for. */
export function proportional([x, y]: [number, number], [toX, toY]: [number, number], ratio: number): [number, number] {
  const width = Math.max(Math.abs(toX - x), Math.abs(toY - y) * ratio);
  return [x + (toX < x ? -width : width), y + (toY < y ? -width / ratio : width / ratio)];
}
