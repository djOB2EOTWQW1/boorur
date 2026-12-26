export function neighbor<T extends { selection: string }>(
  posts: readonly T[],
  key: string,
  delta: 1 | -1,
) {
  const i = posts.findIndex((p) => p.selection === key);
  return i < 0 ? undefined : posts[i + delta];
}
