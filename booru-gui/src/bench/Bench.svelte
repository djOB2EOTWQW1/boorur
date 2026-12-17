<script lang="ts">
  import { onMount } from 'svelte';
  import { prepare, settings, view, report, type Preview } from '../bridge/bench';
  import { text } from '../text/bench';
  import { handleKey } from '../actions/keyboard';
  import { toggleFullscreen } from '../bridge/window';
  import VirtualGrid from './VirtualGrid.svelte';
  import { measure } from './metrics';
  import { count } from './layout';

  let container: HTMLDivElement = $state()!;
  let columns = $state(1);
  let images = $state.raw<Preview[]>([]);
  let active = $state(true);
  let status = $state(text.ready);
  let message = $state('');
  let zoom = $state(100);
  let busy = $state(true);

  async function run(auto = false) {
    busy = true;
    status = text.running;
    try {
      const summary = await measure(
        container,
        active ? images : [],
        zoom,
        (value) => (active = value),
      );
      message = JSON.stringify(summary);
      status = text.done;
      await report({ summary }, auto);
    } catch (error) {
      status = text.failed;
      message = String(error);
      await report({ error: message }, auto);
    } finally {
      busy = false;
    }
  }

  async function init() {
    const config = await settings();
    const [mode, scale] = config.run.split('-');
    active = mode !== 'empty';
    zoom = Number(scale || 100);
    await view(String(zoom));
    await report({ stage: 'init', mode: import.meta.env.MODE, zoom, bytes: config.bytes });
    if (config.run) await new Promise((r) => setTimeout(r, 350));
    const start = performance.now();
    const items = active ? await prepare() : [];
    await report({ stage: 'prepared', ms: performance.now() - start, items: items.length });
    images = items;
    if (config.run) await run(true);
    else busy = false;
  }
  onMount(() => {
    void init().catch((error) => {
      status = text.failed;
      message = String(error);
      void report({ error: message }, true);
    });
  });
</script>

<svelte:window
  onkeydown={(e) =>
    handleKey(e, () => {
      if (!busy) void toggleFullscreen();
    })}
/>
<main>
  <header>
    <strong>{text.title} · {import.meta.env.MODE}</strong>
    <span>{count} {text.cards} · {columns} {text.columns}</span>
    <button disabled={busy} onclick={() => (active = !active)}>
      {active ? text.empty : text.show}
    </button>
    <label>
      {text.zoom}
      <select
        disabled={busy}
        bind:value={zoom}
        onchange={(event) => void view(event.currentTarget.value)}
      >
        {#each [100, 125, 150] as z}<option value={z}>{z}%</option>{/each}
      </select>
    </label>
    <button disabled={busy} onclick={() => run()}>{text.start}</button>
    <output title={message}>{status}</output>
  </header>
  <VirtualGrid images={active ? images : []} bind:container bind:columns />
</main>

<style>
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    flex-wrap: wrap;
    padding: var(--space-3);
    color: var(--muted);
  }
  strong,
  output {
    color: var(--accent);
  }
  button,
  select {
    background: var(--surface);
    border: 1px solid var(--border);
    padding: var(--space-1) var(--space-2);
    color: var(--text);
    border-radius: var(--radius-sm);
  }
  button:enabled:hover {
    background: var(--surface-active);
  }
</style>
