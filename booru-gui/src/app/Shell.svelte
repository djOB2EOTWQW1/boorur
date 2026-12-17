<script lang="ts">
  import { en } from '../text/en';
  import { fullscreen } from '../actions/registry';

  let { error }: { error: string } = $props();
</script>

<svelte:head>
  <title>{en.title}</title>
</svelte:head>

<main>
  {#if import.meta.env.MODE === 'packaging'}
    {#await import('./Packaging.svelte') then { default: Packaging }}
      <Packaging />
    {/await}
  {:else}
    <h1>
      <svg viewBox="0 0 44 44" aria-hidden="true">
        <path fill="currentColor" d="M0 0h18v18H0zM26 0h18v18H26zM0 26h18v18H0z" />
        <circle cx="35" cy="35" r="9" fill="var(--text)" />
      </svg>
      {en.title}
    </h1>
  {/if}
  <footer>
    {#if error}<span role="alert">{error}</span>{/if}
    <kbd>{fullscreen.defaultBinding}</kbd>
    {en[fullscreen.labelKey]}
  </footer>
</main>

<style>
  main {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: var(--space-6);
  }

  h1 {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin: 0;
    font-size: var(--text-title);
    font-weight: var(--weight-title);
  }

  svg {
    width: var(--space-8);
    color: var(--accent);
  }
  footer {
    position: fixed;
    bottom: var(--space-4);
    display: flex;
    align-items: center;
    gap: var(--space-2);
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
  }
</style>
