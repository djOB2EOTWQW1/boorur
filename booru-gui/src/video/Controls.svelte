<script lang="ts">
  import { automatic, clip, playbackReason, type Bounds } from './state';
  import type { Client } from '../bridge/client';
  import type { SearchPost, Preferences } from '../bridge/types';
  import type { MenuItem } from '../menu/image';
  import { describe } from '../text/search';
  let {
    api,
    posts,
    preferences,
    selected,
    blocked,
    privateTab,
    items,
    report,
    act,
    open,
  }: {
    api: Client;
    posts: readonly SearchPost[];
    preferences: Preferences | undefined;
    selected?: string;
    blocked: boolean;
    privateTab: boolean;
    items: (post: SearchPost) => MenuItem[];
    report: (text: string) => void;
    act: (post: SearchPost, action: string) => Promise<void>;
    open: (key: string, detached?: boolean) => Promise<void>;
  } = $props();
  let current:
    { item: SearchPost; revision: number; bounds: Bounds; explicit: boolean } | undefined;
  let serial = 0;
  let manual = $state('');
  let dismissed = $state('');
  function close() {
    const old = current;
    current = undefined;
    if (old) void api.playbackClose(old.item.selection, old.revision).catch(() => {});
  }
  export function play(key: string) {
    const post = posts.find((item) => item.selection === key);
    if (
      !post ||
      playbackReason(post, api.capabilities, !!preferences?.playback.external, privateTab)
    )
      return;
    dismissed = '';
    manual = key;
    close();
    schedule();
  }
  export async function native(key: string, action: string, revision: number) {
    if (current?.revision !== revision || current.item.selection !== key) return;
    const item = current.item;
    dismissed = key;
    manual = '';
    if (action === 'viewer' || action === 'window') {
      current = undefined;
      await open(key, action === 'window');
    } else {
      close();
      if (action !== 'close') await act(item, action);
    }
  }
  function update() {
    const p = preferences?.playback;
    if (
      !p ||
      blocked ||
      api.capabilities.inline_playback !== 'available' ||
      document.querySelector('dialog[open],[role="menu"]')
    )
      return close();
    const feed = !selected;
    if (feed && !p.video[0] && !p.animation[0]) return close();
    let best: { item: SearchPost; bounds: Bounds; distance: number } | undefined;
    const candidates = document.querySelectorAll<HTMLElement>(
      feed ? 'article[data-index]' : '.post-panel .art',
    );
    for (const el of candidates) {
      const item = feed
        ? posts[Number(el.dataset.index)]
        : posts.find((i) => i.selection === selected);
      if (
        !item ||
        playbackReason(item, api.capabilities, p.external, privateTab) ||
        dismissed === item.selection ||
        (!automatic(item.playback_kind ?? item.media?.kind, p, feed) && manual !== item.selection)
      )
        continue;
      const r = el.getBoundingClientRect();
      const parent = feed ? el.parentElement?.parentElement : el.parentElement;
      if (!parent) continue;
      const box = parent.getBoundingClientRect();
      const bounds = clip(
        r,
        {
          left: box.left,
          right: box.right,
          top: box.top,
          bottom: Math.min(innerHeight, box.bottom),
        },
        innerWidth,
        feed,
      );
      if (!bounds) continue;
      const distance = Math.abs(r.top + r.bottom - box.top - box.bottom);
      if (!best || distance < best.distance) best = { item, bounds, distance };
    }
    if (!best) return close();
    const { item, bounds } = best;
    const key = item.selection;
    if (current?.item.selection === key && current.bounds.feed === feed) {
      if (JSON.stringify(current.bounds) !== JSON.stringify(bounds)) {
        current.bounds = bounds;
        void api.playbackBounds(key, current.revision, bounds).catch(() => {});
      }
      return;
    }
    close();
    const revision = ++serial;
    current = { item, bounds, revision, explicit: key === manual };
    void api.playback(key, revision, bounds, items(item), current.explicit).catch((e) => {
      if (current?.revision === revision) {
        current = undefined;
        report(describe(e));
      }
    });
  }
  let frame = 0;
  function schedule() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(update);
  }
  $effect(() => {
    selected;
    manual = '';
    dismissed = '';
  });
  const autoplay = $derived(
    JSON.stringify([
      preferences?.playback.video,
      preferences?.playback.animation,
      preferences?.playback.external,
      preferences?.playback.cache,
    ]),
  );
  $effect(() => {
    const prefs = autoplay;
    if (prefs) {
      close();
      schedule();
    }
  });
  $effect(() => {
    posts;
    selected;
    blocked;
    privateTab;
    manual;
    dismissed;
    schedule();
    const observer = new ResizeObserver(schedule);
    document.querySelectorAll('.post-panel .art,.workspace').forEach((el) => observer.observe(el));
    const tree = new MutationObserver(schedule);
    tree.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['open', 'style'],
    });
    window.addEventListener('scroll', schedule, true);
    return () => {
      observer.disconnect();
      tree.disconnect();
      window.removeEventListener('scroll', schedule, true);
      cancelAnimationFrame(frame);
    };
  });
  import { onDestroy } from 'svelte';
  onDestroy(close);
</script>
