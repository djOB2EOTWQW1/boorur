<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { BridgeFailure, connect, type Client } from '../bridge/client';
  import type { Ratings, Site, Suggestions, Job, SearchPost } from '../bridge/types';
  import { actionLabel, bindingLabel, fullscreen } from '../actions/registry';
  import { isEditing, resolveKey, SoloAlt } from '../actions/keyboard';
  import logo from '../assets/boorur-logo.svg?no-inline';
  import { en } from '../text/en';
  import { bridgeErrors } from '../text/bridge';
  import { describe, labels, sites, text } from '../text/search';
  import { Feed, initial, type Snapshot } from './feed';
  import { available, selected as selectedRatings, toggle } from './tags';
  import TagField from './TagField.svelte';
  import Gallery from '../gallery/Gallery.svelte';

  import { labels as dl } from '../text/downloads';
  import { active } from '../downloads/jobs';
  import Downloads from '../downloads/Downloads.svelte';
  import PostPanel from '../post/PostPanel.svelte';

  let jobs = $state.raw<Job[]>([]);
  let selected = $state.raw<SearchPost>();
  let sample = $state<string | null>();
  let downloads = $state(false);
  let preferred = $state(380);
  let space = $state(0);
  let account: HTMLDialogElement;
  let accountError = $state('');
  let saving = $state(false);
  let userId = $state('');
  let apiKey = $state('');
  let quit: HTMLDialogElement;
  let quitError = $state('');
  let quitting = $state(false);
  let nav: HTMLButtonElement;
  const alt = new SoloAlt();
  let menu = $state(false);
  let menuDownloads = $state<HTMLButtonElement>();
  let previousFocus: HTMLElement | null = null;
  const count = $derived(jobs.filter(active).length);

  function choose(index?: number) {
    const target = index === undefined ? undefined : view.posts[index];
    if (target?.selection !== selected?.selection) sample = undefined;
    selected = target;
  }

  function showQueue(show: boolean) {
    downloads = show;
    sample = undefined;
    if (!show) void tick().then(() => nav.focus());
  }
  function keydown(event: KeyboardEvent) {
    alt.keydown(event);
    if (account?.open || quit?.open) return;
    if (resolveKey(event, isEditing(event.target), menu ? 'menu' : 'panel') !== 'panel.dismiss')
      return;
    if (!downloads && !selected) return;
    event.preventDefault();
    if (downloads) showQueue(false);
    else choose();
  }

  async function keyup(event: KeyboardEvent) {
    if (
      alt.keyup(event, isEditing(event.target), downloads || account?.open || quit?.open) !==
      'menu.toggle'
    )
      return;
    event.preventDefault();
    if (menu) {
      menu = false;
      previousFocus?.focus();
    } else {
      previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      menu = true;
      await tick();
      menuDownloads?.focus();
    }
  }
  async function stop() {
    quitting = true;
    try {
      await api?.cancelAndQuit();
    } catch (e) {
      quitting = false;
      quitError = describe(e);
    }
  }

  let api = $state.raw<Client>();
  let feed = $state.raw<Feed>();
  let view = $state.raw<Snapshot>(initial);
  let messages = $state.raw(new Map<string, string>());
  let cacheWarning = $state(false);
  let site = $state<Site>('yande.re');
  let policy = $state.raw<Ratings>('default');
  let suggestions = $state.raw<Suggestions>();
  let busy = $state(true);
  let error = $state('');
  let tags: string[] = [];
  let disposed = false;
  let retry = $state<() => void>(() => {});
  const choices = $derived(available(site));

  function search(query: string[]) {
    choose();
    tags = query;
    messages = new Map();
    cacheWarning = false;
    void api?.visible([]).catch(() => {});
    void feed?.start(tags);
  }

  async function configure(target: Site, ratings?: Ratings) {
    busy = true;
    error = '';
    retry = () => configure(target, ratings);
    try {
      if (!api) {
        const client = await connect((event) => {
          if (disposed) return;
          if (event.kind === 'queue') jobs = event.jobs;
          else if (event.kind === 'sample') {
            if (!downloads && event.selection === selected?.selection) sample = event.uri;
          } else if (event.kind === 'confirm_quit') {
            if (!quit.open) quit.showModal();
          } else if (event.kind === 'reset') {
            if (event.ratings !== undefined) policy = event.ratings;
            choose();
            feed?.reset();
            suggestions = undefined;
            messages = new Map();
            cacheWarning = false;
          } else if (event.kind === 'suggestions') suggestions = event.state;
          else if (event.kind === 'thumbnails') {
            const failures = new Map<string, string>();
            for (const card of event.cards) {
              if (card.state.status === 'failed')
                failures.set(card.selection, bridgeErrors[card.state.error.code]);
            }
            messages = failures;
            cacheWarning = event.cards.some((card) => card.cache_errors.length > 0);
          }
        });
        if (disposed) {
          await client.disconnect();
          return;
        }
        api = client;
        feed = new Feed(client, (s) => (view = s));
      }
      policy = await (ratings === undefined ? api.open(target) : api.setRatings(ratings));
      if (disposed) return;
      site = target;
      search(tags);
    } catch (e) {
      error = describe(e);
      if (target === 'gelbooru' && ratings === undefined) {
        site = target;
        if (e instanceof BridgeFailure && e.detail.code === 'credentials_required')
          account.showModal();
      }
    } finally {
      busy = false;
    }
  }

  async function saveAccount(event: SubmitEvent) {
    event.preventDefault();
    if (!api || saving) return;
    saving = true;
    accountError = '';
    try {
      await api.saveGelbooru(userId.trim(), apiKey.trim());
      account.close();
      await configure('gelbooru');
    } catch (e) {
      accountError = describe(e);
    } finally {
      saving = false;
    }
  }

  function suggest(prefix: string) {
    suggestions = undefined;
    void api?.suggest(prefix).catch(() => {});
  }

  onMount(() => {
    void configure(site);
    return () => {
      disposed = true;
      void api?.disconnect().catch(() => {});
    };
  });
