import type { LocalMediaEntry, MediaPage } from '../bridge/types';

export function canOpen(file: LocalMediaEntry) {
  return file.status === 'ready';
}

export class MediaPages {
  private generation = 0;

  async fetch(request: () => Promise<MediaPage>, previous: LocalMediaEntry[] = []) {
    const generation = ++this.generation;
    try {
      const page = await request();
      if (generation === this.generation) {
        return { entries: [...previous, ...page.entries], more: page.more };
      }
    } catch (error) {
      if (generation === this.generation) throw error;
    }
  }
}

export function removalTargets(
  rows: LocalMediaEntry[],
  marked: string[],
  context?: LocalMediaEntry,
) {
  const ids = new Set(marked);
  if (context && !ids.has(context.id)) return [context];
  return rows.filter((entry) => ids.has(entry.id));
}
