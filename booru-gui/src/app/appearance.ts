export type Appearance = {
  theme?: 'A1' | 'B1';
  scale?: number;
  motion?: boolean;
};

export function appearanceScale(scale = 1) {
  return Number.isFinite(scale) && scale > 0 ? scale : 1;
}

export function applyAppearance(root: HTMLElement, appearance: Appearance = {}) {
  root.dataset.theme = appearance.theme ?? 'A1';
  root.style.setProperty('--interface-scale', String(appearanceScale(appearance.scale)));
  root.toggleAttribute('data-reduced-motion', appearance.motion === false);
}
