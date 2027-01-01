<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { LocalMediaEntry } from '../bridge/types';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { clip } from '../video/state';
  import { t } from '../text/catalog';
  import { canOpen } from './model';

  let {
    api,
    file,
    index,
    count,
    more,
    move,
    expanded = $bindable(),
  }: {
    api: Client;
    file: LocalMediaEntry;
    index: number;
    count: number;
    more: boolean;
    move: (delta: number) => Promise<void>;
    expanded: boolean;
  } = $props();
  let source = $state<{ uri: string; video: boolean } | null>();
  let failed = $state(false);
  let video = $state<HTMLVideoElement>();
  let stage: HTMLDivElement;
  let native = $derived(
    source?.video &&
      api.capabilities.video === 'available' &&
      api.capabilities.inline_playback === 'available',
  );
  let selection = $derived(native && source ? 'local:' + source.uri.split('/').pop() : '');
  export function matches(key: string) {
    return selection === key;
  }
  let paused = $state(true);
  let volume = $state(0.7);
  let muted = $state(false);
  let position = $state(0);
  let duration = $state(0);
  let width = $state(0),
    height = $state(0);
  let naturalWidth = $state(0),
    naturalHeight = $state(0);
  let zoom = $state<number>();
  let fit = $derived(
    naturalWidth && naturalHeight ? Math.min(width / naturalWidth, height / naturalHeight, 1) : 1,
  );
  let scale = $derived(zoom ?? fit);
  let x = $state(0),
    y = $state(0);
  let drag: { x: number; y: number } | undefined;
  let fullscreenIssue = $state(false);

  $effect(() => {
    const entry = file;
    let valid = true;
    source = undefined;
    failed = false;
    naturalWidth = naturalHeight = 0;
    position = duration = 0;
    paused = true;
    reset();
    if (canOpen(entry)) {
      void api
        .localMedia({ op: 'local_media_view', id: entry.id })
        .then((result) => {
          if (valid) source = result;
        })
        .catch(() => {
          if (valid) failed = true;
        });
    }
    return () => {
      valid = false;
      if (canOpen(entry)) void api.localMedia({ op: 'local_media_view', id: null }).catch(() => {});
    };
  });

  $effect(() => {
    const key = selection;
    if (!key || failed) return;
    const rect = () =>
      clip(
        stage.getBoundingClientRect(),
        { left: 0, top: 0, right: innerWidth, bottom: innerHeight },
        innerWidth,
        false,
      );
    let previous = '';
    let active = true;
    function update() {
      const bounds = rect();
      if (!bounds || !active) return;
      const next = JSON.stringify(bounds);
      if (previous === next) return;
      const request = previous
        ? api.playbackBounds(key, 1, bounds)
        : api.playback(key, 1, bounds, [], true);
      previous = next;
      void request.catch(() => {
        if (active) failed = true;
      });
    }
    const observer = new ResizeObserver(update);
    observer.observe(stage);
    observer.observe(document.documentElement);
    window.addEventListener('scroll', update, true);
    update();
    return () => {
      active = false;
      observer.disconnect();
      window.removeEventListener('scroll', update, true);
      if (previous) void api.playbackClose(key, 1).catch(() => {});
    };
  });

  function reset() {
    zoom = undefined;
    x = y = 0;
    drag = undefined;
  }
  function limit(value: number, max: number) {
    return Math.max(-max, Math.min(value, max));
  }
  let maxX = $derived(Math.max(0, (naturalWidth * scale - width) / 2));
  let maxY = $derived(Math.max(0, (naturalHeight * scale - height) / 2));
  function magnify(target: number, dx = 0, dy = 0) {
    const next = Math.max(Math.min(fit, 0.1), Math.min(12, target));
    const ratio = next / scale;
    x = limit((limit(x, maxX) - dx) * ratio + dx, Math.max(0, (naturalWidth * next - width) / 2));
    y = limit((limit(y, maxY) - dy) * ratio + dy, Math.max(0, (naturalHeight * next - height) / 2));
    zoom = next;
  }
  function wheel(e: WheelEvent) {
    if (!naturalWidth || !scale) return;
    e.preventDefault();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    magnify(
      scale * (e.deltaY < 0 ? 1.2 : 1 / 1.2),
      e.clientX - rect.left - width / 2,
      e.clientY - rect.top - height / 2,
    );
  }
  function time(seconds: number) {
    if (!Number.isFinite(seconds)) return '0:00';
    return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
  }
  function play() {
    if (!video) return;
    if (video.paused)
      void video.play().catch((e) => {
        if (e.name !== 'AbortError') failed = true;
      });
    else video.pause();
  }
  function key(event: KeyboardEvent) {
    if (
      event.defaultPrevented ||
      event.target instanceof HTMLInputElement ||
      event.ctrlKey ||
      event.altKey ||
      event.metaKey
    )
      return;
    if (video && event.key === ' ' && !(event.target instanceof HTMLButtonElement)) play();
    else if (naturalWidth && ['+', '=', '-', '0'].includes(event.key)) {
      if (event.key === '0') reset();
      else magnify(scale * (event.key === '-' ? 0.8 : 1.25));
    } else return;
    event.preventDefault();
  }
  let originalFullscreen: boolean | undefined;
  $effect(() => {
    if (!expanded) return;
    return () => {
      if (originalFullscreen !== undefined) {
        void getCurrentWindow()
          .setFullscreen(originalFullscreen)
          .catch(() => (fullscreenIssue = true));
        originalFullscreen = undefined;
      }
    };
  });
  export async function fullscreen() {
    expanded = true;
    try {
      const app = getCurrentWindow();
      const before = await app.isFullscreen();
      if (!expanded) return;
      originalFullscreen ??= before;
      await app.setFullscreen(!before);
    } catch {
      fullscreenIssue = true;
    }
  }
