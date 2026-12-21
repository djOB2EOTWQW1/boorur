<script lang="ts">
  import type { Entry } from '../bridge/types';
  import type { Operation } from './model';
  import { t } from '../text/catalog';
  import Lock from './Lock.svelte';
  let {
    entries,
    current,
    command,
    move,
    context,
  }: {
    entries: Entry[];
    current: string;
    command: (op: Operation, key?: string) => void;
    move: (a: string, b: string) => void;
    context: (e: MouseEvent, key: string) => void;
  } = $props();
  let list = $state(false),
    query = $state(''),
    drag = '';
  let bar: HTMLElement;
  function focus(node: HTMLInputElement) {
    node.focus();
  }
  function title(item: Entry) {
    return [item.tags.join(' '), item.site].filter(Boolean).join(' · ') || t('newTab');
  }
  $effect(() => {
    if (current && bar)
      bar
        .querySelector('[aria-selected=true]')
        ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  });
</script>

<svelte:window
  onpointerdown={(e) => {
    if (!bar.contains(e.target as Node)) list = false;
  }}
  onkeydown={(e) => {
    if (e.key === 'Escape') list = false;
  }}
/>
<div class="bar" bind:this={bar}>
  <div class="strip" role="tablist" aria-label={t('tabs')}>
    {#each entries as item (item.key)}
      <div class="tab" class:active={item.key === current} class:unloaded={item.unloaded}>
        <button
          role="tab"
          aria-selected={item.key === current}
          draggable="true"
          ondragstart={(e) => {
            drag = item.key;
            e.dataTransfer?.setData('text/plain', drag);
          }}
          ondragend={() => (drag = '')}
          ondragover={(e) => e.preventDefault()}
          ondrop={(e) => {
            e.preventDefault();
            if (drag) move(drag, item.key);
            drag = '';
          }}
          oncontextmenu={(e) => context(e, item.key)}
          title={title(item)}
          onclick={() => command('activate', item.key)}
        >
          {#if item.private}<Lock />{/if}<span>{title(item)}</span>
        </button>
        <button aria-label={t('closeTab')} onclick={() => command('close', item.key)}>×</button>
      </div>
    {/each}
  </div>
  <button aria-label={t('newTab')} onclick={() => command('new')}>+</button>
  <button
    aria-label={t('tabs')}
    aria-expanded={list}
    onclick={() => {
      list = !list;
      query = '';
    }}
  >
    ⌄
  </button>
  {#if list}
    <div class="list">
      <input
        type="text"
        aria-label={t('findTab')}
        placeholder={t('findTab')}
        bind:value={query}
        use:focus
      />
      {#each entries.filter((i) => title(i).toLowerCase().includes(query.toLowerCase())) as item}
        <button
          onclick={() => {
            list = false;
            command('activate', item.key);
          }}
        >
          {#if item.private}<Lock />{/if}{title(item)}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .bar,
  .strip,
  .tab,
  button {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  .bar {
    position: relative;
    background: var(--surface);
    height: var(--tab-height);
  }
  .strip {
    flex: 1;
    overflow-x: auto;
    scrollbar-width: thin;
  }
  .tab {
    flex: 1 1 14rem;
    min-width: 8rem;
    max-width: 16rem;
    border-right: 1px solid var(--border);
    color: var(--muted);
  }
  .tab.active {
    background: var(--surface-active);
    color: var(--text);
    border-top: 2px solid var(--accent);
  }
  .tab.unloaded {
    opacity: 0.68;
  }
  .bar button {
    background: transparent;
    color: inherit;
    border: 0;
    border-radius: 0;
    gap: 0.35rem;
    min-height: 0;
    height: var(--tab-height);
  }
  .bar button:hover {
    background: var(--surface-active);
    color: var(--accent);
  }
  button[role='tab'] {
    flex: 1;
  }
  span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .list {
    position: absolute;
    top: 100%;
    right: 0;
    z-index: 6;
    background: var(--surface);
    padding: 0.5rem;
    border: 1px solid var(--border);
    width: 20rem;
    max-height: 60vh;
    overflow: auto;
  }
  .list button {
    width: 100%;
    overflow: hidden;
    white-space: nowrap;
  }
</style>
