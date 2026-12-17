<script lang="ts">
  import { createVirtualizer } from '@tanstack/svelte-virtual';
  import { onMount, tick } from 'svelte';
  import type { Preview } from '../bridge/bench';
  import { cards } from './data';
  import { count, gap, columnsFor, overscan, reflow, step } from './layout';

  let {
    images,
    container = $bindable(),
    columns = $bindable(1),
  }: { images: Preview[]; container: HTMLDivElement; columns: number } = $props();
  const rows = createVirtualizer<HTMLDivElement, HTMLDivElement>({
    count,
    estimateSize: () => step,
    getScrollElement: () => container,
    overscan,
  });

  onMount(() => {
    let anchor = -1;
    const resize = new ResizeObserver(async () => {
      const next = columnsFor(container.clientWidth);
      if (next === columns) return;
      const position = reflow(container.scrollTop, columns, next, anchor);
      anchor = position.anchor;
      columns = next;
      $rows.setOptions({ count: Math.ceil(count / columns) });
      await tick();
      container.scrollTop = position.top;
    });
    resize.observe(container);
    return () => resize.disconnect();
  });
</script>

<div class="viewport" bind:this={container} data-columns={columns}>
  <div class="space" style:height={$rows.getTotalSize() + 'px'}>
    {#each $rows.getVirtualItems() as row (row.index)}
      <div
        class="row"
        style:transform={'translateY(' + row.start + 'px)'}
        style:height={step - gap + 'px'}
        style:gap={gap + 'px'}
        style:grid-template-columns={'repeat(' + columns + ', minmax(0, 1fr))'}
      >
        {#each cards.slice(row.index * columns, (row.index + 1) * columns) as id (id)}
          {@const image = images[(id - 1) % images.length]}
          <article data-id={id}>
            <div class="preview">
              {#if image}<img src={image.source} data-width={image.width} alt="" />{/if}
            </div>
            <span>#{id}</span>
          </article>
        {/each}
      </div>
    {/each}
  </div>
</div>

<style>
  .viewport {
    flex: 1;
    overflow: auto;
    overflow-anchor: none;
    width: 100%;
    min-height: 0;
  }
  .space {
    position: relative;
  }
  .row {
    position: absolute;
    inset: 0 0 auto;
    display: grid;
  }
  article {
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: var(--space-2);
    gap: var(--space-1);
  }
  .preview {
    min-height: 0;
    flex: 1;
    background: var(--surface-active);
  }
  img {
    display: block;
    object-fit: contain;
    width: 100%;
    height: 100%;
  }
  span {
    font-variant-numeric: tabular-nums;
  }
</style>
