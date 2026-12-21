<script lang="ts">
  import { applyAppearance, type Appearance } from './app/appearance';
  import Shell from './app/Shell.svelte';
  import { handleKey } from './actions/keyboard';
  import { fullscreen, type ActionId } from './actions/registry';
  import { toggleFullscreen } from './bridge/window';
  import { errors } from './text/errors';

  let { appearance }: { appearance?: Appearance } = $props();
  $effect(() => applyAppearance(document.documentElement, appearance));

  let error = $state('');
  let switching = false;

  const handlers = {
    'window.toggleFullscreen': async () => {
      if (switching) return;
      switching = true;
      error = '';
      try {
        await toggleFullscreen();
      } catch {
        error = errors.fullscreen;
      } finally {
        switching = false;
      }
    },
  };

  function dispatch(id: ActionId) {
    if (id === fullscreen.id) void handlers[id]();
  }
</script>

<svelte:window
  onkeydown={(event) => handleKey(event, dispatch)}
  onauxclick={(event) => {
    if (event.button === 1) event.preventDefault();
  }}
/>
<Shell {error} />
