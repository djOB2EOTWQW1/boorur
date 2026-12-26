<script lang="ts">
  import { tick } from 'svelte';
  import type { Client } from '../bridge/client';
  import { active, forPost, needsFolder, rendition, submit } from '../downloads/jobs';
  import type { Job, Preferences, RuleRow } from '../bridge/types';
  import { t } from '../text/catalog';
  import { sites, describe } from '../text/search';
  import type { Snapshot } from '../search/feed';
  let {
    api,
    view,
    report,
    jobs,
    preferences,
    toggle,
    bookmark,
    rules,
  }: {
    jobs: Job[];
    preferences: Preferences | undefined;
    api: Client;
    view: Snapshot;
    report: (message: string) => void;
    bookmark: (post: import('../bridge/types').SearchPost, create?: boolean) => void;
    rules: () => void;
    toggle: () => void;
  } = $props();
  let submenu = $state(false);
  function add(create = false) {
    const item = post;
    close();
    origin?.focus();
    if (item) bookmark(item, create);
  }
  let root: HTMLDivElement;
  let popup = $state<{ key: string; x: number; y: number }>();
  let choices = $state<HTMLDivElement>();
  const post = $derived(view.posts.find((p) => p.selection === popup?.key));
  const job = $derived(post && forPost(jobs, post.post));
  const unavailable = $derived(
    !post ||
      !rendition(post, preferences?.download_quality ?? 'original') ||
      !!(job && (active(job) || (job.saved_file && job.state.status !== 'succeeded'))),
  );
  async function run(action: 'post.download' | 'post.saveAs' | 'post.openPage') {
    if (!post) return;
    const choose = needsFolder(job, !!preferences?.system_folder);
    const key = post.selection;
    close();
    origin?.focus();
    report('');
    try {
      if (action === 'post.openPage') await api.openPost(key);
      else await submit(api, key, action === 'post.saveAs' ? 'once' : choose ? 'choose' : 'normal');
    } catch (e) {
      if (view.posts.some((p) => p.selection === key)) report(describe(e));
    }
  }
  let dialog: HTMLDialogElement;
  let reasons = $state.raw<RuleRow[]>([]);
  let origin: HTMLElement | null = null;
  export function close() {
    submenu = false;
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
  function dismiss(event: KeyboardEvent) {
    if (popup && event.key === 'Escape') {
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
      origin?.focus();
    }
  }
  $effect(() => {
    view.generation;
    close();
  });
</script>

<svelte:window
  onpointerdown={(e) => {
    if (!root.contains(e.target as Node)) close();
  }}
  onkeydown={dismiss}
/>
<div class="blacklist" bind:this={root}>
  <button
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
        <button disabled={unavailable} onclick={() => run('post.download')}>
          {t(
            needsFolder(job, !!preferences?.system_folder)
              ? 'downloads.choose'
              : 'downloads.download',
          )}
        </button>
        <button disabled={unavailable} onclick={() => run('post.saveAs')}>
          {t('downloads.saveAs')}
        </button>
        <button
          aria-expanded={submenu}
          onclick={async () => {
            submenu = !submenu;
            await tick();
            if (choices && popup)
              popup.y = Math.max(0, Math.min(popup.y, innerHeight - choices.offsetHeight - 12));
          }}
        >
          {t('bmAdd')} ›
        </button>
        {#if submenu}<button onclick={() => add()}>{t('bmChoose')} <kbd>B</kbd></button>
          <button onclick={() => add(true)}>{t('bmNew')}…</button>
          <button
            onclick={() => {
              close();
              rules();
            }}
          >
            {t('bmRules')}
          </button>{/if}
        {#if post?.returned}<button onclick={() => explain(popup!.key)}>{t('ruleWhy')}</button>{/if}
        <button onclick={() => run('post.openPage')}>{t('downloads.browser')}</button>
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
