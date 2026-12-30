<script lang="ts">
  import Controls from '../video/Controls.svelte';
  let controls: Controls;
  export function play(key: string) {
    controls.play(key);
  }
  import ImageMenu from './ImageMenu.svelte';
  import { imageMenu } from './image';
  import { ViewerRevision, neighbor } from '../viewer/navigation';
  import type { SearchPost } from '../bridge/types';
  import { tick, untrack } from 'svelte';
  import type { Client } from '../bridge/client';
  import { active, forPost, needsFolder, rendition, submit } from '../downloads/jobs';
  import type { Job, Preferences, RuleRow } from '../bridge/types';
  import { t } from '../text/catalog';
  import { sites, describe } from '../text/search';
  import type { Snapshot } from '../search/feed';
  let {
    hideCount = false,
    api,
    selected,
    blocked,
    privateTab,
    view,
    report,
    jobs,
    preferences,
    toggle,
    bookmark,
    rules,
    preview,
    search,
  }: {
    hideCount?: boolean;
    jobs: Job[];
    preferences: Preferences | undefined;
    api: Client;
    selected?: string;
    blocked: boolean;
    privateTab: boolean;
    view: Snapshot;
    report: (message: string) => void;
    bookmark: (post: import('../bridge/types').SearchPost, create?: boolean) => void;
    rules: () => void;
    preview: (index: number) => void;
    search: (name: string) => void;
    toggle: () => void;
  } = $props();
  let root: HTMLDivElement;
  let popup = $state<{ key: string; x: number; y: number }>();
  let choices = $state<HTMLDivElement>();
  const post = $derived(view.posts.find((p) => p.selection === popup?.key));
  let info: HTMLDialogElement;
  let detail = $state.raw<SearchPost>();
  let terms = $state<string[]>([]);
  const revisions = new ViewerRevision();
  let viewerKey = $state('');
  let returned: HTMLElement | null = null;
  let separate = false;
  export function stop() {
    if (!viewerKey) return;
    viewerKey = '';
    revisions.close();
    void api.closeViewer().catch(() => {});
  }
  function items(item: SearchPost) {
    const job = forPost(jobs, item.post);
    return imageMenu(
      item,
      !rendition(item, preferences?.download_quality ?? 'original') ||
        !!(job && (active(job) || (job.saved_file && job.state.status !== 'succeeded'))),
      api.capabilities,
    );
  }
  export async function open(key: string, detached = false, original = false) {
    const item = view.posts.find((p) => p.selection === key);
    if (!item) return;
    const rows = items(item);
    const reason = rows.find((i) => i.action === (detached ? 'window' : 'viewer'))?.reason;
    if (reason) {
      report(reason);
      return;
    }
    if (!viewerKey) returned = document.activeElement as HTMLElement;
    viewerKey = key;
    const revision = revisions.open();
    separate = detached;
    try {
      await api.viewer(key, detached, rows, revision, original);
    } catch (e) {
      if (revisions.isCurrent(revision)) {
        revisions.close();
        viewerKey = '';
        report(describe(e));
      }
    }
  }
  export async function native(key: string, action: string, detached: boolean, revision: number) {
    if (!viewerKey) return controls.native(key, action, revision);
    if (!revisions.isCurrent(revision)) return;
    if (key !== viewerKey || detached !== separate) return;
    const item = view.posts.find((p) => p.selection === key);
    if (!item) return;
    if (action === 'reload') return open(key, detached);
    if (action === 'previous' || action === 'next') {
      const next = neighbor(view.posts, key, action === 'next' ? 1 : -1);
      if (next) await open(next.selection, detached);
      return;
    }
    if (action === 'window' || action === 'viewer') {
      if ((action === 'window') !== detached) await open(key, !detached);
      return;
    }
    if (!['page', 'tags', 'image', 'id'].includes(action)) {
      viewerKey = '';
      revisions.close();
      await api.closeViewer();
      returned?.focus({ preventScroll: true });
    }
    if (action !== 'close') await act(item, action);
  }
  async function act(item: SearchPost, action: string) {
    const key = item.selection;
    if (!view.posts.some((p) => p.selection === key)) return;
    close();
    origin?.focus({ preventScroll: true });
    report('');
    try {
      switch (action) {
        case 'viewer':
        case 'window':
          return await open(key, action === 'window');
        case 'preview':
          return preview(view.posts.findIndex((p) => p.selection === key));
        case 'bookmark':
        case 'folder':
          return bookmark(item, action === 'folder');
        case 'rules':
          return rules();
        case 'download':
        case 'save': {
          const job = forPost(jobs, item.post);
          if (!rendition(item, preferences?.download_quality ?? 'original') || (job && active(job)))
            return;
          await submit(
            api,
            key,
            action === 'save'
              ? 'once'
              : needsFolder(job, !!preferences?.system_folder)
                ? 'choose'
                : 'normal',
          );
          break;
        }
        case 'browser':
          await api.openPost(key);
          break;
        case 'page':
        case 'image':
        case 'tags':
        case 'id':
          await api.copyPost(key, action);
          break;
        case 'addRule':
        case 'editRules':
          await api.locateRule(key, action === 'addRule' ? 'new' : 'editor');
          break;
        case 'why':
          popup = { key, x: 0, y: 0 };
          await explain(key);
          break;
        case 'artist':
        case 'character':
        case 'copyright':
        case 'information':
          terms =
            action === 'information'
              ? []
              : [...new Set(item.tags.filter((t) => t.category === action).map((t) => t.name))];
          if (terms.length === 1) return search(terms[0]!);
          detail = item;
          await tick();
          if (detail) info.showModal();
          break;
      }
    } catch (e) {
      if (view.posts.some((p) => p.selection === key)) report(describe(e));
    }
  }
  export function invoke(item: SearchPost, action: string) {
    if (action === 'feed.menu') void show(item.selection, innerWidth / 2, innerHeight / 2);
    else void act(item, action === 'post.saveAs' ? 'save' : 'browser');
  }
  export function download(item: SearchPost) {
    void act(item, 'download');
  }
  let dialog: HTMLDialogElement;
  let reasons = $state.raw<RuleRow[]>([]);
  let origin: HTMLElement | null = null;
  export function close() {
    detail = undefined;
    info?.close();
    popup = undefined;
    reasons = [];
    dialog?.close();
  }
  export async function context(event: MouseEvent, key: string) {
    origin = event.currentTarget as HTMLElement;
    const box = origin.getBoundingClientRect();
    await show(key, event.clientX || box.left, event.clientY || box.top);
  }
  async function show(key: string, x: number, y: number) {
    popup = { key, x, y };
    await tick();
    if (!popup || !choices) return;
    popup.x = Math.max(0, Math.min(x, innerWidth - choices.offsetWidth - 12));
    popup.y = Math.max(0, Math.min(y, innerHeight - choices.offsetHeight - 12));
    choices.querySelector<HTMLButtonElement>('button:enabled')?.focus();
  }
  async function explain(key: string) {
    try {
      const result = await api.why(key);
      if (popup?.key !== key) return;
      reasons = result.reasons;
      await tick();
      if (popup?.key === key) dialog.showModal();
    } catch (e) {
      close();
      report(describe(e));
    }
  }
  async function locate(id: string) {
    if (!popup?.key) return;
    try {
      await api.locateRule(popup.key, id);
      close();
    } catch (e) {
      close();
      report(describe(e));
    }
  }
  export function shortcut(action: 'bookmark' | 'download') {
    if (post) void act(post, action);
  }
  function dismiss(event: KeyboardEvent) {
    if (popup && event.key === 'Escape') {
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
      origin?.focus();
    }
  }
  const generation = $derived(view.generation);
  $effect(() => {
    generation;
    untrack(stop);
    close();
  });
