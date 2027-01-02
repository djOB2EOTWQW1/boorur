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
