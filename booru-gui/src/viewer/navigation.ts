export function neighbor<T extends { selection: string }>(
  posts: readonly T[],
  key: string,
  delta: 1 | -1,
) {
  const i = posts.findIndex((p) => p.selection === key);
  return i < 0 ? undefined : posts[i + delta];
}

export class ViewerRevision {
  private serial = 0;
  private active = 0;
  open() {
    return (this.active = ++this.serial);
  }
  close() {
    this.active = 0;
  }
  isCurrent(revision: number) {
    return revision !== 0 && revision === this.active;
  }
}
