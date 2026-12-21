import type { TagInfo } from '../bridge/types';
const order = [
  'artist',
  'character',
  'copyright',
  'general',
  'meta',
  'other',
  'uncategorized',
] as const;
export function groupTags(tags: TagInfo[]) {
  return order
    .map(
      (category) =>
        [
          category,
          tags
            .filter((tag) => (tag.category ?? 'uncategorized') === category)
            .map((tag) => tag.name),
        ] as const,
    )
    .filter(([, names]) => names.length);
}
