import { chord, lookup, type ActionId, type Context, type Modifiers } from './registry';

type Key = Partial<Pick<KeyboardEvent, 'getModifierState'>> &
  Modifiers &
  Pick<KeyboardEvent, 'key' | 'repeat' | 'isComposing' | 'defaultPrevented'>;

export function resolveKey(
  event: Key,
  editing: boolean,
  context: Context = 'global',
  available?: (id: ActionId) => boolean,
): ActionId | undefined {
  if (event.getModifierState?.('AltGraph')) return;
  if (event.defaultPrevented || event.isComposing || event.key === 'Alt' || event.key === 'Process')
    return;
  if (editing && !event.ctrlKey && !event.altKey && !event.metaKey && event.key.length === 1)
    return;
  const key = /^[A-Z]$/.test(event.key) ? event.key.toLowerCase() : event.key;
  const action = lookup(chord(event, key, key === '+' ? false : event.shiftKey), context, true);
  if (!action || (editing && !action.allowInInput) || (event.repeat && !action.repeat)) return;
  return available && !available(action.id) ? undefined : action.id;
}

export function isEditing(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.matches('input, textarea, select'))
  );
}

export function handleKey(event: KeyboardEvent, dispatch: (id: ActionId) => void) {
  const action = resolveKey(event, isEditing(event.target));
  if (action) {
    event.preventDefault();
    dispatch(action);
  }
}

export class SoloAlt {
  private pending = false;

  keydown(event: Key) {
    if (
      event.key !== 'Alt' ||
      event.ctrlKey ||
      event.shiftKey ||
      event.metaKey ||
      event.isComposing ||
      event.defaultPrevented
    ) {
      this.cancel();
    } else if (!event.repeat) {
      this.pending = true;
    }
  }

  keyup(event: Key, editing: boolean, modal: boolean) {
    if (event.key !== 'Alt') return;
    const pending = this.pending;
    this.cancel();
    if (
      pending &&
      !editing &&
      !modal &&
      !event.ctrlKey &&
      !event.shiftKey &&
      !event.metaKey &&
      !event.isComposing &&
      !event.defaultPrevented
    ) {
      return lookup('Alt', 'global')?.id;
    }
  }

  cancel() {
    this.pending = false;
  }
}
