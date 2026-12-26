<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { icons, type MenuItem } from './image';
  let { items, run }: { items: MenuItem[]; run: (action: string) => void } = $props();
  let root: HTMLDivElement;
  let sub = $state('');
  let fly = $state<HTMLDivElement>();
  let parent: HTMLButtonElement;
  let x = $state(0),
    y = $state(0);
  let rows = $derived(
    items.filter(
      (item, index) => !item.parent || items.findIndex((i) => i.parent === item.parent) === index,
    ),
  );
  async function open(button: HTMLButtonElement, name: string, focus = false) {
    parent = button;
    sub = name;
    await tick();
    if (!fly || !sub) return;
    const r = button.getBoundingClientRect();
    x = Math.max(
      0,
      Math.min(
        innerWidth - fly.offsetWidth,
        r.right + fly.offsetWidth > innerWidth ? r.left - fly.offsetWidth + 3 : r.right - 3,
      ),
    );
    y = Math.max(0, Math.min(r.top - 4, innerHeight - fly.offsetHeight - 4));
    if (focus) fly.querySelector<HTMLButtonElement>('button:enabled')?.focus();
  }
  function key(e: KeyboardEvent) {
    const button = e.target as HTMLButtonElement;
    const inside = fly?.contains(button);
    if (sub && (e.key === 'ArrowLeft' || e.key === 'Escape')) {
      sub = '';
      parent?.focus();
    } else if (e.key === 'ArrowRight' && button.dataset.parent)
      void open(button, button.dataset.parent, true);
    else if (['ArrowUp', 'ArrowDown', 'Home', 'End', 'Tab'].includes(e.key)) {
      const all = [
        ...(inside ? fly! : root).querySelectorAll<HTMLButtonElement>(':scope > button:enabled'),
      ];
      const i = all.indexOf(button);
      all[
        e.key === 'Home'
          ? 0
          : e.key === 'End'
            ? all.length - 1
            : (i + all.length + (e.key === 'ArrowUp' || e.shiftKey ? -1 : 1)) % all.length
      ]?.focus();
      if (!inside) sub = '';
    } else return;
    e.preventDefault();
    e.stopImmediatePropagation();
  }
  onMount(() => root.querySelector<HTMLButtonElement>('button:enabled')?.focus());
</script>

{#snippet icon(row: MenuItem)}
  <svg
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.7"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path d={icons[row.action]} />
  </svg>
{/snippet}
{#snippet caption(row: MenuItem)}
  {@const parts = row.label.split('\t')}
  <span>{parts[0]}</span>{#if parts[1]}<kbd>{parts[1]}</kbd>{/if}
{/snippet}
<div class="image-menu" bind:this={root} role="menu" tabindex="-1" onkeydown={key}>
  {#each rows as row, i}
    {#if i && rows[i - 1]?.group !== row.group}<hr />{/if}
    {#if row.parent}
      <button
        role="menuitem"
        data-parent={row.parent}
        aria-haspopup="menu"
        aria-expanded={sub === row.parent}
        onpointerenter={(e) => open(e.currentTarget, row.parent)}
        onclick={(e) => open(e.currentTarget, row.parent, true)}
      >
        {@render icon(row)}<span>{row.parent}</span><span>›</span>
      </button>
    {:else}
      <button
        role="menuitem"
        title={row.reason}
        aria-label={row.reason ? row.label.split('\t')[0] + ' · ' + row.reason : undefined}
        disabled={!row.enabled}
        onclick={() => run(row.action)}
        onpointerenter={() => (sub = '')}
      >
        {@render icon(row)}{@render caption(row)}
      </button>
    {/if}
  {/each}
  {#if sub}
    <div
      class="fly"
      role="menu"
      tabindex="-1"
      bind:this={fly}
      style:left={x + 'px'}
      style:top={y + 'px'}
    >
      {#each items.filter((i) => i.parent === sub) as row}
        <button
          role="menuitem"
          title={row.reason}
          aria-label={row.reason ? row.label.split('\t')[0] + ' · ' + row.reason : undefined}
          disabled={!row.enabled}
          onclick={() => run(row.action)}
        >
          {@render caption(row)}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  svg {
    width: var(--icon-size);
    height: var(--icon-size);
    color: var(--muted);
  }
  button[aria-expanded='true'] svg {
    color: var(--accent);
  }
  button span:first-of-type {
    margin-right: auto;
  }
  .image-menu,
  .fly {
    min-width: 14.5rem;
    display: grid;
  }
  .fly {
    position: fixed;
    z-index: 22;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 0.3rem;
    max-height: 95vh;
    overflow: auto;
  }
  button {
    color: inherit;
    background: transparent;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.55rem;
    font: inherit;
    border: 0;
    border-radius: var(--radius-sm);
    padding: 0.2rem 0.55rem;
    min-height: 1.7rem;
    text-align: left;
  }
  button:hover,
  button[aria-expanded='true'] {
    background: var(--surface-active);
  }
  button:disabled,
  kbd {
    color: var(--muted);
  }
  kbd {
    margin-left: 0.9rem;
    font: inherit;
    font-size: 0.9em;
  }
  hr {
    border: 0;
    border-top: 1px solid var(--border);
    width: 100%;
    margin: 0.22rem 0;
  }
</style>
