<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount, tick } from 'svelte';

  type Settings = { run: string; count: number; backend: string; windowScale: number };
  type ImageInfo = { uri: string; encoded: number; rgba: number };
  type Status = {
    videoActive: boolean;
    firstMs?: number;
    color?: boolean;
    error?: string;
    position?: number;
    audioPts?: number;
    focused?: boolean;
    muted?: boolean;
    paused?: boolean;
    physicalSize?: [number, number];
    gtkScale?: number;
    frameBytes?: number;
  };

  let renderer = $state('gl');
  let detached = $state(false);
  let tab = $state(0);
  let index = $state(0);
  let count = $state(1);
  let uri = $state('');
  let picture: HTMLImageElement | undefined = $state();
  let note = $state('');
  let busy = $state(false);

  const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
  const command = <T,>(action: string) =>
    invoke<T>('media_operation', { operation: { action, tab, index, renderer, detached } });
  const report = (stage: string, extra: object = {}, done = false) =>
    invoke<void>('media_report', { data: { stage, ...extra }, done });

  async function image() {
    uri = '';
    await tick();
    const start = performance.now();
    const data = await command<ImageInfo>('image');
    uri = data.uri;
    await tick();
    if (!picture) throw Error('Image view absent');
    await picture.decode();
    return { data, ms: performance.now() - start };
  }

  async function video() {
    uri = '';
    await tick();
    const start = performance.now();
    await command('video');
    let stats: Status;
    do {
      stats = await command<Status>('status');
      if (stats.error) throw Error(stats.error);
      if (stats.color) return { stats, ms: performance.now() - start };
      await wait(20);
    } while (performance.now() - start < 3000);
    await report('frameTimeout', stats);
    throw Error('No colored frame within 3000 ms');
  }

  async function revoke() {
    uri = '';
    await command('revoke');
    await tick();
  }

  async function checks() {
    await report('muted');
    await wait(350);
    await command('unmute');
    await report('unmute');
    await wait(400);
    const audio = await command<Status>('status');
    await command('seek');
    await wait(320);
    const seek = await command<Status>('status');
    await command('resize');
    await command('focus');
    await wait(350);
    const resized = await command<Status>('status');
    await command('background');
    await report('paused');
    await wait(220);
    const pausedAt = await command<Status>('status');
    await report('pausedStable');
    await wait(220);
    const pausedLater = await command<Status>('status');
    await command('play');
    await wait(160);
    const minimized = await command<Status>('measureMinimize');
    await command('mute');
    await report('playback', { audio, seek, resized, pausedAt, pausedLater, minimized });
    if (detached) {
      await command('closeviewer');
      await wait(120);
      await report('viewerClosed', await command<Status>('status'));
    }
  }

  async function run(settings: Settings) {
    const [mode, backend, placement] = settings.run.split('.');
    renderer = backend === 'sw' ? 'sw' : 'gl';
    detached = placement === 'viewer';
    await report('ready', {
      backend: settings.backend,
      scale: settings.windowScale,
      dpr: devicePixelRatio,
    });
    await wait(mode === 'quick' ? 350 : 1500);
    if (mode === 'empty') {
      await wait(31000);
      return;
    }
    if (mode === 'quick') {
      for (index = 0; index < 3; index++) {
        await command('viewport');
        await wait(140);
        await report('viewport', {
          index,
          width: innerWidth,
          height: innerHeight,
          dpr: devicePixelRatio,
        });
      }
      index = 1;
      await command('viewport');
      await command('zoom');
      await wait(140);
      await report('zoom', {
        factor: 1.25,
        width: innerWidth,
        height: innerHeight,
        dpr: devicePixelRatio,
      });
      index = 0;
      await command('zoom');
    }
    await report('start');
    const seriesCount = mode === 'full' ? 3 : 1;
    const items = mode === 'full' ? count : 2;
    for (let series = 0; series < seriesCount; series++) {
      if (series > 0) {
        tab = 1 - tab;
        await command('activate');
      }
      for (let i = 0; i < items; i++) {
        index = i;
        const { data, ms } = await image();
        await report('image', { series, index, ms, encoded: data.encoded, rgba: data.rgba });
      }
      if (mode === 'crashimage') {
        await report('crash');
        await wait(120000);
        return;
      }
      const old = uri;
      await revoke();
      const reload = (src: string) =>
        new Promise<boolean>((resolve) => {
          const revoked = new Image();
          revoked.onload = () => resolve(false);
          revoked.onerror = () => resolve(true);
          revoked.src = src;
        });
      const denied = await reload(old);
      const freshDenied = await reload(old + '?revoked');
      await report('revokedImage', { denied, freshDenied, domCleared: !picture });
      if (!freshDenied) throw Error('New request for revoked image still loads');
      if (mode === 'crash') {
        index = 0;
        await video();
        await report('crash');
        await wait(120000);
        return;
      }

      for (let i = 0; i < items; i++) {
        index = i;
        const { stats, ms } = await video();
        await report('video', { series, index, ms, ...stats });
        if (series === 0 && i === 0) await checks();
      }
      if (mode === 'quick') {
        await command('unmute');
        await report('beforeAudibleUnload');
        await wait(400);
      }
      await revoke();
      const state = await command<Status>('status');
      await report('unloaded', { series, ...state });
      if (state.videoActive) throw Error('Player survives revoke');
      if (series < seriesCount - 1) await wait(1000);
    }
    const started = performance.now();
    for (const seconds of mode === 'quick' ? [1] : [1, 5, 30]) {
      await wait(Math.max(0, seconds * 1000 - (performance.now() - started)));
      await report('idle', { seconds });
    }
  }

  async function userAction(action: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    try {
      await action();
      note = 'Ready';
    } catch (error) {
      note = String(error);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void (async () => {
      try {
        const settings = await command<Settings>('settings');
        count = settings.count;
        if (settings.run) {
          busy = true;
          await run(settings);
          await report('done', {}, true);
        }
      } catch (error) {
        note = String(error);
        await report('error', { message: note }, true);
      } finally {
        busy = false;
      }
    })();
  });
