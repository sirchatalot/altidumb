// Pure clamping helpers for movable and resizable dialogs.

/** Keeps a moved dialog within the viewport. */
export function clampDialogPosition(
  x: number,
  y: number,
  width: number,
  height: number,
  viewWidth: number,
  viewHeight: number,
): [number, number] {
  const left = Math.max(0, Math.min(x, Math.max(0, viewWidth - width)));
  const top = Math.max(0, Math.min(y, Math.max(0, viewHeight - height)));
  return [left, top];
}

/** Keeps a resized dialog above its minimum size and within the viewport from its top-left corner. */
export function clampDialogSize(
  width: number,
  height: number,
  left: number,
  top: number,
  minWidth: number,
  minHeight: number,
  viewWidth: number,
  viewHeight: number,
): [number, number] {
  const maxWidth = Math.max(minWidth, viewWidth - Math.max(0, left));
  const maxHeight = Math.max(minHeight, viewHeight - Math.max(0, top));
  return [
    Math.max(minWidth, Math.min(width, maxWidth)),
    Math.max(minHeight, Math.min(height, maxHeight)),
  ];
}
