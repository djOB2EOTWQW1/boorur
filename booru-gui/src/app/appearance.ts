import { properties, valid, base } from '../settings/themes/theme';
import type { Skin } from '../bridge/types';
export type Appearance = { skin?: Skin; theme?: 'A1' | 'B1'; scale?: number; motion?: boolean };

export function appearanceScale(scale = 1) {
  return Number.isFinite(scale) && scale > 0 ? scale : 1;
}

export function applyAppearance(root: HTMLElement, appearance: Appearance = {}) {
  const values =
    appearance.skin && valid(appearance.skin) ? properties(appearance.skin) : undefined;
  for (const k of Object.keys(properties(base('A1')))) {
    if (values) root.style.setProperty(k, values[k]!);
    else root.style.removeProperty(k);
  }
  root.dataset.theme = appearance.theme ?? 'A1';
  root.style.setProperty('--interface-scale', String(appearanceScale(appearance.scale)));
  root.toggleAttribute('data-reduced-motion', appearance.motion === false);
}