</script>

<Controls
  bind:this={controls}
  {api}
  posts={view.posts}
  {preferences}
  {selected}
  blocked={blocked || !!viewerKey || !!popup}
  {privateTab}
  {items}
  {report}
  {act}
  {open}
/>

<svelte:window
  onpointerdown={(e) => {
    if (!root.contains(e.target as Node)) close();
  }}
  onkeydown={dismiss}
/>
<div class="blacklist" class:noCount={hideCount} bind:this={root}>
  <button
    hidden={hideCount}
    class="hidden-count"
    aria-expanded={popup?.key === ''}
    onclick={(e) => {
      if (popup) {
        close();
        return;
      }
      origin = e.currentTarget;
      const rect = origin.getBoundingClientRect();
      void show('', rect.left, rect.bottom + 4);
    }}
  >
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="1.7"
      aria-hidden="true"
    >
      {#if view.shown}<path d="M2 12Q12 -3 22 12Q12 27 2 12Z" /><circle cx="12" cy="12" r="3" />
      {:else}<path d="M3 3l18 18M9 5Q17 4 22 12l-3 4M5 7l-3 5q6 9 14 6" />{/if}
    </svg>{t(view.shown ? 'ruleShown' : 'ruleHidden', { count: view.hidden ?? 0 })}
  </button>
  {#if popup}
    <div bind:this={choices} class="choices" style:left={popup.x + 'px'} style:top={popup.y + 'px'}>
      {#if popup.key}
        {#if post}<ImageMenu items={items(post)} run={(action) => post && act(post, action)} />{/if}
      {:else}
        <button
          disabled={!view.token || (!view.hidden && !view.shown)}
          onclick={() => {
            close();
            toggle();
          }}
        >
          {t(view.shown ? 'ruleHide' : 'ruleShow')}
        </button>
      {/if}
    </div>
  {/if}
  <dialog bind:this={info} aria-label={t('postInformation')}>
    {#if detail}
      <strong>{terms.length ? t('imageSearch') : t('postInformation')}</strong>
      {#if terms.length}
        {#each terms as term}<button
            onclick={() => {
              close();
              search(term);
            }}
          >
            {term}
          </button>{/each}
      {:else}
        <p>{sites[detail.post.site]} · #{detail.post.number} · {detail.rating}</p>
        {#if detail.media?.width && detail.media.height}<p>
            {detail.media.width} × {detail.media.height}
            {detail.media.format ?? ''}
          </p>{/if}
        <p style="overflow-wrap:anywhere">{detail.tags.map((t) => t.name).join(' ')}</p>
        {#if detail.has_original}<button
            onclick={() => {
              const key = detail!.selection;
              close();
              void open(key, false, true);
            }}
          >
            {t('loadOriginal')} <kbd>O</kbd>
          </button>{/if}
      {/if}
      <button onclick={close}>{t('ruleClose')}</button>
    {/if}
  </dialog>
  <dialog bind:this={dialog} aria-label={t('ruleWhy')} onclose={close}>
    <strong>{t('ruleWhy')}</strong>
    {#each reasons as rule}
      <button onclick={() => locate(rule.id)}>
        <small>{rule.scope ? sites[rule.scope] : t('ruleGlobal')}</small>{rule.text}
      </button>
    {/each}
    <button
      onclick={() => {
        close();
        origin?.focus();
      }}
    >
      {t('ruleClose')}
    </button>
  </dialog>
</div>

<style>
  .noCount {
    display: contents;
  }
  .hidden-count[hidden] {
    display: none;
  }
  button {
    color: inherit;
    background: transparent;
    display: flex;
    align-items: center;
    gap: 0.35rem;
    font: inherit;
    border: 0;
    border-radius: var(--radius-sm);
    padding: 0.4rem 0.55rem;
    min-height: var(--control-height);
    text-align: left;
  }
  button:hover,
  button[aria-expanded='true'] {
    background: var(--surface-active);
  }
  button:disabled,
  small {
    color: var(--muted);
  }
  svg {
    width: var(--icon-size);
    height: var(--icon-size);
  }
  .choices,
  dialog {
    background: var(--surface);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 0.3rem;
  }
  .choices {
    display: grid;
    max-height: 90vh;
    overflow: auto;
    position: fixed;
    z-index: 20;
  }
  dialog {
    padding: 1rem;
    width: min(28rem, 90vw);
    max-height: 85vh;
  }
  dialog button {
    width: 100%;
    margin-top: 0.5rem;
    overflow-wrap: anywhere;
    flex-wrap: wrap;
  }
  small {
    width: 100%;
  }
</style>
