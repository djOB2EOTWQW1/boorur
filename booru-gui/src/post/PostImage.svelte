<script module lang="ts">
  function revoke(image: HTMLImageElement) {
    return { destroy: () => image.removeAttribute('src') };
  }
</script>

<script lang="ts">
  import { feedActionAvailable } from '../actions/availability';
  import { imageGesture } from '../actions/pointer';
  import { resolveKey } from '../actions/keyboard';
  function pointer(e: MouseEvent) {
    const action = imageGesture(e, feedActionAvailable(api.capabilities));
    if (action === 'feed.view') openViewer(post.selection);
    if (action === 'feed.menu') context(e, post.selection);
  }
  import type { Client } from '../bridge/client';
  import type { SearchPost } from '../bridge/types';
  import { text } from '../text/search';
  import Preview from '../gallery/Preview.svelte';
  let {
    api,
    post,
    message,
    openViewer,
    context,
    sample,
  }: {
    openViewer: (key: string) => void;
    context: (e: MouseEvent, key: string) => void;
    api: Client;
    post: SearchPost;
    message?: string;
    sample?: string | null;
  } = $props();
  let decoded = $state<string>();
  let failed = $state<string>();
  function report(image: Element, success: boolean) {
    const uri = image.getAttribute('src');
    if (!uri || uri !== sample) return;
    if (success) decoded = uri;
    else failed = uri;
    void api.panelPreviewDecoded(uri, success).catch(() => {});
  }

  const loaded = $derived(!!sample && sample === decoded);
  // Undefined is pending. Null means the bridge has no larger image.
  const fallback = $derived(sample === null || (!!sample && sample === failed));
</script>

<div
  class="art"
  role="button"
  tabindex="0"
  onclick={pointer}
  onkeydown={(e) => {
    if (resolveKey(e, false, 'feed', feedActionAvailable(api.capabilities)) === 'feed.view') {
      e.preventDefault();
      openViewer(post.selection);
    }
  }}
  oncontextmenu={(e) => {
    e.preventDefault();
    pointer(e);
  }}
>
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
    {#key sample}
      <img
        class="sample"
        class:hidden={!loaded}
        src={sample}
        draggable="false"
        alt=""
        onload={(event) => report(event.currentTarget, true)}
        onerror={(event) => report(event.currentTarget, false)}
        use:revoke
      />
    {/key}
  {/if}
</div>

<style>
  .art {
    position: relative;
    background: var(--canvas);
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
