// Place, Graphic: puts a picture from a file on a sheet.

import { open } from "@tauri-apps/plugin-dialog";
import { api, type Point } from "./api";
import { change, fileName } from "./app";
import { bitmap, proportional, reduced } from "./bitmaps";
import type { Space } from "./space";
import { t } from "./language.ts";

/** Points along a side. More can't be seen on paper, and sheets keep pictures without much packing. */
const MOST = 1600;

/** Reads a picture as the browser does, so that it can be in any format that it knows. */
async function decode(bytes: ArrayBuffer, isDrawing: boolean) {
  const url = URL.createObjectURL(new Blob([bytes], isDrawing ? { type: "image/svg+xml" } : {}));
  try {
    const image = new Image();
    image.src = url;
    await image.decode().catch(() => {
      throw new Error(t("This picture can't be read"));
    });
    // Drawings without a size of their own get one.
    const [width, height] = reduced(image.naturalWidth || MOST, image.naturalHeight || MOST, MOST);
    const canvas = document.createElement("canvas");
    Object.assign(canvas, { width, height });
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0, width, height);
    return context.getImageData(0, 0, width, height);
  } finally {
    URL.revokeObjectURL(url);
  }
}

function base64(bytes: Uint8Array): string {
  let text = "";
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) text += String.fromCharCode(...bytes.subarray(i, i + step));
  return btoa(text);
}

export async function placePicture(space: Space) {
  const extensions = ["png", "jpg", "jpeg", "bmp", "gif", "webp", "svg"];
  const path = await open({ filters: [{ name: t("Pictures"), extensions }] });
  if (!path) return;
  const pixels = await decode(await api.readPicture(path), /\.svg$/i.test(path));
  await api.choosePicture(fileName(path), base64(bitmap(pixels)));
  const ratio = pixels.width / pixels.height;
  const going = space.startTool();
  const from = await space.choose(t("Place Graphic: First Corner"), { snap: true });
  const to =
    from &&
    (await space.choose(t("Place Graphic: Second Corner"), {
      snap: true,
      preview: (at) => {
        const [x, y] = proportional(from, at, ratio);
        const corners: Point[] = [from, [x, from[1]], [x, y], [from[0], y]];
        return corners.map((corner, i): [Point, Point] => [corner, corners[(i + 1) % 4]]);
      },
    }));
  if (from && to) {
    const corner = proportional(from, to, ratio);
    if (corner[0] !== from[0]) await change(space, () => ({ type: "placePicture", corners: [from, corner] }));
  }
  if (going()) space.stopTool();
}
