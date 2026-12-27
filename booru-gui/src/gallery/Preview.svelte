<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost } from '../bridge/types';
  import { text } from '../text/search';
  let {
    api,
    post,
    message,
    measure,
    failed,
  }: {
    failed?: () => void;
    api: Client;
    post: SearchPost;
    message?: string;
    measure: (w: number, h: number) => void;
  } = $props();
  let broken = $state(false);
  function bind(node: HTMLImageElement) {
    const unbind = api.bindPreview(node, post.selection);
    return { destroy: unbind };
  }
</script>

{#if !post.has_preview}
  <span>{text.missing}</span>
{:else if message || broken}
  <span>{message ?? text.broken}</span>
{:else}
  <img
    draggable="false"
    use:bind
    alt={text.post(post.post.number, post.rating)}
    onload={(event) => {
      const image = event.currentTarget;
      if (image instanceof HTMLImageElement && image.naturalWidth)
        measure(image.naturalWidth, image.naturalHeight);
    }}
    onerror={(event) => {
      if (event.currentTarget.hasAttribute('src')) {
        broken = true;
        failed?.();
      }
    }}
  />
{/if}

<style>
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  img:not([src]) {
    visibility: hidden;
  }
  span {
    color: var(--muted);
    font-size: var(--text-sm);
    padding: var(--space-2);
    text-align: center;
  }
</style>
