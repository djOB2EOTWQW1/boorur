<script lang="ts">
  import { feedActionAvailable } from '../actions/availability';
  import { onDestroy, tick, untrack } from 'svelte';
  import { createVirtualizer } from '@tanstack/svelte-virtual';
  import Details from '../search/Details.svelte';
  import { BridgeFailure } from '../bridge/client';
  import type { Client } from '../bridge/client';
  import type { Feed, Snapshot } from '../search/feed';
  import { describe, text } from '../text/search';
  import {
    rowCells,
    galleryCapacity,
    anchorAt,
    scrollAnchor,
    geometry,
    nearEnd,
    position,
    visible,
  } from './layout';
  import { isEditing, resolveKey } from '../actions/keyboard';
  import { resolvePointer, resolveWheel } from '../actions/pointer';
  import type { ActionId } from '../actions/registry';
  import Preview from './Preview.svelte';

  let {
    api,
    feed,
    view,
    marking,
    mark,
    messages,
    failures,
    empty,
    focus,
    hiddenSelection,
    choose,
    openViewer,
    why,
    paused,
    initialPosition,
    gap = 6,
    preferred,
    display = $bindable(),
  }: {
    api: Client;
    feed: Feed;
    view: Snapshot;
    marking?: ReadonlySet<string>;
    mark: (number: string) => void;
    failures: Map<string, import('../bridge/types').BridgeError>;
    messages: Map<string, string>;
    empty: string;
    focus?: string;
    hiddenSelection: boolean;
    openViewer: (key: string) => void;
    why: (e: MouseEvent, key: string) => void;
    choose: (index: number) => void;
    paused: boolean;
    initialPosition?: { anchor: string | null; offset: number };
    gap?: number;
    preferred: number;
    display: import('../bridge/types').DisplayOptions;
  } = $props();
  let container: HTMLDivElement;
  let width = $state(0),
    height = $state(0),
    top = $state(0);
  const capacity = $derived(galleryCapacity(!!focus));
  let cardScale = $derived((display.card_size ?? 100) / 100);
  let layout = $derived(geometry(width, height, capacity, cardScale, gap));
  const dimensions = new Map<number, [number, number]>();
  const grid = createVirtualizer<HTMLDivElement, HTMLElement>({
    count: 0,
    getScrollElement: () => container,
    estimateSize: () => 200,
    overscan: 5,
    gap: 6,
    laneAssignmentMode: 'measured',
  });
  let mode = $derived(display.layout);
  let items = $derived(
    $grid.getVirtualItems().flatMap((item) =>
      mode
        ? rowCells(layout, mode, item.index * layout.columns, view.posts.length, dimensions).map(
            (cell) => ({ ...cell, start: item.start, end: item.end }),
          )
        : [
            {
              index: item.index,
              start: item.start,
              end: item.end,
              size: item.size,
              width: layout.width,
              left: item.lane * (layout.width + gap),
            },
          ],
    ),
  );
  function virtualIndex(index: number) {
    return mode ? Math.floor(index / layout.columns) : index;
  }

  let total = $derived($grid.getTotalSize());
  let showing = $derived(
    visible(items, top, height, capacity).filter((i) => i.index < view.posts.length),
  );
  let anchor: ReturnType<typeof anchorAt>;
  let initial = true;
  export function remember() {
    if (paused) return Promise.resolve();
    const a = anchorAt(items, container.scrollTop);
    return api.remember(
      a ? (view.posts[a.index]?.selection ?? null) : null,
      a?.offset ?? 0,
      preferred,
      $state.snapshot(display),
    );
  }
  let restored: number | undefined;
  let frame = 0;
  let version = 0;

  function reflow(g = layout) {
    const gridNow = $grid;
    const current = ++version;
    if (initial) {
      initial = false;
      const index = view.posts.findIndex((p) => p.post.number === initialPosition?.anchor);
      if (index >= 0) anchor = { index, offset: initialPosition!.offset };
    }
    anchor ??= lastAnchor;
    const n = view.posts.length;
    const rows = mode;
    gridNow.setOptions({
      gap: g.gap,
      count: rows ? Math.ceil(n / g.columns) : n,
      lanes: rows ? 1 : g.columns,
      estimateSize: (index) =>
        rows
          ? (rowCells(g, rows, index * g.columns, n, dimensions)[0]?.size ?? g.width)
          : g.height(...(dimensions.get(index) ?? ([1, 1] as const))),
    });
    gridNow.measure();
    gridNow.getTotalSize();
    const target = anchor && gridNow.measurementsCache[virtualIndex(anchor.index)];
    if (anchor && target) {
      const y = position(anchor, target);
      void tick().then(() => {
        if (current !== version) return;
        container.scrollTop = y;
        restored = top = container.scrollTop;
      });
    }
  }
  const count = $derived(view.posts.length);
  $effect(() => {
    void mode;
    const currentLayout = layout;
    if (width && height && count) untrack(() => reflow(currentLayout));
  });
  function dispatch(action: ActionId | undefined, event: Event) {
    if (paused) return;
    if (action === 'feed.scaleUp' || action === 'feed.scaleDown') {
      event.preventDefault();
      display.card_size = Math.min(
        200,
        Math.max(60, Math.round(cardScale * 100) + (action === 'feed.scaleUp' ? 10 : -10)),
      );
    } else if (action === 'feed.previous' || action === 'feed.next') {
      if (marking) return;
      const current = view.posts.findIndex((post) => post.selection === focus);
      const next =
        current < 0
          ? action === 'feed.next'
            ? showing[0]?.index
            : undefined
          : current + (action === 'feed.next' ? 1 : -1);
      if (next === undefined || !view.posts[next]) return;
      event.preventDefault();
      if (event.target instanceof HTMLElement && event.target !== container) container.focus();
      choose(next);
      anchor = undefined;
      void tick().then(() => {
        if (container?.isConnected) $grid.scrollToIndex(virtualIndex(next), { align: 'auto' });
      });
    }
  }

  function listenWheel(node: HTMLDivElement) {
    const wheel = (event: WheelEvent) => dispatch(resolveWheel(event, 'feed'), event);
    node.addEventListener('wheel', wheel, { passive: false });
    return { destroy: () => node.removeEventListener('wheel', wheel) };
  }

  function measured(index: number, w: number, h: number) {
    if (dimensions.has(index)) return;
    dimensions.set(index, [w, h]);
    if (!frame)
      frame = requestAnimationFrame(() => {
        frame = 0;
        reflow();
      });
  }
  let lastAnchor: ReturnType<typeof anchorAt>;
  function scroll() {
    top = container.scrollTop;
    const next = scrollAnchor(items, top, restored);
    if (next.restored === undefined) {
      anchor = undefined;
      lastAnchor = next.anchor;
    }
    restored = next.restored;
  }
  $effect(() => {
    if (!paused && width && height && (count || view.phase !== 'loading')) {
      void top;
      void preferred;
      $state.snapshot(display);
      void focus;
      const frame = requestAnimationFrame(() => void remember().catch(() => {}));
      return () => cancelAnimationFrame(frame);
    }
  });
  let last = '';
  import { SvelteMap } from 'svelte/reactivity';
  const broken = new SvelteMap<string, number>();
  async function retry(id: string) {
    try {
      await api.retryThumbnail(id);
      broken.delete(id);
    } catch (e) {
      visibilityError = describe(e);
    }
  }
  let visibilityError = $state('');
  function update(keys: string[], selected?: string) {
    const key = (selected ?? (hiddenSelection ? 'hidden' : '')) + '|' + keys.join(',');
    if (key === last) return;
    last = key;
    visibilityError = '';
    void api.visible(keys, selected, hiddenSelection || paused).catch((error) => {
      if (last === key) visibilityError = describe(error);
    });
  }
  $effect(() => {
    void hiddenSelection;
    const selected = paused ? undefined : focus;
    const keys = paused ? [] : showing.map((i) => view.posts[i.index]!.selection);
    if (selected && !keys.includes(selected)) keys.push(selected);
    untrack(() => {
      for (const id of broken.keys()) if (!keys.includes(id)) broken.delete(id);
      update(keys, selected);
    });
  });
  $effect(() => {
    if (!paused && view.phase === 'ready' && total > 0 && nearEnd(top, height, total))
      untrack(() => feed.more());
  });
  onDestroy(() => {
    version++;
    cancelAnimationFrame(frame);
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (The scrollable results region supports keyboard navigation.) -->
<div
  class="viewport"
  role="region"
  aria-label={text.results}
  bind:this={container}
  bind:clientWidth={width}
  bind:clientHeight={height}
  tabindex="0"
  onscroll={scroll}
  onkeydown={(event) => dispatch(resolveKey(event, isEditing(event.target), 'feed'), event)}
  use:listenWheel
>
  <div class="space" style:height={total + 'px'}>
    {#each showing as item (view.posts[item.index]!.selection)}
      {@const post = view.posts[item.index]!}
      {@const video = post.media?.kind === 'video'}
      <article
        data-index={item.index}
        style:width={item.width + 'px'}
        style:height={item.size + 'px'}
        style:transform={'translate(' + item.left + 'px,' + item.start + 'px)'}
      >
        <button
          class="tile"
          aria-label={text.post(post.post.number, post.rating, video)}
          aria-pressed={marking ? marking.has(post.post.number) : post.selection === focus}
          oncontextmenu={(e) => {
            e.preventDefault();
            if (marking) return;
            const action = resolvePointer(e, 'feed');
            if (action === 'feed.menu' || e.button === 0) why(e, post.selection);
            if (action === 'feed.select') choose(item.index);
          }}
          onkeydown={(e) => {
            if (
              !marking &&
              resolveKey(e, false, 'feed', feedActionAvailable(api.capabilities)) === 'feed.view'
            ) {
              e.preventDefault();
              openViewer(post.selection);
            }
          }}
          onclick={(event) => {
            if (marking) {
              mark(post.post.number);
              return;
            }
            const action = resolvePointer(event, 'feed', feedActionAvailable(api.capabilities));
            if (action === 'feed.menu') why(event, post.selection);
            if (action === 'feed.view') openViewer(post.selection);
            if (event.detail === 0 || action === 'feed.select') choose(item.index);
          }}
        >
          {#key broken.get(post.selection)}<Preview
              {api}
              {post}
              failed={() => broken.set(post.selection, Date.now())}
              message={broken.has(post.selection) ? text.broken : messages.get(post.selection)}
              measure={(w, h) => measured(item.index, w, h)}
            />{/key}
        </button>
        {#if messages.has(post.selection) || broken.has(post.selection)}
          <div class="problem" class:video>
            <span>{messages.get(post.selection) ?? text.broken}</span>
            <button onclick={() => retry(post.selection)}>{text.retry}</button>
            {#if broken.has(post.selection)}<Details
                error={{ code: 'thumbnail_failed' }}
                time={broken.get(post.selection)}
                source="decode"
              />{:else if failures.has(post.selection)}<Details
                error={failures.get(post.selection)!}
                source="media"
              />{/if}
          </div>
        {/if}
        {#if video}
          <span class="video-label" aria-hidden="true">{text.video}</span>
        {/if}
      </article>
    {/each}
  </div>
  <div class="status" role="status" class:empty={!count} class:retry-page={view.continuationFailed}>
    {#if visibilityError}<span>{visibilityError}</span>{/if}
    {#if view.phase === 'loading'}{text.loading}
    {:else if view.phase === 'failed'}
      <span>{view.continuationFailed ? text.nextFailed : describe(view.error)}</span>
      {#if view.error instanceof BridgeFailure && view.failureTime}
        <Details error={view.error.detail} time={view.failureTime} source="provider" />
      {/if}<button onclick={() => feed.resume()}>{text.retry}</button>
    {:else if view.phase === 'paused'}
      <span>{text.noNew}</span><button onclick={() => feed.resume()}>{text.more}</button>
    {:else if view.phase === 'end'}{count ? text.end : empty}
    {/if}
  </div>
</div>

<style>
  .viewport {
    height: 100%;
    overflow: auto;
    overflow-anchor: none;
    scrollbar-gutter: stable;
    min-width: 0;
  }
  .problem {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 8px;
    overflow: auto;
    background: var(--surface);
    text-align: center;
    font-size: var(--text-sm);
  }
  .problem.video {
    padding-block-start: var(--space-8);
  }
  .video-label {
    position: absolute;
    inset-block-start: var(--space-1);
    inset-inline-end: var(--space-1);
    padding: 0.125rem var(--space-1);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-sm);
    font-weight: 600;
    line-height: 1.25;
    pointer-events: none;
  }
  .space {
    position: relative;
  }
  article {
    position: absolute;
    inset: 0 auto auto 0;
    background: var(--surface);
    overflow: hidden;
    display: grid;
    place-items: center;
  }
  .viewport article button.tile {
    display: grid;
    place-items: center;
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    padding: 0;
    min-height: 0;
    background: transparent;
    border: 0;
    overflow: hidden;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  }
  .tile:hover::after,
  .tile[aria-pressed='true']::after,
  .tile:focus-visible::after {
    content: '';
    position: absolute;
    inset: 0;
    border: 1px solid var(--muted);
    pointer-events: none;
  }
  .tile[aria-pressed='true']::after,
  .tile:focus-visible::after {
    border: 2px solid var(--accent);
  }
  .status {
    color: var(--muted);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-3);
    min-height: 60px;
  }
  .retry-page {
    position: sticky;
    bottom: 0;
    background: var(--surface);
  }
  .empty {
    min-height: 100%;
  }
</style>
