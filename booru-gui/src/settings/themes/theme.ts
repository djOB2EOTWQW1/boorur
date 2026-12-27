import type { Skin, Theme, Preferences } from '../../bridge/types';
const tokens = [
  'canvas',
  'surface',
  'surface-active',
  'text',
  'muted',
  'accent',
  'tag-artist',
  'tag-character',
  'tag-copyright',
  'tag-general',
  'tag-meta',
  'tag-other',
];
export function base(theme: Theme): Skin {
  const palette =
    theme === 'A1' ? '151311 1f1d1b 2c2a27 e8e4e0 bdb7b1' : '141619 1d2024 292d32 e5e7ea bcc2c9';
  return {
    name: theme,
    colors: (palette + ' 84c5f8 ff9b8c 8dd4f7 f0d378 e3dfdb c6b4ef 9dd6b6')
      .split(' ')
      .map((x) => '#' + x),
    system: false,
    size: 14,
    gap: 6,
    density: 100,
    scroll: 6,
  };
}
export function selected(p?: Preferences) {
  const v = p?.personalization;
  return v && v.selected !== null ? v.themes[v.selected] : undefined;
}
export function valid(s: Skin) {
  if (s.colors.length !== tokens.length || !s.colors.every((c) => /^#[0-9a-f]{6}$/i.test(c)))
    return false;
  const values = s.colors.map((c) =>
    [0.2126, 0.7152, 0.0722].reduce((sum, w, i) => {
      const v = parseInt(c.slice(i * 2 + 1, i * 2 + 3), 16) / 255;
      return sum + w * (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    }, 0.05),
  );
  return values
    .slice(0, 3)
    .every((bg) => values.slice(3).every((fg) => Math.max(bg, fg) / Math.min(bg, fg) >= 4.5));
}
export function properties(s: Skin): Record<string, string> {
  const props: Record<string, string> = Object.fromEntries(
    tokens.map((key, i) => ['--' + key, s.colors[i]!]),
  );
  props['--font'] = s.system
    ? 'system-ui, sans-serif'
    : "'Google Sans Flex', system-ui, sans-serif";
  props['--text-base'] = s.size / 16 + 'rem';
  props['--scroll-width'] = s.scroll + 6 + 'px';
  for (const [k, n] of Object.entries({
    'control-height': 32,
    'toolbar-height': 46,
    'search-height': 36,
    'tab-height': 32,
    'space-1': 4,
    'space-2': 8,
    'space-3': 12,
    'space-4': 16,
    'icon-size': 18,
  })) {
    props['--' + k] = (n * s.density) / 1600 + 'rem';
  }
  return props;
}
