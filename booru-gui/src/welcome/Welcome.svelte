<script lang="ts">
  import { t } from '../text/catalog';
  import { languageNames } from '../text/locale.svelte';
  import { tick, untrack } from 'svelte';
  import { BridgeFailure } from '../bridge/client';
  import type { Appearance } from '../app/appearance';
  import logo from '../assets/boorur-logo.svg?no-inline';
  import type {
    FolderChoice,
    HistoryPolicy,
    InterfaceScale,
    Language,
    PreferenceEdit,
    Preferences,
    Rating,
    Ratings,
    Site,
    Theme,
  } from '../bridge/types';
  import { interfaceScales, historyPrunes } from '../settings/preferences';
  import { describe, labels, sites } from '../text/search';
  import { historyNames, settingsText as text, themeNames } from '../text/settings';

  interface Props {
    preferences: Preferences;
    save: (revision: string, edit: PreferenceEdit) => Promise<void>;
    pickFolder: () => Promise<FolderChoice | null>;
    cancel?: () => void;
    preview?: (value: Appearance) => void;
    previewLanguage: (value: Language) => void;
  }
  let { preferences, save, pickFolder, cancel, preview, previewLanguage }: Props = $props();

  function draft(base: Preferences) {
    return {
      language: base.language,
      site: base.default_site,
      theme: base.theme,
      scale: base.interface_scale,
      history: base.history,
      ratings: undefined as Ratings | undefined,
    };
  }
  // The host can reload the committed snapshot after a conflict. The open form
  // keeps its input so the user can review it against that newer revision.
  let baseline = untrack(() => preferences);
  let values = $state(draft(untrack(() => preferences)));
  let folder = $state.raw<FolderChoice>();
  let custom = $state(false);
  let busy = $state(false);
  let error = $state('');
  const sitePolicy = $derived(preferences.sites[values.site]);
  const selected = $derived(
    values.ratings === undefined || values.ratings === 'default'
      ? sitePolicy.effective
      : values.ratings,
  );
  const ratingText = $derived(
    selected.length ? selected.map((rating) => labels[rating]).join(', ') : text.noRatings,
  );

  function toggle(rating: Rating) {
    values.ratings = selected.includes(rating)
      ? selected.filter((item) => item !== rating)
      : [...selected, rating];
  }

  function showPreview() {
    preview?.({
      theme: values.theme,
      scale: values.scale / 100,
      motion: preferences.color_transitions,
    });
  }

  async function browse() {
    busy = true;
    error = '';
    try {
      const chosen = await pickFolder();
      if (chosen) folder = chosen;
    } catch (reason) {
      error = describe(reason);
    } finally {
      busy = false;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    const history = values.history === baseline.history ? undefined : values.history;
    const confirmPrune = history !== undefined && historyPrunes(preferences.history, history);
    if (confirmPrune && !window.confirm(text.confirmHistory)) return;
    busy = true;
    error = '';
    try {
      await save(baseline.revision, {
        kind: 'welcome',
        language: values.language === baseline.language ? undefined : values.language,
        site: values.site,
        theme: values.theme === baseline.theme ? undefined : values.theme,
        interface_scale: values.scale === baseline.interface_scale ? undefined : values.scale,
        history,
        confirm_prune: confirmPrune,
        ratings: values.ratings,
        folder_token: folder?.token,
      });
    } catch (reason) {
      if (reason instanceof BridgeFailure && reason.detail.code === 'stale') {
        await tick();
        const current = preferences;
        if (values.site === baseline.default_site && values.ratings === undefined)
          values.site = current.default_site;
        if (values.language === baseline.language) values.language = current.language;
        previewLanguage(values.language);
        if (values.theme === baseline.theme) values.theme = current.theme;
        if (values.scale === baseline.interface_scale) values.scale = current.interface_scale;
        if (values.history === baseline.history) values.history = current.history;
        baseline = current;
        showPreview();
      }
      error = describe(reason);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key === 'Escape' && cancel && !busy) {
      event.preventDefault();
      cancel();
    }
  }}
/>

