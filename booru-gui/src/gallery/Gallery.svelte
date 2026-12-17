<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { createVirtualizer } from '@tanstack/svelte-virtual';
  import type { Client } from '../bridge/client';
  import type { Feed, Snapshot } from '../search/feed';
  import { describe, text } from '../text/search';
  import { anchorAt, geometry, gap, nearEnd, position, visible } from './layout';
  import Preview from './Preview.svelte';

  let {
    api,
    feed,
    view,
    messages,
    empty,
  }: { api: Client; feed: Feed; view: Snapshot; messages: Map<string, string>; empty: string } =
    $props();
  let container: HTMLDivElement;
  let width = $state(0),
    height = $state(0),
    top = $state(0);
  let layout = $derived(geometry(width, height));
  const dimensions = new Map<number, [number, number]>();
  const grid = createVirtualizer<HTMLDivElement, HTMLElement>({
    count: 0,
    getScrollElement: () => container,
    estimateSize: () => 200,
    overscan: 5,
    gap,
    laneAssignmentMode: 'measured',
  });
  let items = $derived($grid.getVirtualItems());
  let total = $derived($grid.getTotalSize());
  let showing = $derived(visible(items, top, height).filter((i) => i.index < view.posts.length));
  let anchor: ReturnType<typeof anchorAt>;
  let restored = 0;
  let frame = 0;
  let version = 0;

  function reflow() {
    const gridNow = $grid;
    const g = layout;
    const current = ++version;
    anchor ??= anchorAt(gridNow.getVirtualItems(), container.scrollTop);
    gridNow.setOptions({
      count: view.posts.length,
      lanes: g.columns,
      estimateSize: (index) => g.height(...(dimensions.get(index) ?? ([1, 1] as const))),
    });
    gridNow.measure();
    gridNow.getTotalSize();
    const target = anchor && gridNow.measurementsCache[anchor.index];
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
    if (width && height && count) untrack(reflow);
  });
  function measured(index: number, w: number, h: number) {
    if (dimensions.has(index)) return;
    dimensions.set(index, [w, h]);
    if (!frame)
      frame = requestAnimationFrame(() => {
        frame = 0;
        reflow();
      });
  }
  function scroll() {
    top = container.scrollTop;
    if (Math.abs(top - restored) > 1) anchor = undefined;
  }
  let last = '';
  let visibilityError = $state('');
  function update(keys: string[]) {
    const key = keys.join(',');
    if (key === last) return;
    last = key;
    visibilityError = '';
    void api.visible(keys).catch((error) => {
      if (last === key) visibilityError = describe(error);
    });
  }
  $effect(() => {
    const keys = showing.map((i) => view.posts[i.index]!.selection);
    untrack(() => update(keys));
  });
  $effect(() => {
    if (view.phase === 'ready' && total > 0 && nearEnd(top, height, total))
      untrack(() => feed.more());
  });
  onDestroy(() => {
    version++;
    cancelAnimationFrame(frame);
  });
</script>

<div
  class="viewport"
  role="region"
  aria-label={text.results}
  bind:this={container}
  bind:clientWidth={width}
  bind:clientHeight={height}
  onscroll={scroll}
>
  <div class="space" style:height={total + 'px'}>
    {#each showing as item (view.posts[item.index]!.selection)}
      {@const post = view.posts[item.index]!}
      <article
        data-index={item.index}
        title={text.post(post.post.number, post.rating)}
        style:width={layout.width + 'px'}
        style:height={item.size + 'px'}
        style:transform={'translate(' +
          item.lane * (layout.width + gap) +
          'px,' +
          item.start +
          'px)'}
      >
        <Preview
          {api}
          {post}
          message={messages.get(post.selection)}
          measure={(w, h) => measured(item.index, w, h)}
        />
      </article>
    {/each}
  </div>
  <div class="status" role="status" class:empty={!count}>
    {#if visibilityError}<span>{visibilityError}</span>{/if}
    {#if view.phase === 'loading'}{text.loading}
    {:else if view.phase === 'failed'}
      <span>{describe(view.error)}</span><button onclick={() => feed.resume()}>{text.retry}</button>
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
  .space {
    position: relative;
  }
  article {
    position: absolute;
    inset: 0 auto auto 0;
    background: var(--surface);
    border-radius: var(--radius-md);
    overflow: hidden;
    display: grid;
    place-items: center;
  }
  .status {
    color: var(--muted);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-3);
    min-height: 60px;
  }
  .empty {
    min-height: 100%;
  }
</style>
