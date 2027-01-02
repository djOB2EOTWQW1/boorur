import type { Client } from '../bridge/client';
import type { LocalMediaEntry } from '../bridge/types';

// Only the small canvas survives decoding. Keep full-size decoders and URI grants bounded.
const pending = new Set<() => Promise<void>>();
let active = 0;
function pump() {
  while (active < 3 && pending.size) {
    const job = pending.values().next().value!;
    pending.delete(job);
    active++;
    void job().finally(() => {
      active--;
      pump();
    });
  }
}

function frame(
  canvas: HTMLCanvasElement,
  source: { uri: string; video: boolean },
  signal: AbortSignal,
) {
  const media = source.video ? document.createElement('video') : new Image();
  if (media instanceof HTMLVideoElement) {
    media.muted = true;
    media.playsInline = true;
    media.preload = 'auto';
  }
  let dispose: () => void = () => {};
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(fail, 10000);
    function fail() {
      reject(new Error('thumbnail'));
    }
    function ready() {
      const [width, height] =
        media instanceof HTMLVideoElement
          ? [media.videoWidth, media.videoHeight]
          : [media.naturalWidth, media.naturalHeight];
      const ctx = canvas.getContext('2d');
      if (!ctx || !width || !height || signal.aborted) return fail();
      const scale = Math.min(1, 384 / width, 384 / height);
      canvas.width = Math.max(1, Math.round(width * scale));
      canvas.height = Math.max(1, Math.round(height * scale));
      try {
        ctx.drawImage(media, 0, 0, canvas.width, canvas.height);
        resolve();
      } catch {
        fail();
      }
    }
    const event = source.video ? 'loadeddata' : 'load';
    media.addEventListener(event, ready);
    media.addEventListener('error', fail);
    signal.addEventListener('abort', fail);
    media.src = source.uri;
    function cleanup() {
      clearTimeout(timer);
      signal.removeEventListener('abort', fail);
      media.removeEventListener(event, ready);
      media.removeEventListener('error', fail);
      media.removeAttribute('src');
      if (media instanceof HTMLVideoElement) media.load();
    }
    dispose = cleanup;
  }).finally(() => dispose());
}

export function thumbnail(
  canvas: HTMLCanvasElement,
  { api, row }: { api: Client; row: LocalMediaEntry },
) {
  let current: AbortController | undefined;
  const job = async () => {
    const signal = current!.signal;
    try {
      const grant = await api.localMedia({
        op: 'local_media_preview',
        id: row.id,
        binding: row.binding,
      });
      try {
        if (signal.aborted) return;
        canvas.dataset.video = String(grant.video);
        await frame(canvas, { uri: grant.uri, video: grant.video && !grant.poster }, signal);
        if (!signal.aborted) canvas.dataset.ready = 'true';
      } finally {
        await api.localMedia({ op: 'local_media_release', key: grant.key });
      }
    } catch {
      if (!signal.aborted) canvas.dataset.ready = 'false';
    }
  };
  function clear() {
    pending.delete(job);
    current?.abort();
    current = undefined;
    delete canvas.dataset.ready;
    canvas.width = canvas.height = 1;
  }
  const observer = new IntersectionObserver((entries) => {
    if (!entries.at(-1)?.isIntersecting) clear();
    else if (!current) {
      current = new AbortController();
      pending.add(job);
      pump();
    }
  });
  observer.observe(canvas);
  return {
    destroy() {
      observer.disconnect();
      clear();
    },
  };
}
