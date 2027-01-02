import { ui } from '../../text/personalization';
import { actions, type Action } from '../../actions/registry';
import type { Preferences, Profile, Personalization } from '../../bridge/types';
type Map = Profile['bindings'];
const wheel = ['viewer.previous', 'viewer.next', 'viewer.zoomIn', 'viewer.zoomOut'];
export function swapWheel(input: Map, swap: boolean) {
  const output = { ...input };
  wheel.forEach((id, i) => {
    const keys = input[id] ?? actions.find((a) => a.id === id)!.bindings;
    output[id] = [
      ...keys.filter((k) => !/Wheel(Up|Down)$/.test(k)),
      (i < 2 !== swap ? 'Ctrl+' : '') + (i % 2 ? 'WheelDown' : 'WheelUp'),
    ];
  });
  return output;
}
export function wheelMode(input: Map) {
  for (const mode of [false, true]) {
    const expected = swapWheel({}, mode);
    if (
      wheel.every(
        (id) =>
          (input[id] ?? actions.find((a) => a.id === id)!.bindings)
            .filter((k) => /Wheel(Up|Down)$/.test(k))
            .join() === expected[id]!.at(-1),
      )
    )
      return mode;
  }
  return null;
}
export function current(p: Preferences): Personalization {
  const v = p.personalization ?? {
    version: 2,
    active: 0,
    profiles: [{ name: 'Default', bindings: {} }],
    themes: [],
    selected: null,
    layout: {},
  };
  if (!p.viewer?.swap) return v;
  const copy = structuredClone(v);
  const profile = copy.profiles[copy.active]!;
  profile.bindings = swapWheel(profile.bindings, true);
  return copy;
}
export function conflict(input: Map) {
  if (input['viewer.exit']?.length === 0 && input['viewer.menu']?.length === 0) return ui.keepExit;
  const seen = new globalThis.Map<string, Action[]>();
  for (const a of actions) {
    for (const key of input[a.id] ?? a.bindings) {
      const entries = seen.get(key) ?? [];
      const match = entries.find(
        (b) =>
          a.context === b.context ||
          [a.context, b.context].includes('global') ||
          ['feed,panel', 'panel,video', 'video,viewer'].includes(
            [a.context, b.context].sort().join(),
          ),
      );
      if (match) return [key, match.id, a.id].join(' · ');
      entries.push(a);
      seen.set(key, entries);
    }
  }
}

export function supported(id: string, key: string) {
  const k = key.replace(/^(Ctrl\+)?(Alt\+)?(Shift\+)?(Meta\+)?/, '');
  if (
    ['Alt+F4', 'Alt+Tab', 'Alt+Shift+Tab', 'Ctrl+Alt+Delete'].includes(key) ||
    (k === '+' && key.includes('Shift+'))
  )
    return false;
  const pointer = [
    'tags.include',
    'tags.exclude',
    'tags.openBackground',
    'tags.openNow',
    'tags.favorite',
    'feed.select',
  ];
  if (id === 'viewer.pan') return k === 'Drag';
  if (k === 'Click' || k === 'RightClick')
    return [...pointer, 'viewer.menu', 'feed.menu'].includes(id);
  if (pointer.includes(id)) return false;
  if (k === 'DoubleClick') return id === 'feed.view' || id === 'panel.reset';
  if (k === 'WheelUp' || k === 'WheelDown')
    return wheel.includes(id) || id === 'feed.scaleUp' || id === 'feed.scaleDown';
  if (key === 'Alt') return id === 'menu.toggle';
  if ([...k].length === 1)
    return !/[A-Z\p{Cc}]/u.test(k) && (!id.startsWith('tags.') || /Ctrl\+|Alt\+|Meta\+/.test(key));
  return /^(Arrow(Left|Right|Up|Down)|Enter|Escape|Tab|Backspace|Home|End|Delete|PageUp|PageDown|F([1-9]|1[012]))$/.test(
    k,
  );
}
