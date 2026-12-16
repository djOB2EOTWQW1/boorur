import type { en } from '../text/en';

export type Action = {
  id: string;
  labelKey: keyof typeof en;
  context: 'global';
  defaultBinding: string;
  allowInInput: boolean;
};

export const fullscreen = {
  id: 'window.toggleFullscreen',
  labelKey: 'toggleFullscreen',
  context: 'global',
  defaultBinding: 'F11',
  allowInInput: true,
} as const satisfies Action;

export const actions = [fullscreen] as const;
export type ActionId = (typeof actions)[number]['id'];

export function indexBindings<T extends Action>(entries: readonly T[]): ReadonlyMap<string, T> {
  const bindings = new Map<string, T>();
  for (const action of entries) {
    if (bindings.has(action.defaultBinding)) {
      throw new Error(`Duplicate binding: ${action.defaultBinding}`);
    }
    bindings.set(action.defaultBinding, action);
  }
  return bindings;
}
