<script lang="ts">
  import Lock from '../tabs/Lock.svelte';
  import { onDestroy, tick, untrack } from 'svelte';
  import { resolveKey } from '../actions/keyboard';
  import type { Suggestions } from '../bridge/types';
  import { text } from '../text/search';
  import { en } from '../text/en';
  import { bridgeErrors } from '../text/bridge';
  import { t } from '../text/catalog';
  import type { Client } from '../bridge/client';
  import { SearchChoices } from './search-choices.svelte';
  import { token, syntax, complete, splitTags } from './tags';

  let {
    choices,
    choicesRevision,
    locked = false,
    value = $bindable(''),
    disabled,
    suggestions,
    suggest,
    submit,
  }: {
    choices: Client['searchChoices'];
    choicesRevision: number;
    locked?: boolean;
    value?: string;
    disabled: boolean;
    suggestions?: Suggestions;
    suggest: (prefix: string) => void;
    submit: (tags: string[]) => void;
  } = $props();
  let input: HTMLInputElement;

  let active = $state(-1);
  let prefix = $state('');
  const searchChoices = new SearchChoices();
  let local = $derived(searchChoices.data);
  let issue = $derived(searchChoices.failed);
  let retryOnClick = false;
  let scroll = $state(0);
  let items = $derived(
    prefix && suggestions?.status === 'ready'
      ? suggestions.items
      : !value && local
        ? [
            ...local.favorites.map((name) => ({ name, post_count: null, category: null })),
            ...local.recent.map((tags) => ({
              name: tags.join(' '),
              post_count: null,
              category: null,
            })),
          ]
        : [],
  );
  $effect.pre(() => {
    choicesRevision;
    untrack(clearLocal);
  });
  $effect.pre(() => {
    if (value || disabled) untrack(clearLocal);
  });
  onDestroy(() => searchChoices.clear());

  function load() {
    const revision = choicesRevision;
    void searchChoices.open(
      choices,
      () =>
        revision === choicesRevision &&
        !disabled &&
        !input.value &&
        document.activeElement === input,
    );
  }
  function sync(openEmpty = false) {
    if (!input.value) {
      if (prefix) dismiss();
      if (openEmpty) load();
      return;
    }
    clearLocal();
    if (input.selectionStart !== input.selectionEnd) {
      dismiss();
      return;
    }
    const next = token(input.value, input.selectionStart ?? 0).prefix;
    if (next === prefix) return;
    prefix = next;
    active = -1;
    suggest(next);
  }
  function clearLocal() {
    searchChoices.clear();
    retryOnClick = false;
    if (!prefix) active = -1;
  }
  function dismiss() {
    clearLocal();
    if (prefix) suggest('');
    prefix = '';
    active = -1;
  }
  function search() {
    dismiss();
    submit(splitTags(value));
  }
  async function accept(index: number) {
    const item = items[index];
    if (!item) return;
    if (!value && local) {
      value = item.name + ' ';
      dismiss();
      await tick();
      input.focus();
      input.setSelectionRange(value.length, value.length);
      return;
    }
    const result = complete(
      value,
      input.selectionStart ?? 0,
      item.name,
      prefix,
      input.selectionEnd ?? 0,
    );
    if (!result) {
      dismiss();
      return;
    }
    value = result.value;
    dismiss();
    await tick();
    input.focus();
    input.setSelectionRange(result.caret, result.caret);
  }
  function key(event: KeyboardEvent) {
    const action = resolveKey(
      event,
      true,
      'tags',
      (id) =>
        id.startsWith('tags.') &&
        (id === 'tags.submit' ||
          (id === 'tags.dismiss' ? !!prefix || searchChoices.opened : items.length > 0)),
    );
    if (!action) return;
    if (action === 'tags.submit') {
      event.preventDefault();
      if (active >= 0 && items[active]) void accept(active);
      else search();
      return;
    }
    if (action === 'tags.dismiss') {
      event.preventDefault();
      dismiss();
      return;
    }
    event.preventDefault();
    if (action === 'tags.accept') void accept(Math.max(0, active));
    else {
      const next = action === 'tags.next';
      active =
        active < 0
          ? next
            ? 0
            : items.length - 1
          : (active + (next ? 1 : -1) + items.length) % items.length;
      void tick().then(() =>
        document.getElementById('tag-' + active)?.scrollIntoView({ block: 'nearest' }),
      );
    }
  }
</script>

