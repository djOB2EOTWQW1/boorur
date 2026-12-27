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
    version: 1,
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
