import catalog from '../../../booru-storage/src/preferences/actions.json';
import { t, type MessageKey } from '../text/catalog';

export type Context =
  'global' | 'tags' | 'feed' | 'panel' | 'divider' | 'menu' | 'viewer' | 'video' | 'modal';

export type Action = {
  id: string;
  label: MessageKey;
  context: Context;
  bindings: readonly string[];
  allowInInput?: boolean;
  repeat?: boolean;
};

function action<T extends string>(
  id: T,
  label: MessageKey,
  context: Context,

  options: Pick<Action, 'allowInInput' | 'repeat'> = {},
) {
  return {
    id,
    label,
    context,
    bindings: catalog[id as keyof typeof catalog][1] as string[],
    ...options,
  };
}

export const fullscreen = action('window.toggleFullscreen', 'toggleFullscreen', 'global', {
  allowInInput: true,
});

export const settings = action('window.openSettings', 'settings.title', 'global');

export const actions = [
  fullscreen,
  action('viewer.details', 'errorDetails', 'viewer'),
  action('viewer.retry', 'search.retry', 'viewer'),
  action('viewer.pan', 'panImage', 'viewer'),
  action('viewer.menu', 'showImageMenu', 'viewer'),
  action('feed.menu', 'showImageMenu', 'feed'),
  settings,
  action('tab.new', 'newTab', 'global', { allowInInput: true }),
  action('tab.ordinary', 'ordinaryTab', 'global', { allowInInput: true }),
  action('tab.private', 'privateTab', 'global', { allowInInput: true }),
  action('tab.duplicate', 'duplicateTab', 'global', { allowInInput: true }),
  action('tab.close', 'closeTab', 'global', { allowInInput: true }),
  action('tab.reopen', 'reopenTab', 'global', { allowInInput: true }),
  action('tab.next', 'nextTab', 'global', { allowInInput: true }),
  action('tab.unload', 'unloadTab', 'global', { allowInInput: true }),
  action('tab.others', 'others', 'global', { allowInInput: true }),
  action('menu.toggle', 'toggleMenu', 'global'),
  action('menu.dismiss', 'dismissMenu', 'menu'),
  action('tags.next', 'next', 'tags', { allowInInput: true, repeat: true }),
  action('tags.previous', 'previous', 'tags', { allowInInput: true, repeat: true }),
  action('tags.accept', 'accept', 'tags', { allowInInput: true }),
  action('tags.dismiss', 'dismiss', 'tags', { allowInInput: true }),
  action('tags.submit', 'submit', 'tags', { allowInInput: true }),
  action('tags.openBackground', 'openTagBackground', 'tags'),
  action('tags.openNow', 'openTag', 'tags'),
  action('tags.favorite', 'favoriteTags', 'tags'),
  action('tags.include', 'includeTag', 'tags'),
  action('tags.exclude', 'excludeTag', 'tags'),
  action('post.bookmark', 'bmAdd', 'feed'),
  action('post.download', 'downloads.download', 'feed'),
  action('post.saveAs', 'downloads.saveAs', 'feed'),
  action('post.openPage', 'downloads.browser', 'feed'),
  action('feed.view', 'openViewer', 'feed'),
  action('panel.dismiss', 'closePanel', 'panel', { allowInInput: true }),
  action('panel.widen', 'widenPanel', 'divider', { repeat: true }),
  action('panel.narrow', 'narrowPanel', 'divider', { repeat: true }),
  action('panel.reset', 'resetPanel', 'divider'),
  action('feed.select', 'selectPost', 'feed'),
  action('feed.previous', 'previousPost', 'feed', { repeat: true }),
  action('feed.next', 'nextPost', 'feed', { repeat: true }),
  action('feed.scaleUp', 'enlargeCards', 'feed', { repeat: true }),
  action('feed.scaleDown', 'shrinkCards', 'feed', { repeat: true }),
  action('viewer.original', 'loadOriginal', 'viewer'),
  action('viewer.pin', 'viewerPin', 'viewer'),
  action('viewer.fit', 'viewerFit', 'viewer'),
  action('viewer.width', 'viewerWidth', 'viewer'),
  action('viewer.actual', 'viewerActual', 'viewer'),
  action('viewer.exit', 'viewerExit', 'viewer'),
  action('viewer.download', 'downloads.download', 'viewer'),
  action('viewer.bookmark', 'bmAdd', 'viewer'),
  action('viewer.previous', 'previousPost', 'viewer', {
    repeat: true,
  }),
  action('viewer.next', 'nextPost', 'viewer', { repeat: true }),
  action('viewer.zoomIn', 'zoomIn', 'viewer'),
  action('viewer.zoomOut', 'zoomOut', 'viewer'),
  action('video.pause', 'videoPause', 'video', { repeat: false }),
  action('video.back', 'videoBack', 'video', { repeat: true }),
  action('video.forward', 'videoForward', 'video', { repeat: true }),
  action('video.louder', 'videoLouder', 'video', { repeat: true }),
  action('video.quieter', 'videoQuieter', 'video', { repeat: true }),
  action('video.mute', 'videoMute', 'video', { repeat: false }),
  action('video.slower', 'videoSlower', 'video', { repeat: true }),
  action('video.faster', 'videoFaster', 'video', { repeat: true }),
  action('video.reset', 'videoReset', 'video', { repeat: false }),
  action('video.toggleControls', 'toggleVideoControls', 'video'),
] as const;

export type ActionId = (typeof actions)[number]['id'];

export function indexBindings<T extends Action>(entries: readonly T[]) {
  const contexts = new Map<Context, Map<string, T>>();
  for (const entry of entries) {
    const bindings = contexts.get(entry.context) ?? new Map<string, T>();
    for (const binding of entry.bindings) {
      if (
        bindings.has(binding) ||
        contexts.get('global')?.has(binding) ||
        (entry.context === 'global' && [...contexts.values()].some((other) => other.has(binding)))
      ) {
        throw new Error(`Duplicate binding: ${binding} in ${entry.context}`);
      }
      bindings.set(binding, entry);
    }
    contexts.set(entry.context, bindings);
  }
  return contexts;
}

let bindings = indexBindings(actions);
let custom: Record<string, string[]> = {};
export function activate(map: Record<string, string[]>) {
  const index = indexBindings(actions.map((a) => ({ ...a, bindings: map[a.id] ?? a.bindings })));
  custom = map;
  bindings = index;
}
export function effective(a: Action) {
  return custom[a.id] ?? a.bindings;
}

export function lookup(binding: string, context: Context, global = false) {
  return (
    bindings.get(context)?.get(binding) ??
    (global ? bindings.get('global')?.get(binding) : undefined)
  );
}

export type Modifiers = Pick<KeyboardEvent, 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>;

export function chord(event: Modifiers, key: string, shift = event.shiftKey) {
  return [
    event.ctrlKey && 'Ctrl',
    event.altKey && 'Alt',
    shift && 'Shift',
    event.metaKey && 'Meta',
    key,
  ]
    .filter(Boolean)
    .join('+');
}

export function bindingLabel(action: Action) {
  return effective(action)
    .map((binding) => (binding === ' ' ? 'Space' : binding))
    .join(' / ');
}

export const actionLabel = (action: Action) => t(action.label);