<div class="field">
  <div class="entry">
    {#if locked}<span class="lock"><Lock /></span>{/if}
    <input
      id="query"
      aria-label={text.tags}
      type="text"
      bind:this={input}
      bind:value
      {disabled}
      autocomplete="off"
      spellcheck="false"
      placeholder={text.placeholder}
      role="combobox"
      aria-controls="suggestions"
      aria-expanded={items.length > 0}
      aria-autocomplete="list"
      aria-activedescendant={active >= 0 ? 'tag-' + active : undefined}
      onfocus={load}
      onscroll={() => (scroll = input.scrollLeft)}
      oninput={() => {
        if (!input.value) clearLocal();
        sync(true);
      }}
      onpointerdown={(event) => {
        // A click can retry an error that was already present when the gesture started.
        retryOnClick = event.button === 0 && issue;
      }}
      onclick={(event) => {
        if (issue && (retryOnClick || event.detail === 0)) clearLocal();
        retryOnClick = false;
        sync(true);
      }}
      onselect={() => sync()}
      onkeyup={(event) => {
        if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) sync();
      }}
      onkeydown={key}
      onblur={dismiss}
    />
    <div aria-hidden="true" class="paint" class:privateField={locked}>
      <div style:transform={'translateX(' + -scroll + 'px)'}>
        {#each syntax(value) as part}<span class={part.kind}>{part.value}</span>{/each}
      </div>
    </div>
    {#if items.length}
      <div id="suggestions" role="listbox" aria-label={text.suggestions}>
        {#each items as item, index}
          {#if local && !value}{#if index === 0 && local.favorites.length}<h4>
                {t('favoriteTags')}
              </h4>{/if}{#if index === local.favorites.length}<h4>
                {t('recentSearches')}
              </h4>{/if}{/if}
          <button
            type="button"
            id={'tag-' + index}
            role="option"
            aria-selected={active === index}
            tabindex="-1"
            onmousedown={(e) => e.preventDefault()}
            onclick={() => accept(index)}
          >
            <span data-tag-category={item.category}>{item.name}</span>
            {#if item.post_count !== null}<small>{item.post_count}</small>{/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
  {#if issue}<small role="alert">{bridgeErrors.unavailable}</small>{/if}
  {#if prefix && suggestions?.status === 'failed'}
    <small role="alert">{bridgeErrors[suggestions.error.code]}</small>
  {/if}
  <button class="primary" {disabled} onclick={search}>
    <svg
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      aria-hidden="true"
    >
      <circle cx="10" cy="10" r="7" /><path d="m15 15 6 6" />
    </svg>
    {en.submit}
  </button>
</div>

<style>
  .entry #query {
    color: transparent;
    caret-color: var(--text);
  }
  .entry #query::selection {
    background: var(--surface-active);
  }
  .paint {
    position: absolute;
    inset: 1px calc(var(--space-2) + 1px);
    overflow: hidden;
    white-space: pre;
    display: flex;
    align-items: center;
    pointer-events: none;
  }
  .paint.privateField {
    left: calc(2.1rem + 1px);
  }
  .negative {
    color: var(--tag-artist);
  }
  .service {
    color: var(--accent);
  }
  .invalid {
    color: var(--error);
    text-decoration: underline wavy;
  }
  h4 {
    margin: 0;
    padding: 8px;
    color: var(--muted);
    font-size: var(--text-sm);
  }

  .lock {
    position: absolute;
    left: 0.55rem;
    top: 50%;
    transform: translateY(-50%);
    color: var(--accent);
    display: flex;
  }
  .entry .lock + input[type='text'] {
    padding-left: 2.1rem;
  }
  .field {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    position: relative;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .entry {
    position: relative;
  }
  [role='listbox'] {
    position: absolute;
    inset: calc(100% + 4px) 0 auto;
    z-index: 2;
    max-height: min(38vh, 320px);
    overflow: auto;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  button[role='option'] {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 8px;
    gap: 8px;
    justify-content: space-between;
    border: 0;
    text-align: left;
    border-radius: 0;
    background: var(--surface);
  }
  button[aria-selected='true'],
  button[role='option']:hover {
    background: var(--surface-active);
  }
  span {
    overflow-wrap: anywhere;
  }
  small {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  small[role='alert'] {
    position: absolute;
    top: 100%;
    background: var(--surface);
    z-index: 4;
    color: var(--error);
  }
  .field .primary {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: var(--search-height);
    background: var(--accent);
    border-color: transparent;
    color: var(--canvas);
    font-weight: 600;
  }
  .field .primary:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent), white 12%);
  }
  .primary svg {
    width: var(--icon-size);
    height: var(--icon-size);
    flex: none;
  }
</style>
