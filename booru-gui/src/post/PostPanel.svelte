<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost, Job } from '../bridge/types';
  import { resolveKey } from '../actions/keyboard';
  import { resolvePointer } from '../actions/pointer';
  import { labels } from '../text/downloads';
  import { labels as ratings } from '../text/search';
  import { panelWidth } from './resize';
  import PostImage from './PostImage.svelte';
  import PostActions from './PostActions.svelte';
  import PostTags from './PostTags.svelte';
  let {
    api,
    post,
    jobs,
    space,
    preferred = $bindable(),
    message,
    sample,
    close,
    tagClick,
  }: {
    api: Client;
    post: SearchPost;
    jobs: Job[];
    space: number;
    preferred: number;
    message?: string;
    sample?: string | null;
    close: () => void;
    tagClick: (tag: string, e: MouseEvent) => void;
  } = $props();
  const width = $derived(panelWidth(preferred, space));
  let start = 0;
  function drag(e: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (e.button !== 0) return;
    start = e.clientX + width;
    e.currentTarget.setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (e.currentTarget.hasPointerCapture(e.pointerId))
      preferred = panelWidth(start - e.clientX, space);
  }
  function adjust(e: KeyboardEvent) {
    const action = resolveKey(e, false, 'divider');
    if (action === 'panel.reset') {
      e.preventDefault();
      preferred = 380;
    } else if (action === 'panel.widen' || action === 'panel.narrow') {
      e.preventDefault();
      preferred = panelWidth(width + (action === 'panel.widen' ? 24 : -24), space);
    }
  }
</script>

<div class="post-panel" style:width={width + 'px'}>
  <button
    class="grip"
    aria-label={labels.resize}
    title={labels.resize}
    onpointerdown={drag}
    onpointermove={move}
    onkeydown={adjust}
    onclick={(e) => {
      if (resolvePointer(e, 'divider') === 'panel.reset') preferred = 380;
    }}
  ></button>
  <header>
    <strong>{labels.title(post.post)} · {ratings[post.rating]}</strong><button
      class="close"
      aria-label={labels.close}
      onclick={close}
    >
      ×
    </button>
  </header>
  {#key post.selection}
    <PostImage {api} {post} {sample} {message} />
    <PostActions {api} {post} {jobs} />
    <PostTags {tagClick} tags={post.tags} />
  {/key}
</div>

<style>
  .post-panel {
    position: relative;
    background: var(--surface);
    padding: 10px 16px 16px;
    display: grid;
    grid-template-rows: auto minmax(100px, 7fr) auto minmax(74px, 3fr);
    gap: 12px;
    min-height: 0;
    border-left: 1px solid var(--border);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    overflow-wrap: anywhere;
  }
  .post-panel .close {
    background: none;
    border: none;
    font-size: 22px;
    line-height: 1;
    min-height: 30px;
  }
  .post-panel .grip {
    position: absolute;
    inset: 0 auto 0 -5px;
    cursor: col-resize;
    touch-action: none;
    width: 10px;
    min-height: 0;
    border: 0;
    background: transparent;
    padding: 0;
  }
  .grip::after {
    content: '';
    position: absolute;
    top: calc(50% - 24px);
    left: 3px;
    width: 3px;
    height: 48px;
    border-radius: 4px;
    background: var(--muted);
  }
  .grip:hover::after,
  .grip:focus-visible::after {
    background: var(--accent);
  }
</style>
