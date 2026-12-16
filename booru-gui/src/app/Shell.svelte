<script lang="ts">
  import { en } from '../text/en';
</script>

<svelte:head>
  <title>{en.title}</title>
</svelte:head>

<main>
  <h1>
    <svg viewBox="0 0 44 44" aria-hidden="true">
      <path fill="currentColor" d="M0 0h18v18H0zM26 0h18v18H26zM0 26h18v18H0z" />
      <circle cx="35" cy="35" r="9" fill="var(--text)" />
    </svg>
    {en.title}
  </h1>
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
</style>
