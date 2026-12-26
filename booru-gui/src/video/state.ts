import type { Preferences } from '../bridge/types';
export type Bounds = {
  x: number;
  y: number;
  width: number;
  height: number;
  viewport: number;
  feed: boolean;
};
type Rect = Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom'>;
export function automatic(
  kind: string | null | undefined,
  p: Preferences['playback'],
  feed: boolean,
) {
  const i = feed ? 0 : 1;
  return kind === 'animation' ? p.animation[i] : kind === 'video' && !p.external && p.video[i];
}
export function clip(r: Rect, parent: Rect, viewport: number, feed: boolean): Bounds | undefined {
  const x = Math.ceil(Math.max(0, r.left, parent.left)),
    y = Math.ceil(Math.max(0, r.top, parent.top));
  const width = Math.floor(Math.min(r.right, parent.right, viewport)) - x,
    height = Math.floor(Math.min(r.bottom, parent.bottom)) - y;
  if (width > 0 && height > 0) return { x, y, width, height, viewport, feed };
}
