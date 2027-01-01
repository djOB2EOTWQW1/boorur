import type { Client } from '../bridge/client';
import type { SearchPost } from '../bridge/types';

export type Snapshot = {
  generation: number;
  phase: 'loading' | 'ready' | 'paused' | 'end' | 'failed';
  posts: SearchPost[];
  skipped: number;
  hidden?: number;
  token?: string;
  selectionScope?: string;
  shown?: boolean;
  error?: unknown;
  failureTime?: number;
  continuationFailed?: boolean;
};

export const initial: Snapshot = { generation: 0, phase: 'loading', posts: [], skipped: 0 };

export class Feed {
  private view = initial;
  private tags: string[] = [];
  private first = true;
  private recordHistory = false;
  private pending?: Promise<void>;
  constructor(
    private api: Pick<Client, 'search' | 'loadMore'>,
    private render: (view: Snapshot) => void,
  ) {}

  private show(view: Snapshot) {
    this.view = view;
    this.render(view);
  }

  restore(
    posts: SearchPost[],
    more: boolean,
    hidden = 0,
    shown = false,
    token?: string,
    selectionScope?: string,
  ) {
    this.pending = undefined;
    this.first = false;
    this.recordHistory = false;
    this.show({
      ...initial,
      hidden,
      shown,
      token,
      selectionScope,
      posts,
      generation: this.view.generation + 1,
      phase: more ? 'paused' : 'end',
    });
  }
  revoke() {
    this.show({ ...this.view, posts: [], token: undefined, hidden: undefined, shown: false });
  }
  settled() {
    return this.pending;
  }
  refilter(
    posts: SearchPost[],
    more: boolean,
    hidden: number,
    shown: boolean,
    token: string,
    selectionScope?: string,
  ) {
    const failed = this.view.phase === 'failed';
    this.show({
      ...this.view,
      posts,
      hidden,
      shown,
      token,
      selectionScope,
      generation: this.view.generation + 1,
      phase: failed ? 'failed' : more ? 'paused' : 'end',
    });
  }
  reset() {
    this.first = true;
    this.show({ ...initial, generation: this.view.generation + 1 });
  }

  start(tags: string[], recordHistory = false) {
    this.reset();
    this.tags = tags;
    this.recordHistory = recordHistory;
    return this.fetchPage();
  }

  more() {
    if (this.view.phase === 'ready') return this.fetchPage();
  }

  resume() {
    if (this.view.phase === 'failed' || this.view.phase === 'paused') return this.fetchPage();
  }

  private fetchPage() {
    return (this.pending = this.requestPage());
  }
  private async requestPage() {
    const previous = this.view;
    const { generation, posts, skipped } = previous;
    this.show({ ...previous, phase: 'loading', error: undefined });
    try {
      const recordHistory = this.recordHistory;
      this.recordHistory = false;
      const result = await (this.first
        ? recordHistory
          ? this.api.search(this.tags, 1, 50, true)
          : this.api.search(this.tags, 1, 50)
        : this.api.loadMore());
      if (generation !== this.view.generation) return;
      this.first = false;
      this.show({
        generation,
        hidden: result.hidden,
        shown: result.shown,
        token: result.token,
        selectionScope: result.selection_scope,
        posts: posts.concat(result.posts),
        skipped: skipped + result.skipped.length,
        phase: !result.has_next ? 'end' : result.posts.length ? 'ready' : 'paused',
      });
    } catch (error) {
      if (generation === this.view.generation)
        this.show({
          ...previous,
          phase: 'failed',
          failureTime: Date.now(),
          continuationFailed: !this.first,
          error,
        });
    }
  }
}

import { bridgeErrors } from '../text/bridge';
import type { Card } from '../bridge/types';

export function cardFailures(cards: Card[]) {
  const network =
    cards.filter((c) => c.state.status === 'failed' && c.state.error.code === 'transport').length >
    1;
  const messages = new Map<string, string>();
  const failures = new Map<string, import('../bridge/types').BridgeError>();
  for (const card of cards) {
    if (card.state.status !== 'failed') continue;
    const code = card.state.error.code;
    failures.set(card.selection, card.state.error);
    if (!network || code !== 'transport') messages.set(card.selection, bridgeErrors[code]);
  }
  return { network, messages, failures };
}
