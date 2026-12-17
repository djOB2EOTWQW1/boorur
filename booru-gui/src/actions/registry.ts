import type { en } from '../text/en';

export type Action = {
  id: string;
  labelKey: keyof typeof en;
  context: 'global' | 'tags';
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

function tagAction<T extends keyof typeof en>(labelKey: T, defaultBinding: string) {
  return {
    id: `tags.${labelKey}`,
    context: 'tags',
    labelKey,
    defaultBinding,
    allowInInput: true,
  } as const satisfies Action;
}

export const tagActions = [
  tagAction('next', 'ArrowDown'),
  tagAction('previous', 'ArrowUp'),
  tagAction('accept', 'Tab'),
  tagAction('dismiss', 'Escape'),
  tagAction('submit', 'Enter'),
] as const;
export type TagAction = (typeof tagActions)[number]['id'];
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

export const panelActions = {
  dismiss: 'Escape',
  wider: 'ArrowLeft',
  narrower: 'ArrowRight',
} as const;