</script>

<main>
  <h1>Media probe</h1>
  <section aria-label="Media selection">
    <label>
      Renderer <select bind:value={renderer}>
        <option value="gl">OpenGL</option><option value="sw">Software</option>
      </select>
    </label>
    <label><input type="checkbox" bind:checked={detached} /> Separate window</label>
    <label>Fixture <input type="number" min="0" max={count - 1} bind:value={index} /></label>
    <button disabled={busy} onclick={() => userAction(image)}>Image</button>
    <button disabled={busy} onclick={() => userAction(video)}>Video</button>
    <button disabled={busy} onclick={() => userAction(revoke)}>Unload</button>
    <button
      disabled={busy}
      onclick={() =>
        userAction(async () => {
          await revoke();
          tab = 1 - tab;
          await command('activate');
        })}
    >
      Switch tab
    </button>
  </section>
  <section aria-label="Playback">
    {#each ['play', 'pause', 'seek', 'unmute', 'mute', 'resize', 'focus', 'minimize'] as action (action)}
      <button disabled={busy} onclick={() => userAction(() => command(action))}>{action}</button>
    {/each}
  </section>
  <output>{note}</output>
  {#if uri}
    <img bind:this={picture} src={uri} alt="Synthetic media fixture" />
  {/if}
</main>

<style>
  main {
    padding: 1rem;
    display: grid;
    gap: 0.75rem;
    overflow: auto;
    max-height: 100vh;
  }

  section {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.625rem;
  }

  img {
    width: 100%;
    max-height: 65vh;
    object-fit: contain;
  }

  input[type='number'] {
    width: 4rem;
  }
</style>
