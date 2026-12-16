<script lang="ts">
  import './styles/tokens.css';
  import './styles/base.css';
  import Shell from './app/Shell.svelte';
  import { handleKey } from './actions/keyboard';
  import type { ActionId } from './actions/registry';
  import { toggleFullscreen } from './bridge/window';
  import { errors } from './text/errors';

  let error = $state('');
  let switching = false;

  const handlers: Record<ActionId, () => Promise<void>> = {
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
    void handlers[id]();
  }
</script>

<svelte:window onkeydown={(event) => handleKey(event, dispatch)} />
<Shell {error} />
