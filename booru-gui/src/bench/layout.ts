export const count = 10_000;
export const gap = 12;
export const step = 240 + gap;
export const overscan = 3;

export function columnsFor(width: number) {
  return Math.max(1, Math.floor((width + gap) / (180 + gap)));
}

export function reflow(top: number, oldColumns: number, columns: number, previous = -1) {
  const offset = Math.max(0, top);
  const row = Math.floor(offset / step);
  // Retain the same card throughout a drag, even when it is no longer first.
  const anchor = Math.floor(previous / oldColumns) === row ? previous : row * oldColumns;
  return { anchor, top: Math.floor(anchor / columns) * step + (offset % step) };
}

export function maxCards(height: number, columns: number) {
  return (Math.ceil(height / step) + 2 * overscan + 2) * columns;
}
