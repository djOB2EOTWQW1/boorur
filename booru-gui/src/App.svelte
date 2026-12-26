<script lang="ts">
  import { type Appearance } from './app/appearance';
  import Shell from './app/Shell.svelte';
  import { resolveKey, isEditing } from './actions/keyboard';
  import { fullscreen, type ActionId } from './actions/registry';
  import { toggleFullscreen, windowRole } from './bridge/window';
  import { errors } from './text/errors';

  let { appearance }: { appearance?: Appearance } = $props();

  const role = windowRole();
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
    if (role === 'main' && id === fullscreen.id) void handlers[id]();
  }
</script>

<svelte:window
  oncontextmenu={(e) => e.preventDefault()}
  onkeydown={(event) => {
    if (role === 'main' && resolveKey(event, isEditing(event.target)) === fullscreen.id) {
      event.preventDefault();
      dispatch(fullscreen.id);
    }
  }}
  onauxclick={(event) => {
    if (event.button === 1) event.preventDefault();
  }}
/>
<Shell {error} {appearance} />
