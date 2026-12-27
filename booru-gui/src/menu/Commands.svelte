<script lang="ts">
  import { resolveKey } from '../actions/keyboard';
  import { t } from '../text/catalog';
  import { sites } from '../text/search';
  import { labels } from '../text/downloads';
  import { actions, bindingLabel, actionLabel } from '../actions/registry';
  import type { Operation } from '../tabs/model';
  import type { Site } from '../bridge/types';
  let {
    command,
    multiple,
    popup,
    run,
    layout,
    changeLayout,
    close,
  }: {
    command: (op: Operation, key?: string) => void;
    multiple: boolean;
    popup?: { key: string; x: number; y: number };
    layout: number;
    changeLayout: (n: number) => void;
    run: (id: 'fullscreen' | 'downloads' | 'settings' | 'search') => void;
    close: () => void;
  } = $props();
  const sections = ['file', 'view', 'submit', 'tabs', 'tools'] as const;
  let section = $state<string>();
  let root: HTMLElement;
  export function focus() {
    root.querySelector('button')?.focus();
  }
  function dismiss() {
    section = undefined;
    if (popup) close();
  }
  function select(op: Operation) {
    command(op, popup?.key);
  }
</script>

<svelte:window
  onpointerdown={(e) => {
    if (!root.contains(e.target as Node)) dismiss();
  }}
  onkeydown={(e) => {
    if (resolveKey(e, false, 'menu') === 'menu.dismiss' && (popup || section)) {
      e.preventDefault();
      dismiss();
    }
  }}
/>
<nav
  bind:this={root}
  aria-label={t('commands')}
  class:popup={!!popup}
  style:left={popup ? popup.x + 'px' : undefined}
  style:top={popup ? popup.y + 'px' : undefined}
>
  {#if !popup}
    {#each sections as id}
      <button
        aria-expanded={section === id}
        onclick={() => (section = section === id ? undefined : id)}
      >
        {t(id)}
      </button>
    {/each}
  {/if}
  {#if section || popup}
    <div class="commands">
      {#if section === 'file' || section === 'tabs' || popup}
        {#each ['new', 'private', 'ordinary', 'duplicate', 'close', 'reopen', 'unload', 'others'] as const as op}
          {@const action = actions.find((a) => a.id === 'tab.' + op)!}
          <button
            disabled={!multiple && (op === 'unload' || op === 'others')}
            onclick={() => select(op)}
          >
            {actionLabel(action)}<kbd>{bindingLabel(action)}</kbd>
          </button>
        {/each}
        {#if !multiple}<small>{t('unloadHint')}</small>{/if}
        {#each Object.keys(sites) as site}
          <button onclick={() => select(site as Site)}>
            {t('newTab')} · {sites[site as Site]}
          </button>
        {/each}
      {:else if section === 'view'}
        {#each ['masonry', 'cells', 'rows'] as const as id, i}
          <button aria-pressed={layout === i} onclick={() => changeLayout(i)}>{t(id)}</button>
        {/each}
        <button onclick={() => run('fullscreen')}>
          {t('toggleFullscreen')}<kbd>{bindingLabel(actions[0])}</kbd>
        </button>
      {:else if section === 'submit'}
        <button onclick={() => run('search')}>{t('focusSearch')}</button>
      {:else}
        <button onclick={() => run('downloads')}>{labels.downloads}</button>
        <button onclick={() => run('settings')}>{t('settings.title')}</button>
      {/if}
    </div>
  {/if}
</nav>

<style>
  nav .commands button[aria-pressed='true'] {
    color: var(--accent);
  }
  nav {
    position: relative;
    display: flex;
    background: var(--surface);
    z-index: 10;
  }
  nav.popup {
    position: fixed;
  }
  small {
    padding: 0.35rem 0.65rem;
    color: var(--muted);
  }
  .commands {
    position: absolute;
    top: 100%;
    left: 0;
    display: grid;
    min-width: min(17rem, 270px);
    max-height: 62vh;
    overflow: auto;
    background: var(--surface);
    border: 1px solid var(--border);
    padding: 0.25rem;
  }
  nav button {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.8rem;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    padding: 0.35rem 0.65rem;
    cursor: pointer;
  }
  nav button:hover,
  button[aria-expanded='true'] {
    background: var(--surface-active);
  }
  button:disabled,
  kbd {
    color: var(--muted);
  }
  kbd {
    font: inherit;
    font-size: var(--text-sm);
  }
</style>
