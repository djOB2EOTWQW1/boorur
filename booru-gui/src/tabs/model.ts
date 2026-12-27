import type { Site } from '../bridge/types';
export type Operation =
  | 'new'
  | 'private'
  | 'ordinary'
  | 'duplicate'
  | 'close'
  | 'reopen'
  | 'unload'
  | 'others'
  | 'activate'
  | 'next'
  | Site;
export class Navigation {
  private parents = new Map<string, string>();
  private recent: string[] = [];
  private cycle?: string[];
  visit(key: string) {
    this.recent = [key, ...this.recent.filter((x) => x !== key)];
  }
  forget(key: string) {
    this.recent = this.recent.filter((x) => x !== key);
    this.parents.delete(key);
    this.end();
  }
  child(keys: string[], parent: string, key: string) {
    this.parents.set(key, parent);
    const result = keys.filter((x) => x !== key);
    let index = result.indexOf(parent) + 1;
    while (index < result.length && this.parents.get(result[index]!) === parent) index++;
    result.splice(index, 0, key);
    return result;
  }
  successor(keys: string[], key: string) {
    return [this.parents.get(key), ...this.recent, ...keys].find(
      (x) => x && x !== key && keys.includes(x),
    );
  }
  next(keys: string[], current: string) {
    if (
      this.cycle &&
      (this.cycle.length !== keys.length || keys.some((k) => !this.cycle!.includes(k)))
    )
      this.end();
    this.cycle ??= [...new Set([...this.recent, ...keys])].filter((x) => keys.includes(x));
    return this.cycle[(this.cycle.indexOf(current) + 1) % this.cycle.length];
  }
  end() {
    this.cycle = undefined;
  }
}