<main class="welcome" aria-labelledby="welcome-title">
  <div class="pair">
    <div class="brand">
      <img src={logo} alt="" width="176" height="176" />
      <strong>boorur</strong>
    </div>
    <form onsubmit={submit} aria-busy={busy}>
      <h1 id="welcome-title">{text.welcome}</h1>
      <fieldset disabled={busy}>
        <label class="row">
          <span>{text.language}</span>
          <select
            value={values.language}
            onchange={(e) => {
              values.language = e.currentTarget.value as Language;
              previewLanguage(values.language);
            }}
          >
            {#each Object.entries(languageNames) as [id, name] (id)}
              <option value={id} lang={id}>{name}</option>
            {/each}
          </select>
        </label>
        <label class="row">
          <span>{text.defaultSite}</span>
          <select
            value={values.site}
            onchange={(e) => {
              values.site = e.currentTarget.value as Site;
              values.ratings = undefined;
            }}
          >
            {#each Object.entries(sites) as [id, name] (id)}<option value={id}>
                {name}
              </option>{/each}
          </select>
        </label>
        {#if !custom}<p class="ratings-summary">{text.ratings} · {ratingText}</p>{/if}
        <button
          class="customize"
          type="button"
          aria-expanded={custom}
          aria-controls="welcome-customize"
          onclick={() => (custom = !custom)}
        >
          {text.customize}<span aria-hidden="true">{custom ? '−' : '+'}</span>
        </button>
        <div id="welcome-customize" hidden={!custom}>
          <label class="row">
            <span>{text.theme}</span>
            <select
              value={values.theme}
              onchange={(e) => {
                values.theme = e.currentTarget.value as Theme;
                showPreview();
              }}
            >
              {#each Object.entries(themeNames) as [theme, name] (theme)}<option
                  value={theme as Theme}
                >
                  {name}
                </option>{/each}
            </select>
          </label>
          <label class="row">
            <span>{text.scale}</span>
            <select
              value={String(values.scale)}
              onchange={(e) => {
                values.scale = Number(e.currentTarget.value) as InterfaceScale;
                showPreview();
              }}
            >
              {#each interfaceScales as scale (scale)}<option value={String(scale)}>
                  {scale}%
                </option>{/each}
            </select>
          </label>
          <fieldset class="ratings">
            <legend>{text.ratings}</legend>
            {#each sitePolicy.supported as rating (rating)}
              <label>
                <input
                  type="checkbox"
                  checked={selected.includes(rating)}
                  onchange={() => toggle(rating)}
                />
                {labels[rating]}
              </label>
            {/each}
          </fieldset>
          <div class="row">
            <span>
              {text.folder}<small>
                {folder?.path ?? preferences.download_folder ?? t('bridge.directory_required')}
              </small>
            </span>
            <button type="button" onclick={browse}>{text.browse}</button>
          </div>
          <label class="row">
            <span>{text.history}</span><select bind:value={values.history}>
              {#each Object.entries(historyNames) as [policy, name] (policy)}<option
                  value={policy as HistoryPolicy}
                >
                  {name}
                </option>{/each}
            </select>
          </label>
        </div>
      </fieldset>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="actions">
        {#if cancel}<button type="button" onclick={cancel} disabled={busy}>
            {text.cancel}
          </button>{/if}
        <button class="primary" type="submit" disabled={busy}>
          {text.getStarted} <span aria-hidden="true">→</span>
        </button>
      </div>
    </form>
  </div>
</main>

<style>
  .welcome {
    height: 100dvh;
    overflow: auto;
    display: flex;
    padding: var(--space-6);
  }
  .pair {
    display: grid;
    grid-template-columns: minmax(7rem, 0.6fr) minmax(0, 1fr);
    gap: clamp(1rem, 7vw, 5rem);
    width: min(100%, 55rem);
    align-items: center;
    margin: auto;
  }
  .brand {
    display: grid;
    justify-items: center;
    gap: var(--space-2);
  }
  .brand img {
    width: min(100%, 11rem);
    height: auto;
  }
  .brand strong {
    font-size: 2rem;
  }
  form,
  fieldset {
    min-width: 0;
  }
  h1 {
    margin: 0 0 var(--space-4);
    font-size: 1.65rem;
  }
  fieldset {
    margin: 0;
    border: 0;
    padding: 0;
  }
  .row,
  .customize {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-2);
    min-height: 2.45rem;
    border-bottom: 1px solid var(--border);
  }
  .row > span {
    min-width: 0;
  }
  .ratings-summary {
    color: var(--muted);
    margin: var(--space-2) 0;
  }
  small {
    display: block;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .customize {
    width: 100%;
    margin-top: var(--space-2);
    text-align: left;
  }
  .ratings {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    padding: var(--space-2) 0;
  }
  .actions {
    display: flex;
    justify-content: end;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }
  button,
  select {
    background: var(--surface-active);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    min-height: 2rem;
    padding: 0 var(--space-2);
    font: inherit;
  }
  .primary {
    background: var(--accent);
    color: var(--canvas);
    font-weight: 600;
  }
  .error {
    color: var(--error);
  }
</style>
