import { actions, indexBindings, type ActionId } from './registry';

const bindings = indexBindings(actions);

type Key = Pick<
  KeyboardEvent,
  | 'key'
  | 'ctrlKey'
  | 'altKey'
  | 'shiftKey'
  | 'metaKey'
  | 'repeat'
  | 'isComposing'
  | 'defaultPrevented'
>;

export function resolveKey(event: Key, editing: boolean): ActionId | undefined {
  if (event.defaultPrevented || event.isComposing || event.repeat) return;
  const chord = [
    event.ctrlKey && 'Ctrl',
    event.altKey && 'Alt',
    event.shiftKey && 'Shift',
    event.metaKey && 'Meta',
    event.key,
  ]
    .filter(Boolean)
    .join('+');
  const action = bindings.get(chord);
  if (!action || (editing && !action.allowInInput)) return;
  return action.id;
}

export function handleKey(event: KeyboardEvent, dispatch: (id: ActionId) => void) {
  const target = event.target;
  const editing =
    target instanceof HTMLElement &&
    (target.isContentEditable || target.matches('input, textarea, select'));
  const action = resolveKey(event, editing);
  if (action) {
    event.preventDefault();
    dispatch(action);
  }
}
