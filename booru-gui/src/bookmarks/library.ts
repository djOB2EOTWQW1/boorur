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
