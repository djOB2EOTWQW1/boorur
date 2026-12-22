import { t } from '../text/catalog';
import type { Rules } from '../bridge/types';

export function summary({ matched, total }: Pick<Rules, 'matched' | 'total'>) {
  return total === null ? '—' : t('ruleSummary', { matched, total });
}
export function mergeText(base: string, addition: string) {
  return base + (base && !base.endsWith('\n') ? '\n' : '') + addition.replaceAll('\r\n', '\n');
}
export function replaceLine(text: string, line: number, value: string) {
  const lines = text.split('\n');
  lines[line - 1] = value;
  return lines.join('\n');
}
