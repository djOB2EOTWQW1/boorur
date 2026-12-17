import { tick } from 'svelte';
import { report, view, type Preview } from '../bridge/bench';
import { count, maxCards, step } from './layout';

const frame = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function settle() {
  await frame();
  await frame();
  await frame();
}

export function distribution(values: number[]) {
  const sorted = values.slice().sort((a, b) => a - b);
  const percentile = (p: number) => sorted[Math.ceil(p * sorted.length) - 1] ?? 0;
  return { n: sorted.length, p50: percentile(0.5), p95: percentile(0.95), max: percentile(1) };
}

async function decode(grid: HTMLElement) {
  await tick();
  const start = performance.now();
  const times = await Promise.all(
    Array.from(grid.querySelectorAll('img'), async (img) => {
      await img.decode();
      if (img.naturalWidth !== Number(img.dataset.width)) throw Error('image ' + img.src);
      return performance.now() - start;
    }),
  );
  return distribution(times);
}

function inspect(grid: HTMLElement, images: Preview[]) {
  const cols = Number(grid.dataset.columns);
  const cards = Array.from(grid.querySelectorAll('article'));
  const first = Number(cards[0]?.dataset.id);
  const last = Number(cards.at(-1)?.dataset.id);
  const expected = Math.floor(grid.scrollTop / step) * cols + 1;
  const end = Math.min(count, Math.ceil((grid.scrollTop + grid.clientHeight) / step) * cols);
  if (
    !first ||
    first > expected ||
    last < end ||
    cards.length > maxCards(grid.clientHeight, cols)
  ) {
    throw Error(
      JSON.stringify({
        first,
        last,
        expected,
        end,
        cols,
        top: grid.scrollTop,
        height: grid.clientHeight,
      }),
    );
  }
  cards.forEach((card, i) => {
    const id = first + i;
    const img = card.querySelector('img');
    if (
      Number(card.dataset.id) !== id ||
      img?.getAttribute('src') !== images[(id - 1) % images.length]?.source
    )
      throw Error('card ' + id);
  });
  return {
    width: grid.clientWidth,
    height: grid.clientHeight,
    cols,
    first,
    last,
    expected,
    cards: cards.length,
    rows: grid.querySelectorAll('.row').length,
    images: grid.querySelectorAll('img').length,
    dom: document.getElementsByTagName('*').length,
  };
}

export async function measure(
  grid: HTMLDivElement,
  images: Preview[],
  zoom: number,
  setImages: (visible: boolean) => void,
) {
  let errors = 0;
  const onError = () => errors++;
  grid.addEventListener('error', onError, true);
  const snapshot = () => inspect(grid, images);
  let currentZoom = zoom;
  const check = async (stage: string) => {
    await settle();
    await report({
      stage,
      ...snapshot(),
      native: await view('size'),
      zoom: currentZoom,
      dpr: devicePixelRatio,
      innerWidth,
    });
  };
  try {
    grid.scrollTop = 0;
    const cold = await decode(grid);
    await check('first');
    if (images.length) {
      setImages(false);
      await settle();
      setImages(true);
    }
    const warm = await decode(grid);
    await report({ stage: 'decode', cold, warm });
    await view('full');
    await sleep(250);
    await check('full');
    const times: number[] = [];
    for (const speed of [16, 126]) {
      let previous = await frame();
      for (let i = 0; i < 48; i++) {
        grid.scrollTop += speed;
        const now = await frame();
        times.push(now - previous);
        previous = now;
      }
      await check('scroll' + speed);
    }
    const frames = {
      ...distribution(times),
      over50: times.filter((t) => t > 50).length,
      over100: times.filter((t) => t > 100).length,
    };
    await report({ stage: 'frames', frames });
    grid.scrollTop = grid.scrollHeight / 2;
    await check('middle');
    const anchor = snapshot().expected;
    function assertAnchor() {
      const after = snapshot();
      if (anchor < after.expected || anchor >= after.expected + after.cols)
        throw Error('anchor ' + anchor + ' -> ' + after.expected);
    }
    for (const width of [800, 1200, 1920, 2560, 0]) {
      grid.style.maxWidth = width ? width + 'px' : '';
      await check('width' + width);
      assertAnchor();
    }
    for (let w = 800; w <= innerWidth; w += 72) {
      grid.style.maxWidth = w + 'px';
      await frame();
    }
    grid.style.maxWidth = '';
    await check('resize');
    assertAnchor();
    for (const action of [
      'leave',
      'normal',
      'max',
      zoom === 100 ? '125' : '100',
      String(zoom),
      'full',
    ]) {
      await view(action);
      if (Number(action)) currentZoom = Number(action);
      await sleep(160);
      await check('window-' + action);
    }
    let peak = 0,
      dom = 0;
    for (let cycle = 1; cycle <= 10; cycle++) {
      for (const part of [0, 0.25, 0.5, 0.75, 1, 0.75, 0.5, 0.25, 0]) {
        grid.scrollTop = grid.scrollHeight * part;
        await settle();
        const current = snapshot();
        peak = Math.max(peak, current.cards);
        dom = Math.max(dom, current.dom);
        if (part === 1 && current.last !== count) throw Error('end');
      }
      await report({ stage: 'cycle', cycle, peak, dom, errors });
    }
    await decode(grid);
    await sleep(1000);
    await check('rest');
    if (errors) throw Error('images ' + errors);
    return { frames, peak, dom, errors };
  } finally {
    grid.removeEventListener('error', onError, true);
    grid.style.maxWidth = '';
    await view('leave');
    await view(String(zoom));
  }
}
