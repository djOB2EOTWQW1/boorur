export const gap = 12;

export const galleryCapacity = (focused: boolean) => (focused ? 126 : 128);

export function geometry(container: number, viewportHeight = 0, capacity = 128, scale = 1) {
  // Reserve one partially visible card per lane. On large displays prefer
  // wider columns so even 16:9 thumbnails normally fill their entire slot.
  let columns = Math.min(
    capacity / 2,
    Math.max(1, Math.floor((container + gap) / (180 * scale + gap))),
  );
  const minHeight = () =>
    Math.max(1, Math.ceil(viewportHeight / (Math.floor(capacity / columns) - 1)) - gap);
  while (columns > 1 && minHeight() > (((container + gap) / columns - gap) * 9) / 16) columns--;
  const floor = minHeight();
  const width = Math.max(1, (container - (columns - 1) * gap) / columns);
  return {
    columns,
    width,
    height: (w: number, h: number) => Math.max(floor, w > 0 && h > 0 ? (width * h) / w : width),
  };
}

type Bounds = { start: number; end: number };
type Item = Bounds & { index: number };
export function visible<T extends Item>(items: T[], top: number, height: number, capacity = 128) {
  return items.filter((item) => item.end > top && item.start < top + height).slice(0, capacity);
}

export function anchorAt(items: Item[], top: number) {
  if (top <= 0) return;
  // Prefer the closest top edge, including a card spanning several screens.
  const item =
    items.filter((i) => i.start <= top && i.end > top).at(-1) ?? items.find((i) => i.start > top);
  if (item) return { index: item.index, offset: top - item.start };
}

export function position(anchor: NonNullable<ReturnType<typeof anchorAt>>, item: Bounds) {
  return Math.max(0, Math.min(item.start + anchor.offset, item.end - 1));
}

export function nearEnd(top: number, height: number, total: number) {
  return height > 0 && total - top - height <= height * 1.5;
}
