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

import type { Scope, Site } from '../bridge/types';

export function nextScope(area: Scope, site: Site, leave: () => boolean): Scope | undefined {
  if (!area || area === site) return area;
  return leave() ? site : undefined;
}

// Keep the stored switch visible until the write succeeds.
export function pendingSwitch(input: Pick<HTMLInputElement, 'checked'>) {
  const requested = input.checked;
  input.checked = !requested;
  return requested;
}

export class LatestRead {
  private number = 0;
  begin() {
    const request = ++this.number;
    return () => request === this.number;
  }
}
