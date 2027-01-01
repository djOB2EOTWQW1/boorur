import type { BookmarkDraft, Folder } from '../bridge/types';

export function initialFolders(draft: Pick<BookmarkDraft, 'members' | 'suggested'>) {
  return [...new Set([...draft.members, ...draft.suggested])];
}

export function flatTree(folders: Folder[], query = '') {
  const groups = new Map<string | null, Folder[]>();
  for (const folder of folders) {
    const group = groups.get(folder.parent) ?? [];
    group.push(folder);
    groups.set(folder.parent, group);
  }
  const rows: (Folder & { depth: number; path: string })[] = [];
  const stack = (groups.get(null) ?? [])
    .map((folder) => ({ folder, depth: 0, path: folder.name }))
    .reverse();
  const needle = query.trim().toLowerCase();
  while (stack.length) {
    const { folder, depth, path } = stack.pop()!;
    if (path.toLowerCase().includes(needle)) rows.push({ ...folder, depth, path });
    const children = groups.get(folder.id) ?? [];
    for (let i = children.length - 1; i >= 0; i--) {
      const child = children[i]!;
      stack.push({ folder: child, depth: depth + 1, path: path + ' / ' + child.name });
    }
  }
  return rows;
}

export function windowRows(count: number, top: number, width: number, height: number) {
  const columns = Math.max(1, Math.min(12, Math.floor(width / 166)));
  const size = Math.max(140, Math.ceil(height / Math.max(1, Math.floor(126 / columns) - 3)));
  const rows = Math.ceil(count / columns);
  const first = Math.max(0, Math.min(rows - Math.ceil(height / size), Math.floor(top / size)) - 1);
  const start = first * columns;
  return {
    columns,
    size,
    start,
    end: Math.min(count, start + columns * (Math.ceil(height / size) + 3)),
    offset: first * size,
    height: rows * size,
  };
}
export function transfer(key: string, from: string, destination: string) {
  if (
    from === destination ||
    destination === 'all' ||
    (from === 'all' && destination === 'unsorted')
  )
    return;
  return { kind: 'move' as const, key, from, to: destination === 'unsorted' ? null : destination };
}

// A filtered-out checkbox is unmounted, but its membership is still part of Save.
export function changeFolder(selected: string[], id: string, checked: boolean) {
  return checked ? [...new Set([...selected, id])] : selected.filter((key) => key !== id);
}

// An edit can move a post across a page boundary. Reload the previous extent
// from one revision before making the list interactive again.
export async function restorePages<T extends { revision: string; total: number; posts: unknown[] }>(
  load: (offset: number) => Promise<T>,
  count: number,
): Promise<T> {
  const first = await load(0);
  const posts = [...first.posts];
  while (posts.length < Math.min(first.total, count)) {
    const next = await load(posts.length);
    if (next.revision !== first.revision || !next.posts.length) throw new Error('stale');
    posts.push(...next.posts);
  }
  return { ...first, posts };
}

export function bookmarkFocus<T>() {
  let version = 0;
  return {
    clear() {
      ++version;
    },
    async load(
      request: () => Promise<T>,
      show: (value: T) => void,
      reject: (error: unknown) => void,
    ) {
      const current = ++version;
      try {
        const value = await request();
        if (version === current) show(value);
      } catch (error) {
        if (version === current) reject(error);
      }
    },
  };
}
