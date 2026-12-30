import { availabilityReason } from '../text/bridge';
import { t } from '../text/catalog';
import type { Availability, Capabilities, Preferences, SearchPost } from '../bridge/types';
export type Bounds = {
  x: number;
  y: number;
  width: number;
  height: number;
  viewport: number;
  feed: boolean;
};
export function canToggleExternalPlayer(status: Availability, selected: boolean): boolean {
  return status === 'available' || (status === 'missing_external_mpv' && selected);
}

export function playbackReason(
  post: SearchPost,
  capabilities: Capabilities,
  external: boolean,
  privateTab: boolean,
): string | undefined {
  const kind = post.playback_kind ?? post.media?.kind;
  const status =
    kind === 'video'
      ? external
        ? capabilities.external_player
        : capabilities.video
      : capabilities.animation;
  if (external && privateTab && kind === 'video' && status === 'available')
    return t('playbackPrivacy');
  return availabilityReason(status) ?? (post.has_original ? undefined : t('viewerNoSource'));
}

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
