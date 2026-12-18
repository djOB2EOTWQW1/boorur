<script module lang="ts">
  function revoke(image: HTMLImageElement) {
    return { destroy: () => image.removeAttribute('src') };
  }
</script>

<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost } from '../bridge/types';
  import { text } from '../text/search';
  import Preview from '../gallery/Preview.svelte';
  let {
    api,
    post,
    message,
    sample,
  }: { api: Client; post: SearchPost; message?: string; sample?: string | null } = $props();
  let decoded = $state<string>();
  let failed = $state<string>();
  const loaded = $derived(!!sample && sample === decoded);
  // Undefined is pending. Null means the bridge has no larger image.
  const fallback = $derived(sample === null || (!!sample && sample === failed));
</script>

<div class="art">
  {#if !loaded && !fallback}
    <div class="loading" role="status">
      <progress aria-label={text.loading}></progress>
      {text.loading}
    </div>
  {/if}
  <div class="preview" class:hidden={!fallback}>
    <Preview {api} {post} {message} measure={() => {}} />
  </div>
  {#if sample}
    <img
      class="sample"
      class:hidden={!loaded}
      src={sample}
      draggable="false"
      alt=""
      onload={(event) => (decoded = event.currentTarget.getAttribute('src') ?? undefined)}
      onerror={(event) => (failed = event.currentTarget.getAttribute('src') ?? undefined)}
      use:revoke
    />
  {/if}
</div>

<style>
  .art {
    position: relative;
    background: var(--canvas);
    border-radius: 6px;
    overflow: hidden;
  }
  .loading,
  .preview,
  .sample {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .loading {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .preview {
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    place-items: center;
  }
  .sample {
    object-fit: contain;
  }
  .hidden {
    visibility: hidden;
  }
</style>