</script>

<svelte:window onkeydown={key} />
<div class="viewer">
  <div bind:this={stage} class="stage" bind:clientWidth={width} bind:clientHeight={height}>
    {#if !canOpen(file)}<span>{t(`media.${file.status}`)}</span>
    {:else if failed || source === null}<span role="alert">{t('media.decode')}</span>
    {:else if !source}<span role="status">{t('search.loading')}</span>
    {:else if native}
      <span class="native-player" role="status">{t('search.loading')}</span>
    {:else if source.video}
      {#key source.uri}
        <video
          bind:this={video}
          src={source.uri}
          preload="metadata"
          playsinline
          bind:paused
          bind:currentTime={position}
          bind:duration
          bind:volume
          bind:muted
          onerror={() => (failed = true)}
        >
          <track kind="captions" />
        </video>
      {/key}
    {:else}
      <button
        class="canvas"
        class:pan={maxX > 0 || maxY > 0}
        aria-label={t('panImage')}
        onclick={(e) => {
          if (e.detail === 0) expanded = !expanded;
        }}
        ondblclick={() => {
          if (zoom === undefined) magnify(fit === 1 ? 2 : 1);
          else reset();
        }}
        onwheel={wheel}
        onpointerdown={(e) => {
          if (e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag = { x: e.clientX - limit(x, maxX), y: e.clientY - limit(y, maxY) };
        }}
        onpointermove={(e) => {
          if (drag) {
            x = limit(e.clientX - drag.x, maxX);
            y = limit(e.clientY - drag.y, maxY);
          }
        }}
        onlostpointercapture={() => (drag = undefined)}
      >
        <img
          src={source.uri}
          alt={file.name}
          draggable="false"
          onload={(e) => {
            if (!(e.currentTarget instanceof HTMLImageElement)) return;
            naturalWidth = e.currentTarget.naturalWidth;
            naturalHeight = e.currentTarget.naturalHeight;
          }}
          onerror={() => (failed = true)}
          style:width={naturalWidth * scale + 'px'}
          style:height={naturalHeight * scale + 'px'}
          style:transform={'translate(' + limit(x, maxX) + 'px,' + limit(y, maxY) + 'px)'}
        />
      </button>
    {/if}
  </div>
  {#if source?.video && !native && !failed}
    <div class="transport">
      <button
        onclick={play}
        aria-label={t(paused ? 'media.play' : 'media.pause')}
        title={t(paused ? 'media.play' : 'media.pause')}
      >
        {paused ? '▶' : 'Ⅱ'}
      </button>
      <span>{time(position)}</span>
      <input
        type="range"
        class="timeline"
        aria-label={t('media.seek')}
        min="0"
        max={Number.isFinite(duration) ? duration : 0}
        step="0.1"
        value={position}
        oninput={(e) => (position = e.currentTarget.valueAsNumber)}
      />
      <span>{time(duration)}</span>
      <button aria-pressed={muted} onclick={() => (muted = !muted)}>{t('videoMute')}</button>
      <input
        type="range"
        class="volume"
        aria-label={t('media.volume')}
        min="0"
        max="1"
        step="0.01"
        value={muted ? 0 : volume}
        oninput={(e) => {
          muted = false;
          volume = e.currentTarget.valueAsNumber;
        }}
      />
    </div>
  {/if}
  <div class="controls">
    <button
      disabled={index <= 0}
      title={t('media.prev')}
      aria-label={t('media.prev')}
      onclick={() => move(-1)}
    >
      ←
    </button>
    <span>{index + 1} / {count}{more ? '+' : ''}</span>
    <button
      disabled={index + 1 === count && !more}
      title={t('media.next')}
      aria-label={t('media.next')}
      onclick={() => move(1)}
    >
      →
    </button>
    {#if naturalWidth && !failed}
      <button aria-label={t('zoomOut')} title={t('zoomOut')} onclick={() => magnify(scale / 1.25)}>
        −
      </button>
      <button title={t('viewerActual')} onclick={() => magnify(1)}>
        {Math.round(scale * 100)}%
      </button>
      <button aria-label={t('zoomIn')} title={t('zoomIn')} onclick={() => magnify(scale * 1.25)}>
        +
      </button>
      <button title={t('viewerFit')} aria-label={t('viewerFit')} onclick={reset}>⤢</button>
    {/if}
    <button class="expand" onclick={() => (expanded = !expanded)}>
      {t(expanded ? 'media.collapse' : 'media.expand')}
    </button>
    <button title={t('toggleFullscreen')} aria-label={t('toggleFullscreen')} onclick={fullscreen}>
      ⛶
    </button>
  </div>
  {#if fullscreenIssue}<span role="alert">{t('errors.fullscreen')}</span>{/if}
</div>

<style>
  .viewer {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    flex: 1;
    background: var(--surface);
    border-radius: var(--radius-lg);
    overflow: hidden;
  }
  .stage {
    flex: 1;
    min-height: 0;
    position: relative;
    display: grid;
    place-items: center;
    overflow: hidden;
    background: #0d0e10;
    color: #e5e7ea;
  }
  .stage > span {
    padding: 1rem;
    text-align: center;
  }
  button {
    font: inherit;
    background: transparent;
    color: inherit;
    min-height: var(--control-height);
    min-width: 2rem;
    padding: 0.3rem 0.55rem;
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    cursor: pointer;
  }
  button:hover:enabled {
    background: var(--surface-active);
    color: var(--accent);
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .stage .canvas,
  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .stage .canvas {
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    padding: 0;
    touch-action: none;
    border: 0;
    cursor: zoom-in;
    background: transparent;
    outline-offset: -3px;
  }
  .stage .canvas:hover:enabled {
    background: transparent;
  }
  .canvas.pan {
    cursor: grab;
  }
  .canvas.pan:active {
    cursor: grabbing;
  }
  img {
    flex: none;
    pointer-events: none;
  }
  .controls,
  .transport {
    display: flex;
    align-items: center;
    gap: 0.2rem;
    padding: 0.35rem 0.5rem;
    flex-wrap: wrap;
    font-variant-numeric: tabular-nums;
  }
  .controls span,
  .transport span {
    font-size: var(--text-sm);
    color: var(--muted);
  }
  .expand {
    margin-left: auto;
    color: var(--accent);
  }
  .transport {
    border-bottom: 1px solid var(--border);
  }
  input {
    accent-color: var(--accent);
    cursor: pointer;
  }
  .timeline {
    flex: 1;
    min-width: 4rem;
  }
  .volume {
    width: 5rem;
  }
</style>
