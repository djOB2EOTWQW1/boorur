import { chord, lookup, type Context, type Modifiers } from './registry';

type PointerInput = Modifiers & Pick<MouseEvent, 'button' | 'detail'>;

export function resolvePointer(event: PointerInput, context: Context) {
  if (event.button !== 0 && event.button !== 2) return;
  const gesture = event.button === 2 ? 'RightClick' : event.detail === 2 ? 'DoubleClick' : 'Click';
  return lookup(chord(event, gesture), context)?.id;
}

export function resolveWheel(
  event: Modifiers & Pick<WheelEvent, 'deltaY' | 'defaultPrevented'>,
  context: Context,
) {
  if (!event.deltaY || event.defaultPrevented) return;
  const gesture = event.deltaY < 0 ? 'WheelUp' : 'WheelDown';
  return lookup(chord(event, gesture), context)?.id;
}

export function imageGesture(event: PointerInput) {
  const action = resolvePointer(event, 'feed');
  if (action === 'feed.view' || action === 'feed.menu') return action;
}
