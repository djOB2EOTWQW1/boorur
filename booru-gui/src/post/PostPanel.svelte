<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost, Job } from '../bridge/types';
  import { resolveKey } from '../actions/keyboard';
  import { resolvePointer } from '../actions/pointer';
  import { labels } from '../text/downloads';
  import { labels as ratings } from '../text/search';
  import { t } from '../text/catalog';
  import { playbackReason } from '../video/state';
  import { panelWidth, artHeight } from './resize';
  import PostImage from './PostImage.svelte';
  import PostActions from './PostActions.svelte';
  import PostTags from './PostTags.svelte';
  let {
    api,
    privateTab,
    play,
    post,
    display = $bindable(),
    hidden,
    jobs,
    preferences,
    space,
    preferred = $bindable(),
    message,
    sample,
    close,
    tagClick,
    openViewer,
    context,
    bookmark,
  }: {
    api: Client;
    privateTab: boolean;
    play: (key: string) => void;
    post?: SearchPost;
    display: import('../bridge/types').DisplayOptions;
    hidden: boolean;
    jobs: Job[];
    preferences: import('../bridge/types').Preferences | undefined;
    space: number;
    preferred: number;
    message?: string;
    sample?: string | null;
    close: () => void;
    openViewer: (key: string) => void;
    context: (e: MouseEvent, key: string) => void;
    bookmark: (post: SearchPost) => void;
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
      preferred = 0;
    } else if (action === 'panel.widen' || action === 'panel.narrow') {
      e.preventDefault();
      preferred = panelWidth(width + (action === 'panel.widen' ? 24 : -24), space);
    }
  }
  let height = $state(0);
  let startY = 0;
  const art = $derived(artHeight(display.image_height, height));
  function resize(delta: number) {
    display.image_height = artHeight(art + delta, height);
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
      if (resolvePointer(e, 'divider') === 'panel.reset') preferred = 0;
    }}
  ></button>

  <header>
    <button aria-pressed={display.pinned} onclick={() => (display.pinned = !display.pinned)}>
      {t('pin')}
    </button>
    {#if post}
      {#if post.has_original && post.playback_kind && !display.image_collapsed}
        {@const reason = playbackReason(
          post,
          api.capabilities,
          !!preferences?.playback.external,
          privateTab,
        )}
        <button disabled={!!reason} title={reason} onclick={() => play(post!.selection)}>
          {t('playMedia')}
        </button>
      {/if}
      <button
        aria-pressed={!display.image_collapsed}
        onclick={() => {
          display.image_collapsed = !display.image_collapsed;
          display.info_collapsed = false;
        }}
      >
        {t('art')}
      </button>
      <button
        aria-pressed={!display.info_collapsed}
        onclick={() => {
          display.info_collapsed = !display.info_collapsed;
          display.image_collapsed = false;
        }}
      >
        {t('info')}
      </button>
    {/if}
    <button class="close" aria-label={labels.close} onclick={close}>×</button>
  </header>
  {#if post}
    {#key post.selection}
      <div class="content" bind:clientHeight={height}>
        {#if !display.image_collapsed}
          <div class="picture" class:expanded={display.info_collapsed} style:height={art + 'px'}>
            <PostImage {context} {openViewer} {api} {post} {sample} {message} />
          </div>
          {#if !display.info_collapsed}
            <button
              class="horizontal"
              aria-label={t('resizeImage')}
              title={t('resizeImage')}
              onpointerdown={(e) => {
                if (e.button === 0) {
                  startY = e.clientY - art;
                  e.currentTarget.setPointerCapture(e.pointerId);
                }
              }}
              onpointermove={(e) => {
                if (e.currentTarget.hasPointerCapture(e.pointerId))
                  resize(e.clientY - startY - art);
              }}
              onkeydown={(e) => {
                if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
                  e.preventDefault();
                  resize(e.key === 'ArrowUp' ? -24 : 24);
                }
              }}
              onclick={(e) => {
                if (!e.detail || e.detail === 2) display.image_height = null;
              }}
            ></button>
          {/if}
        {/if}
        <PostActions {bookmark} {preferences} {api} {post} {jobs} />
        {#if !display.info_collapsed}
          <div class="information">
            <details>
              <summary>{labels.title(post.post)} · {ratings[post.rating]}</summary>
              {#if post.media}
                {@const m = post.media}
                {t('details')} · {post.post.site}
                {#if m.width && m.height}
                  · {m.width} × {m.height}{/if}
                {#if m.format}
                  · {m.format}{/if}
                {#if m.size !== null}
                  · {m.size} {t('bytes')}{/if}
                {#if m.kind}
                  · {t(m.kind)}{/if}
              {/if}
            </details>
            <button
              class="wrap"
              aria-pressed={display.wrap_tags}
              onclick={() => (display.wrap_tags = !display.wrap_tags)}
            >
              {t('wrap')}
            </button>
            <PostTags {tagClick} tags={post.tags} wrap={display.wrap_tags} />
          </div>
        {/if}
      </div>
    {/key}
  {:else}<p role="status">{hidden ? t('hidden') : t('pickPost')}</p>{/if}
</div>

<style>
  .content {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .picture {
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    flex-shrink: 0;
  }
  .expanded {
    flex: 1;
  }
  .post-panel .horizontal {
    border: none;
    border-radius: 0;
    padding: 0;
    min-height: 12px;
    background: transparent;
    cursor: row-resize;
    touch-action: none;
  }
  .horizontal::after {
    content: '';
    display: block;
    margin: auto;
    width: 44px;
    height: 3px;
    background: var(--muted);
  }
  .horizontal:hover::after,
  .horizontal:focus-visible::after {
    background: var(--accent);
  }
  .information {
    overflow: auto;
    flex: 1;
    min-height: 32px;
    overflow-wrap: anywhere;
    padding-top: var(--space-2);
  }
  .post-panel button[aria-pressed='true'] {
    color: var(--accent);
    border-color: var(--accent);
  }
  .post-panel header button,
  .post-panel .wrap {
    padding: 2px 6px;
    font-size: var(--text-sm);
  }
  .wrap {
    float: right;
  }
  summary {
    cursor: pointer;
  }
  .post-panel {
    position: relative;
    background: var(--surface);
    padding: 10px 16px 16px;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    gap: 12px;
    min-height: 0;
    border-left: 1px solid var(--border);
  }
  header {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
    overflow-wrap: anywhere;
  }
  .post-panel .close {
    background: none;
    border: none;
    margin-left: auto;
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
