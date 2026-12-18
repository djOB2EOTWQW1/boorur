<script module lang="ts">
  function revoke(image: HTMLImageElement) {
    return { destroy: () => image.removeAttribute('src') };
  }
</script>

<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost } from '../bridge/types';
  import Preview from '../gallery/Preview.svelte';
  let {
    api,
    post,
    message,
    sample,
  }: { api: Client; post: SearchPost; message?: string; sample?: string } = $props();
  let decoded = $state<string>();
  const loaded = $derived(!!sample && sample === decoded);
</script>

<div class="art">
  <div class="preview" class:hidden={loaded}>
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
      onerror={() => (decoded = undefined)}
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
  .preview,
  .sample {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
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
