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
  bindings: readonly string[],
  options: Pick<Action, 'allowInInput' | 'repeat'> = {},
) {
  return { id, label, context, bindings, ...options };
}

export const fullscreen = action('window.toggleFullscreen', 'toggleFullscreen', 'global', ['F11'], {
  allowInInput: true,
});

export const settings = action('window.openSettings', 'settings.title', 'global', []);

export const actions = [
  fullscreen,
  settings,
  action('tab.new', 'newTab', 'global', ['Ctrl+t'], { allowInInput: true }),
  action('tab.ordinary', 'ordinaryTab', 'global', [], { allowInInput: true }),
  action('tab.private', 'privateTab', 'global', ['Ctrl+Shift+n'], { allowInInput: true }),
  action('tab.duplicate', 'duplicateTab', 'global', [], { allowInInput: true }),
  action('tab.close', 'closeTab', 'global', ['Ctrl+w'], { allowInInput: true }),
  action('tab.reopen', 'reopenTab', 'global', ['Ctrl+Shift+t'], { allowInInput: true }),
  action('tab.next', 'nextTab', 'global', ['Ctrl+Tab'], { allowInInput: true }),
  action('tab.unload', 'unloadTab', 'global', [], { allowInInput: true }),
  action('tab.others', 'others', 'global', [], { allowInInput: true }),
  action('menu.toggle', 'toggleMenu', 'global', ['Alt']),
  action('menu.dismiss', 'dismissMenu', 'menu', ['Escape']),
  action('tags.next', 'next', 'tags', ['ArrowDown'], { allowInInput: true, repeat: true }),
  action('tags.previous', 'previous', 'tags', ['ArrowUp'], { allowInInput: true, repeat: true }),
  action('tags.accept', 'accept', 'tags', ['Tab'], { allowInInput: true }),
  action('tags.dismiss', 'dismiss', 'tags', ['Escape'], { allowInInput: true }),
  action('tags.submit', 'submit', 'tags', ['Enter'], { allowInInput: true }),
  action('tags.openBackground', 'openTagBackground', 'tags', ['Ctrl+Click']),
  action('tags.openNow', 'openTag', 'tags', ['Ctrl+Shift+Click']),
  action('tags.favorite', 'favoriteTags', 'tags', ['RightClick']),
  action('tags.include', 'includeTag', 'tags', ['Click']),
  action('tags.exclude', 'excludeTag', 'tags', ['Shift+Click']),
  action('post.bookmark', 'bmAdd', 'feed', ['b']),
  action('post.download', 'downloads.download', 'feed', ['Ctrl+s']),
  action('post.saveAs', 'downloads.saveAs', 'feed', []),
  action('post.openPage', 'downloads.browser', 'feed', []),
  action('feed.view', 'openViewer', 'feed', ['DoubleClick', 'Enter']),
  action('panel.dismiss', 'closePanel', 'panel', ['Escape'], { allowInInput: true }),
  action('panel.widen', 'widenPanel', 'divider', ['ArrowLeft'], { repeat: true }),
  action('panel.narrow', 'narrowPanel', 'divider', ['ArrowRight'], { repeat: true }),
  action('panel.reset', 'resetPanel', 'divider', ['DoubleClick', 'Enter', ' ']),
  action('feed.select', 'selectPost', 'feed', ['Click']),
  action('feed.previous', 'previousPost', 'feed', ['ArrowLeft'], { repeat: true }),
  action('feed.next', 'nextPost', 'feed', ['ArrowRight'], { repeat: true }),
  action('feed.scaleUp', 'enlargeCards', 'feed', ['+', 'Ctrl+WheelUp'], { repeat: true }),
  action('feed.scaleDown', 'shrinkCards', 'feed', ['-', '−', 'Ctrl+WheelDown'], { repeat: true }),
  action('viewer.original', 'loadOriginal', 'viewer', ['o']),
  action('viewer.pin', 'viewerPin', 'viewer', ['p']),
  action('viewer.fit', 'viewerFit', 'viewer', ['f']),
  action('viewer.width', 'viewerWidth', 'viewer', ['w']),
  action('viewer.actual', 'viewerActual', 'viewer', ['1']),
  action('viewer.exit', 'viewerExit', 'viewer', ['Escape']),
  action('viewer.download', 'downloads.download', 'viewer', ['Ctrl+s']),
  action('viewer.bookmark', 'bmAdd', 'viewer', ['b']),
  action('viewer.previous', 'previousPost', 'viewer', ['ArrowLeft', 'Ctrl+WheelUp'], {
    repeat: true,
  }),
  action('viewer.next', 'nextPost', 'viewer', ['ArrowRight', 'Ctrl+WheelDown'], { repeat: true }),
  action('viewer.zoomIn', 'zoomIn', 'viewer', ['WheelUp']),
  action('viewer.zoomOut', 'zoomOut', 'viewer', ['WheelDown']),
  action('video.pause', 'videoPause', 'video', [' '], { repeat: false }),
  action('video.back', 'videoBack', 'video', ['Shift+ArrowLeft'], { repeat: true }),
  action('video.forward', 'videoForward', 'video', ['Shift+ArrowRight'], { repeat: true }),
  action('video.louder', 'videoLouder', 'video', ['ArrowUp'], { repeat: true }),
  action('video.quieter', 'videoQuieter', 'video', ['ArrowDown'], { repeat: true }),
  action('video.mute', 'videoMute', 'video', ['m'], { repeat: false }),
  action('video.slower', 'videoSlower', 'video', ['['], { repeat: true }),
  action('video.faster', 'videoFaster', 'video', [']'], { repeat: true }),
  action('video.reset', 'videoReset', 'video', ['Backspace'], { repeat: false }),
  action('video.toggleControls', 'toggleVideoControls', 'video', ['Tab']),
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

const bindings = indexBindings(actions);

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
  return action.bindings.map((binding) => (binding === ' ' ? 'Space' : binding)).join(' / ');
}

export const actionLabel = (action: Action) => t(action.label);
