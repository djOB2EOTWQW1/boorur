<script lang="ts">
  import { windowRole } from '../bridge/window';
  import type { Appearance } from './appearance';
  import { en } from '../text/en';
  import { actionLabel, bindingLabel, fullscreen } from '../actions/registry';
  let { error, appearance }: { error: string; appearance?: Appearance } = $props();
  const role = windowRole();
</script>

<svelte:head><title>{en.title}</title></svelte:head>

{#if import.meta.env.MODE === 'packaging'}
  <main>
    {#await import('./Packaging.svelte') then { default: Packaging }}
      <Packaging />
    {/await}
    <footer><kbd>{bindingLabel(fullscreen)}</kbd> {actionLabel(fullscreen)}</footer>
  </main>
{:else if role === 'settings'}
  {#await import('../settings/Settings.svelte') then { default: Settings }}
    <Settings />
  {/await}
{:else if role === 'main'}
  {#await import('./Main.svelte') then { default: Main }}
    <Main {appearance} />
  {/await}
{/if}
{#if error}<span role="alert">{error}</span>{/if}

<style>
  main {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: var(--space-6);
  }
  footer,
  [role='alert'] {
    position: fixed;
    bottom: var(--space-4);
    right: var(--space-4);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  kbd {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 0 var(--space-1);
    font: inherit;
    color: var(--text);
  }
  [role='alert'] {
    color: var(--error);
    background: var(--canvas);
    padding: 8px;
  }
</style>
