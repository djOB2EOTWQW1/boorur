<script lang="ts">
  import { resolveKey } from '../actions/keyboard';
  import { t } from '../text/catalog';
  import { sites } from '../text/search';
  import { visible, label, defaults } from './layout';
  import { actions, bindingLabel } from '../actions/registry';
  import type { Operation } from '../tabs/model';
  import type { Site } from '../bridge/types';
  let {
    config,
    command,
    multiple,
    popup,
    run,
    layout,
    changeLayout,
    close,
  }: {
    config: Record<string, string[]>;
    command: (op: Operation, key?: string) => void;
    multiple: boolean;
    popup?: { key: string; x: number; y: number };
    layout: number;
    changeLayout: (n: number) => void;
    run: (id: string) => void;
    close: () => void;
  } = $props();
  const sections = $derived(visible(config, 'sections'));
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
        {label(id)}
      </button>
    {/each}
  {/if}
  {#if section || popup}
    <div class="commands">
      {#each popup ? defaults.tabs! : visible(config, section!) as op}
        {@const action = actions.find((a) => a.id === 'tab.' + op)}
        {@const index = ['masonry', 'cells', 'rows'].indexOf(op)}
        {#if action}
          <button
            disabled={!multiple && (op === 'unload' || op === 'others')}
            onclick={() => select(op as Operation)}
          >
            {label(op)}<kbd>{bindingLabel(action)}</kbd>
          </button>
        {:else if op === 'sites'}
          {#each Object.keys(sites) as site}
            <button onclick={() => select(site as Site)}>
              {t('newTab')} · {sites[site as Site]}
            </button>
          {/each}
        {:else if index >= 0}<button
            aria-pressed={layout === index}
            onclick={() => changeLayout(index)}
          >
            {label(op)}
          </button>
        {:else}<button onclick={() => run(op)}>
            {label(op)}{#if op === 'fullscreen' || op === 'settings'}<kbd>
                {bindingLabel(
                  actions.find(
                    (a) =>
                      a.id ===
                      (op === 'settings' ? 'window.openSettings' : 'window.toggleFullscreen'),
                  )!,
                )}
              </kbd>{/if}
          </button>
        {/if}
      {/each}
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
