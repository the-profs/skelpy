/** Pointer gestures that exist for a finger and for a mouse. Hover is not an action. */
export const pointerGestures = {
  press: "pointerdown",
  drag: "pointermove",
  hover: null,
} as const;

/** A row becomes a column when the window is narrow. */
export function direction(width: number): "row" | "column" {
  return width < 640 ? "column" : "row";
}

/** The first visible row while a finger or a mouse drags a scroll window. */
export function rowIndex(scrollTop: number, rowHeight: number): number {
  if (rowHeight <= 0) return 0;
  return Math.max(0, Math.floor(scrollTop / rowHeight));
}

export const FRAME_MS = 16;