</script>

<svelte:window
  onkeydown={keydown}
  onkeyup={keyup}
  onblur={() => alt.cancel()}
  onpointerdown={() => alt.cancel()}
/>
{#if menu && !downloads}
  <nav aria-label={text.commands}>
    <button
      bind:this={menuDownloads}
      disabled={!api}
      onclick={() => {
        menu = false;
        showQueue(true);
      }}
    >
      {dl.downloads}
    </button>
  </nav>
{/if}
<main class="search" class:covered={downloads} inert={downloads}>
  <aside>
    <h1>
      <img class="brand" src={logo} alt="" />
      {en.title}
    </h1>
    <div class="site">
      <label for="site">{text.site}</label>
      <select
        id="site"
        value={site}
        disabled={busy || !api}
        onchange={(event) => configure(event.currentTarget.value as Site)}
      >
        {#each Object.entries(sites) as [key, label]}<option value={key}>{label}</option>{/each}
      </select>
      {#if site === 'gelbooru'}
        <button disabled={busy} onclick={() => account.showModal()}>{text.account}</button>
      {/if}
    </div>
    <TagField disabled={busy || !!error} {suggestions} {suggest} submit={search} />
    <fieldset disabled={busy || !!error}>
      <legend>{text.ratings}</legend>
      <button
        class="reset"
        disabled={policy === 'default'}
        onclick={() => configure(site, 'default')}
      >
        {text.defaults}
      </button>
      {#each choices as rating (rating)}
        <label class="rating">
          <input
            type="checkbox"
            checked={selectedRatings(policy).includes(rating)}
            onchange={() => configure(site, toggle(policy, rating))}
          />
          {labels[rating]}
        </label>
      {/each}
    </fieldset>
    <button
      class="download-nav"
      data-downloads
      bind:this={nav}
      disabled={!api}
      onclick={() => showQueue(true)}
    >
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        aria-hidden="true"
      >
        <path d="M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5" />
      </svg>
      {dl.downloads}
      {#if count}<span>{count}</span>{/if}
    </button>
    <footer>
      <div>
        {text.count(view.posts.length)}
        {#if view.skipped}
          · {text.skipped(view.skipped)}{/if}
      </div>
      {#if cacheWarning}<div>{text.cache}</div>{/if}
      <div><kbd>{bindingLabel(fullscreen)}</kbd> {actionLabel(fullscreen)}</div>
    </footer>
  </aside>
  <div class="workspace" bind:clientWidth={space}>
    <section>
      {#if error}
        <div class="notice" role="alert">{error}<button onclick={retry}>{text.retry}</button></div>
      {:else if api && feed}
        {#key view.generation}
          <Gallery
            {api}
            {feed}
            {view}
            {messages}
            focus={selected?.selection}
            {choose}
            paused={downloads}
            empty={choices.some((r) => selectedRatings(policy).includes(r))
              ? text.empty
              : text.none}
          />
        {/key}
      {:else}<div class="notice">{text.loading}</div>{/if}
    </section>
    {#if api && selected}
      <PostPanel
        {api}
        post={selected}
        {jobs}
        {space}
        bind:preferred
        message={messages.get(selected.selection)}
        sample={downloads ? undefined : sample}
        close={() => choose()}
      />
    {/if}
  </div>
</main>
{#if downloads && api}
  <Downloads {api} {jobs} back={() => showQueue(false)} />
{/if}
<dialog
  bind:this={account}
  aria-labelledby="account-title"
  oncancel={(event) => {
    if (saving) event.preventDefault();
  }}
  onclose={() => {
    userId = '';
    apiKey = '';
    accountError = '';
  }}
>
  <form onsubmit={saveAccount} autocomplete="off">
    <h2 id="account-title">{text.account}</h2>
    <p>{text.accountHint}</p>
    <label>
      {text.userId}<input
        type="text"
        inputmode="numeric"
        pattern="[0-9]+"
        required
        bind:value={userId}
        disabled={saving}
      />
    </label>
    <label>
      {text.apiKey}<input
        type="password"
        autocomplete="new-password"
        required
        bind:value={apiKey}
        disabled={saving}
      />
    </label>
    {#if accountError}<div role="alert">{accountError}</div>{/if}
    <div class="account-actions">
      <button type="button" disabled={saving} onclick={() => account.close()}>{text.cancel}</button>
      <button type="submit" disabled={saving || !userId.trim() || !apiKey.trim()}>
        {saving ? text.verifying : text.saveAccount}
      </button>
    </div>
  </form>
</dialog>
<dialog
  bind:this={quit}
  onclose={() => {
    if (!quitting)
      void api?.keepRunning().catch((e) => {
        error = describe(e);
      });
  }}
  aria-labelledby="confirm"
  oncancel={(e) => {
    if (quitting) e.preventDefault();
  }}
>
  <h2 id="confirm">{dl.confirm}</h2>
  <p>{dl.prompt}</p>
  <button disabled={quitting} onclick={() => quit.close()}>{dl.keep}</button>
  <button disabled={quitting} onclick={stop}>{quitting ? dl.finishing : dl.quit}</button>
  {#if quitError}<div role="alert">{quitError}</div>{/if}
</dialog>

<style>
  nav {
    position: fixed;
    top: 0;
    inset-inline: 0;
    z-index: 4;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
    padding: var(--space-1);
  }
  nav button {
    background: var(--surface);
    color: var(--text);
    font: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: var(--space-1) var(--space-3);
  }

  .covered {
    visibility: hidden;
  }
  .workspace {
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: minmax(0, 1fr);
  }
  .search .download-nav {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 10px;
    font-weight: 600;
    background: var(--surface-active);
  }
  .download-nav svg {
    width: var(--icon-size);
  }
  .download-nav span {
    margin-left: auto;
    color: var(--accent);
  }
  dialog {
    max-width: 430px;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--text);
    background: var(--surface);
    padding: 24px;
  }
  form,
  form label {
    display: grid;
    gap: 12px;
  }
  form label {
    gap: 6px;
    font-weight: 600;
  }
  form p {
    margin: 0;
    color: var(--muted);
    line-height: var(--leading);
  }
  form input {
    min-width: 0;
    background: var(--canvas);
    color: var(--text);
    font: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 9px;
    cursor: text;
  }
  form [role='alert'] {
    color: var(--error);
  }
  .account-actions {
    display: flex;
    gap: 8px;
    justify-content: flex-end;
    margin-top: 6px;
  }
  .account-actions button[type='submit'] {
    color: var(--accent);
  }
  dialog h2 {
    margin: 0;
  }
  dialog::backdrop {
    background: #0009;
  }
  .search {
    height: 100vh;
    display: grid;
    grid-template-columns: clamp(218px, 22vw, 276px) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    padding: var(--space-6) 1.25rem;
    overflow: auto;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }
  h1 {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 1.4375rem;
    margin: 0;
    font-weight: 650;
    letter-spacing: -0.6px;
  }
  .brand {
    width: var(--control-height);
    height: var(--control-height);
  }
  .site {
    display: grid;
    gap: 8px;
  }
  .search :global(label),
  legend {
    font-weight: 600;
  }
  .search :global(input[type='text']),
  select,
  .search :global(button),
  dialog button,
  :global(.downloads button) {
    color: var(--text);
    background: var(--canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    font: inherit;
    padding: var(--space-1) var(--space-2);
    min-height: var(--control-height);
  }
  .search :global(input[type='text']) {
    min-height: var(--search-height);
  }
  .search :global(input[type='text']),
  select {
    width: 100%;
    min-width: 0;
  }
  .search :global(input::placeholder) {
    color: var(--muted);
  }
  .search :global(button),
  dialog button,
  :global(.downloads button),
  select,
  input {
    cursor: pointer;
  }
  .search :global(button:hover:not(:disabled)),
  dialog button:hover,
  :global(.downloads button:hover:not(:disabled)) {
    border-color: var(--accent);
  }
  .search :global(:disabled),
  dialog button:disabled,
  :global(.downloads button:disabled) {
    opacity: 0.6;
    cursor: default;
  }
  fieldset {
    margin: 0;
    padding: 0;
    position: relative;
    border: 0;
    display: grid;
    gap: 10px;
  }
  legend {
    padding: 0 0 12px;
  }
  .search .reset {
    position: absolute;
    right: 0;
    top: -34px;
    background: none;
    border: none;
    padding: 0;
    min-height: 20px;
    font-size: var(--text-sm);
    color: var(--accent);
  }
  .search .rating {
    display: flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
    font-weight: 400;
  }
  input[type='checkbox'] {
    accent-color: var(--accent);
    margin: 0;
    width: 16px;
    height: 16px;
  }
  footer {
    border-top: 1px solid var(--border);
    padding-top: 16px;
    display: grid;
    gap: 10px;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  kbd {
    font: inherit;
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 2px 5px;
    margin-right: 4px;
  }
  section {
    min-height: 0;
    padding: 16px 16px 0;
  }
  .notice {
    height: 100%;
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: center;
  }
  @media (max-height: 650px) {
    aside {
      gap: 16px;
      padding: 14px 16px;
    }
    fieldset {
      gap: 6px;
    }
    footer {
      gap: 4px;
      padding-top: 8px;
    }
  }
</style>
