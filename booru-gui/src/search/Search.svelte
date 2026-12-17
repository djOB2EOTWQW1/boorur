<script lang="ts">
  import { onMount } from 'svelte';
  import { connect, type Client } from '../bridge/client';
  import type { Ratings, Site, Suggestions } from '../bridge/types';
  import { fullscreen } from '../actions/registry';
  import { en } from '../text/en';
  import { bridgeErrors } from '../text/bridge';
  import { describe, labels, sites, text } from '../text/search';
  import { Feed, initial, type Snapshot } from './feed';
  import { available, selected, toggle } from './tags';
  import TagField from './TagField.svelte';
  import Gallery from '../gallery/Gallery.svelte';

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
          if (event.kind === 'reset') {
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
    } finally {
      busy = false;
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

<main class="search">
  <aside>
    <h1>
      <svg viewBox="0 0 44 44" aria-hidden="true">
        <path fill="currentColor" d="M0 0h18v18H0zM26 0h18v18H26zM0 26h18v18H0z" />
        <circle cx="35" cy="35" r="9" fill="var(--text)" />
      </svg>
      {en.title}
    </h1>
    <div class="site">
      <label for="site">{text.site}</label>
      <select
        id="site"
        value={site}
        disabled={busy || !!error}
        onchange={(event) => configure(event.currentTarget.value as Site)}
      >
        {#each Object.entries(sites) as [key, label]}<option value={key}>{label}</option>{/each}
      </select>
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
            checked={selected(policy).includes(rating)}
            onchange={() => configure(site, toggle(policy, rating))}
          />
          {labels[rating]}
        </label>
      {/each}
    </fieldset>
    <footer>
      <div>
        {text.count(view.posts.length)}
        {#if view.skipped}
          · {text.skipped(view.skipped)}{/if}
      </div>
      {#if cacheWarning}<div>{text.cache}</div>{/if}
      <div><kbd>{fullscreen.defaultBinding}</kbd> {text.fullscreen}</div>
    </footer>
  </aside>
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
          empty={choices.some((r) => selected(policy).includes(r)) ? text.empty : text.none}
        />
      {/key}
    {:else}<div class="notice">{text.loading}</div>{/if}
  </section>
</main>

<style>
  .search {
    height: 100vh;
    display: grid;
    grid-template-columns: clamp(218px, 22vw, 276px) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: 24px;
    padding: 24px 20px;
    overflow: auto;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }
  h1 {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 23px;
    margin: 0;
    font-weight: 650;
    letter-spacing: -0.6px;
  }
  svg {
    width: 26px;
    color: var(--accent);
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
  .search :global(button) {
    color: var(--text);
    background: var(--canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    font: inherit;
    padding: 8px 10px;
    min-height: 38px;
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
  select,
  input {
    cursor: pointer;
  }
  .search :global(button:hover:not(:disabled)) {
    border-color: var(--accent);
  }
  .search :global(:disabled) {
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
    margin-top: auto;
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
    padding: 16px 0 0 16px;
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
