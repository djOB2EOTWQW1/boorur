<script lang="ts">
  import logo from '../../src-tauri/icons/icon.png?no-inline';
  import { checkPackagedCore } from '../bridge/packaging';
  import { en } from '../text/en';
  import { packaging } from '../text/packaging';

  const core = checkPackagedCore().catch(() => false);
  let imageFailed = $state(false);
</script>

<section>
  <h1>
    <img src={logo} width="64" height="64" alt="" onerror={() => (imageFailed = true)} />
    {en.title}
  </h1>
  {#await core}
    {packaging.pending}
  {:then ok}
    {#if ok}
      <span>{packaging.success}</span>
    {:else}
      <span role="alert">{packaging.failure}</span>
    {/if}
  {/await}
  {#if imageFailed}<span role="alert">{packaging.imageFailure}</span>{/if}
</section>

<style>
  section {
    display: grid;
    justify-items: center;
    gap: var(--space-3);
    color: var(--accent);
  }
  h1 {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0;
    font-size: var(--text-title);
    font-weight: var(--weight-title);
    color: var(--text);
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
