<script lang="ts">
  import { setLanguage, languageNames } from '../text/locale.svelte';
  import type { Language } from '../bridge/types';
  import Storage from './storage/Storage.svelte';
  import { otherText as more, logText } from '../text/maintenance';
  import Logs from './logs/Logs.svelte';
  import Layout from './Layout.svelte';
  import Themes from './themes/Themes.svelte';
  import { base as baseSkin } from './themes/theme';
  import { selected } from '../settings/themes/theme';
  import { ui } from '../text/personalization';
  import { current, swapWheel, wheelMode } from './keybindings/profile';
  import Keybindings from './keybindings/Keybindings.svelte';
  import type { PanelPreviewQuality, Personalization } from '../bridge/types';
  function personalize(value: Personalization) {
    void edit({ kind: 'personalize', value });
  }
  function exchange(theme: boolean, out: boolean) {
    const v = structuredClone(custom!);
    const revision = preferences!.revision;
    void perform(async () => {
      const payload = theme
        ? (selected(preferences) ?? baseSkin(preferences!.theme))
        : v.profiles[v.active];
      const { text } = await api!.transfer(
        theme,
        out ? JSON.stringify({ kind: theme ? 'theme' : 'profile', version: 1, payload }) : null,
      );
      if (!text || out) return;
      const data = JSON.parse(text).payload;
      const items = theme ? v.themes : v.profiles;
      const base = data.name.slice(0, 16);
      let i = 1;
      while (items.some((item) => item.name === data.name)) data.name = base + ' ' + ++i;
      if (theme) v.selected = v.themes.push(data) - 1;
      else v.active = v.profiles.push(data) - 1;
      await save(revision, { kind: 'personalize', value: v });
    });
  }
  function swap(checked: boolean) {
    const v = structuredClone(custom!);
    const p = v.profiles[v.active]!;
    if (wheelMode(p.bindings) === null && !confirm(ui.replace)) return;
    p.bindings = swapWheel(p.bindings, checked);
    personalize(v);
  }
  import DownloadScheme from './DownloadScheme.svelte';
  import Editor from '../blacklist/Editor.svelte';
  import { t } from '../text/catalog';
  import { availabilityReason } from '../text/bridge';
  import { canToggleExternalPlayer } from '../video/state';
  let editor = $state<Editor>();
  let counts = $state(0);
  let target = $state.raw<{ id: string | null }>();
  async function locate() {
    try {
      const item = await api?.ruleTarget();
      if (item?.id) {
        query = '';
        chooseSection('blacklist');
        target = item;
      }
    } catch (e) {
      error = describe(e);
    }
  }
  import { onMount } from 'svelte';
  import { BridgeFailure, connectSettings } from '../bridge/client';
  import type {
    HistoryPolicy,
    InterfaceScale,
    PreferenceEdit,
    Preferences,
    Rating,
    Site,
    Startup,
    Theme,
  } from '../bridge/types';
  import { applyAppearance, type Appearance } from '../app/appearance';
  import { describe, labels, sites, text as searchText } from '../text/search';
  import {
    historyNames,
    sectionText,
    settingsText as text,
    startupNames,
    themeNames,
  } from '../text/settings';
  import {
    acceptPreferences,
    findSettings,
    historyPrunes,
    interfaceScales,
    sections,
    type Section,
  } from './preferences';
  import Welcome from '../welcome/Welcome.svelte';

  let api = $state.raw<Awaited<ReturnType<typeof connectSettings>>>();
  let preferences = $state.raw<Preferences>();

  let custom = $derived(preferences && current(preferences));
  let wheel = $derived(custom ? wheelMode(custom.profiles[custom.active]!.bindings) : false);
  let section = $state<Section>('general');
  let favoriteRevision = $state(0);
  let site = $state<Site>('yande.re');
  let query = $state('');
  let error = $state('');
  let notice = $state('');
  let busy = $state(false);
  let welcome = $state(false);
  let preview = $state<Appearance>();
  let languagePreview = $state<Language>();

  $effect(() => setLanguage(languagePreview ?? preferences?.language ?? 'en'));
  let userId = $state('');
  let key = $state('');
  let disposed = false;
  const matches = $derived(findSettings(query));
  const shown = $derived(matches.includes(section) ? section : matches[0]);
  const policy = $derived(preferences?.sites[site]);

  $effect(() =>
    applyAppearance(
      document.documentElement,
      preview ??
        (preferences && {
          skin: selected(preferences),
          theme: preferences.theme,
          scale: preferences.interface_scale / 100,
          motion: preferences.color_transitions,
        }),
    ),
  );

  function accept(incoming: Preferences) {
    preferences = acceptPreferences(preferences, incoming);
  }

  async function load() {
    error = '';
    try {
      if (!api) {
        const client = await connectSettings((event) => {
          if (!disposed && event.kind === 'locate_rule') void locate();
          if (!disposed && event.kind === 'rule_counts') counts++;
          if (!disposed && event.kind === 'preferences') accept(event.preferences);
          if (!disposed && event.kind === 'disconnected') {
            api = undefined;
            preferences = undefined;
            error = describe(new BridgeFailure({ code: 'stale' }));
          }
        });
        if (disposed) {
          await client.disconnect();
          return;
        }
        api = client;
      }
      const snapshot = await api.preferences();
      if (!preferences) site = snapshot.active_site ?? snapshot.default_site;
      accept(snapshot);
      await locate();
    } catch (reason) {
      error = describe(reason);
    }
  }

  onMount(() => {
    void load();
    return () => {
      disposed = true;
      void api?.disconnect().catch(() => {});
    };
  });

  async function save(revision: string, edit: PreferenceEdit) {
    if (!api) throw new BridgeFailure({ code: 'stale' });
    try {
      accept(await api.editPreferences(revision, edit));
    } catch (reason) {
      if (reason instanceof BridgeFailure && reason.detail.code === 'stale') {
        try {
          accept(await api.preferences());
        } catch {
          // The original error still identifies the unsuccessful edit.
        }
      }
      throw reason;
    }
  }

  async function perform(action: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    error = '';
    notice = '';
    try {
      await action();
    } catch (reason) {
      error = describe(reason);
    } finally {
      busy = false;
    }
  }

  function edit(change: PreferenceEdit) {
    if (preferences) return perform(() => save(preferences!.revision, change));
  }

  function setHistory(event: Event & { currentTarget: HTMLSelectElement }) {
    if (!preferences) return;
    const next = event.currentTarget.value as HistoryPolicy;
    const confirmPrune = historyPrunes(preferences.history, next);
    event.currentTarget.value = preferences.history;
    if (!confirmPrune || window.confirm(text.confirmHistory)) {
      void edit({ kind: 'history', policy: next, confirm_prune: confirmPrune });
    }
  }

  function toggleRating(rating: Rating) {
    if (!policy) return;
    const current = policy.effective;
    void edit({
      kind: 'ratings',
      site,
      ratings: current.includes(rating)
        ? current.filter((value) => value !== rating)
        : [...current, rating],
    });
  }

  function resetChoice(event: Event & { currentTarget: HTMLSelectElement }, value: string) {
    const chosen = event.currentTarget.value;
    event.currentTarget.value = value;
    return chosen;
  }

  function chooseSection(next: Section) {
    document.querySelector('main')?.scrollTo(0, 0);
    if (next !== section) {
      userId = '';
      key = '';
    }
    section = next;
  }

  async function escape(event: KeyboardEvent) {
    if (
      event.key !== 'Escape' ||
      event.defaultPrevented ||
      event.isComposing ||
      event.repeat ||
      welcome ||
      document.querySelector('dialog[open]')
    )
      return;
    event.preventDefault();
    if (!api || busy || editor?.canClose() === false) return;
    try {
      await api.closeSettings();
    } catch (reason) {
      error = describe(reason);
    }
  }

  function finishWelcome() {
    welcome = false;
    preview = undefined;
    languagePreview = undefined;
  }

  function account(event: SubmitEvent) {
    event.preventDefault();
    void perform(async () => {
      if (!api) return;
      const secret = key.trim();
      key = '';
      await api.saveGelbooru(userId.trim(), secret);
      userId = '';
      notice = text.accountSaved;
    });
  }
</script>

<svelte:window onkeydown={escape} />
<svelte:head><title>{text.title} — boorur</title></svelte:head>

{#if welcome && preferences && api}
  <Welcome
    {preferences}
    pickFolder={api.pickPreferenceFolder}
    cancel={finishWelcome}
    preview={(draft) => (preview = draft)}
    previewLanguage={(draft) => (languagePreview = draft)}
    save={async (revision, change) => {
      await save(revision, change);
      finishWelcome();
    }}
  />
{:else if preferences && api}
  <div class="settings">
    <aside aria-label={text.title}>
      <div class="filter">
        <input
          type="search"
          aria-label={text.search}
          placeholder={text.search}
          bind:value={query}
        />
      </div>
      <nav aria-label={text.title}>
        {#each sections as item, index (item)}
          {#if matches.includes(item)}
            <button
              type="button"
              class:current={shown === item}
              class:divider={index === 2 || item === 'storage' || item === 'logs'}
              aria-current={shown === item ? 'page' : undefined}
              onclick={() => chooseSection(item)}
            >
              <svg
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="1.5"
                aria-hidden="true"
              >
                {#if item === 'general'}<path d="M4 6h16M4 12h16M4 18h16M8 3v6m8 0v6m-6 0v6" />
                {:else if item === 'appearance'}<rect
                    x="3"
                    y="4"
                    width="18"
                    height="13"
                    rx="2"
                  /><path d="M8 21h8m-4-4v4M3 9h18" />
                {:else if item === 'search'}<circle cx="10" cy="10" r="6" /><path d="m15 15 6 6" />
                {:else if item === 'storage'}<path d="M3 16 6 4h12l3 12v4H3zM3 15h18M6 17h3" />
                {:else if item === 'about'}<circle cx="12" cy="12" r="9" /><path
                    d="M12 11v6M12 7v2"
                  />
                {:else if item === 'logs'}<path
                    d="M4 3h16v18H4zM7 8h10M7 12h10M7 16h6"
                  />{:else if item === 'blacklist'}<path
                    d="M3 3l18 18M9 5Q17 4 22 12l-3 4M5 7l-3 5q6 9 14 6"
                  />
                {:else if item === 'keybindings'}<path
                    d="M2 5h20v14H2zM5 9h14M5 12h14M8 15h8"
                  />{:else if item === 'viewer'}<path d="M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6" />
                {:else if item === 'bookmarks'}<path d="M5 3h14v18l-7-5-7 5Z" />
                {:else if item === 'downloads'}<path d="M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5" />
                {:else if item === 'sites'}<circle cx="12" cy="12" r="9" /><path
                    d="M3 12h18M12 3a15 15 0 0 1 0 18 15 15 0 0 1 0-18Z"
                  />
                {:else}<rect x="5" y="10" width="14" height="11" rx="2" /><path
                    d="M8 10V7a4 4 0 0 1 8 0v3m-4 4v3"
                  />{/if}
              </svg>
              {sectionText[item]}
            </button>
          {/if}
        {/each}
      </nav>
    </aside>
    <main>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      {#if notice}<p role="status">{notice}</p>{/if}
      {#if preferences.history_unavailable}<p role="alert">{text.historyUnavailable}</p>{/if}
      {#if shown}
        <h1>{sectionText[shown]}</h1>
        <fieldset class="page" disabled={busy}>
          {#if shown === 'storage'}<Storage
              service={api.service}
              openFolder={api.capabilities.open_folder}
            />
          {:else if shown === 'search'}
            <label class="row">
              {more.suggestions}<input
                type="checkbox"
                checked={preferences.suggestions !== false}
                onchange={(e) => edit({ kind: 'suggestions', enabled: e.currentTarget.checked })}
              />
            </label>
            <h2>{more.favorites}</h2>
            <select aria-label={text.defaultSite} bind:value={site}>
              {#each Object.entries(sites) as [id, name]}<option value={id}>{name}</option>{/each}
            </select>
            {#key favoriteRevision}{#await api.service({ kind: 'favorites', site })}<p>
                  {text.loading}
                </p>{:then result}
                {#each result.tags as tag}<div class="row">
                    <span>{tag}</span><button
                      onclick={() => {
                        if (confirm(more.confirm))
                          void perform(async () => {
                            await api!.service({ kind: 'remove_favorite', site, tag });
                            favoriteRevision++;
                          });
                      }}
                    >
                      {more.remove}
                    </button>
                  </div>{:else}<p>{more.none}</p>{/each}
              {:catch}<p role="alert">{logText.failed}</p>{/await}{/key}
          {:else if shown === 'about'}
            {#await api.service({ kind: 'version' }) then info}<h2>
                boorur {info.version}
              </h2>{:catch}<p role="alert">{logText.failed}</p>{/await}
            <div class="site-options">
              <button
                disabled={api.capabilities.open_link !== 'available'}
                title={availabilityReason(api.capabilities.open_link)}
                onclick={() => perform(() => api!.service({ kind: 'github' }))}
              >
                {more.github}
              </button>
              <button
                disabled={api.capabilities.open_link !== 'available'}
                title={availabilityReason(api.capabilities.open_link)}
                onclick={() => perform(() => api!.service({ kind: 'issue' }))}
              >
                {more.issue}
              </button>
              <button onclick={() => chooseSection('logs')}>{logText.logs}</button>
            </div>
            <p>{more.manual}</p>
          {:else if shown === 'logs'}<Logs service={api.service} />{:else if shown === 'general'}
            <label class="row">
              <span>{text.language}</span>
              <select
                value={preferences.language}
                onchange={(e) => {
                  const language = resetChoice(e, preferences!.language) as Language;
                  query = '';
                  void edit({ kind: 'language', language });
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
                value={preferences.default_site}
                onchange={(e) =>
                  edit({
                    kind: 'default_site',
                    site: resetChoice(e, preferences!.default_site) as Site,
                  })}
              >
                {#each Object.entries(sites) as [id, name] (id)}<option value={id}>
                    {name}
                  </option>{/each}
              </select>
            </label>
            <label class="row">
              <span>
                {text.startup}
              </span>
              <select
                value={preferences.startup}
                onchange={(e) =>
                  edit({ kind: 'startup', mode: resetChoice(e, preferences!.startup) as Startup })}
              >
                <option value="bookmarks">{startupNames.bookmarks}</option>
                <option value="fresh_feed">{startupNames.fresh_feed}</option>
                <option value="restore_session">{startupNames.restore_session}</option><option
                  value="empty"
                >
                  {startupNames.empty}
                </option>
              </select>
            </label>
            <label class="row">
              <span>{t('panelPreviewQuality')}<small>{t('panelPreviewHint')}</small></span>
              <select
                value={preferences.panel_preview_quality}
                onchange={(e) =>
                  edit({
                    kind: 'panel_preview_quality',
                    quality: resetChoice(
                      e,
                      preferences!.panel_preview_quality,
                    ) as PanelPreviewQuality,
                  })}
              >
                <option value="thumbnail">{t('panelPreviewThumbnail')}</option>
                <option value="sample">{t('panelPreviewSample')}</option>
                <option value="original">{t('panelPreviewOriginal')}</option>
              </select>
            </label>
            {#each ['minutes', 'mib'] as const as unit}
              {@const label = unit === 'minutes' ? text.idle : text.memory}
              {@const unavailable =
                unit === 'mib' ? availabilityReason(api.capabilities.memory) : undefined}
              {@const value =
                unit === 'minutes' ? preferences.unload_minutes : preferences.unload_mib}
              {@const change = (v: number | null) =>
                edit({
                  kind: 'unload',
                  minutes: unit === 'minutes' ? v : (preferences!.unload_minutes ?? null),
                  mib: unit === 'mib' ? v : (preferences!.unload_mib ?? null),
                })}
              <div class="row">
                <label>
                  <input
                    type="checkbox"
                    checked={!!value}
                    disabled={!!unavailable}
                    onchange={(e) =>
                      change(e.currentTarget.checked ? (unit === 'minutes' ? 15 : 768) : null)}
                  />
                  {label}{#if unit === 'mib'}<small>{unavailable ?? text.memoryMetric}</small>{/if}
                </label>
                <input
                  aria-label={label}
                  type="number"
                  min="1"
                  max="4294967295"
                  style="width:7rem"
                  value={value ?? (unit === 'minutes' ? 15 : 768)}
                  disabled={!value || !!unavailable}
                  onchange={(e) => {
                    const el = e.currentTarget;
                    if (el.validity.valid && el.value) void change(el.valueAsNumber);
                    else el.value = String(value);
                  }}
                />
              </div>
            {/each}
            <div class="row">
              <span>{text.welcome}</span><button type="button" onclick={() => (welcome = true)}>
                {text.openWelcome}
              </button>
            </div>
            {@render themeSelect(preferences)}
            {@render scaleSelect(preferences)}
            {@render folderRow(preferences)}
            <div class="row">
              <small>{more.help}</small><button
                onclick={() => perform(() => api!.service({ kind: 'export_settings' }))}
              >
                {more.export}
              </button>
            </div>
          {:else if shown === 'keybindings' && custom}<Keybindings
              value={custom}
              capabilities={api.capabilities}
              save={personalize}
              exchange={(out) => exchange(false, out)}
              reset={() => {
                if (confirm(ui.confirm)) void edit({ kind: 'reset_personalization' });
              }}
            />{:else if shown === 'viewer'}
            {@const viewerReason = availabilityReason(api.capabilities.viewer)}
            {@const animationReason = availabilityReason(api.capabilities.animation)}
            {@const videoReason = availabilityReason(api.capabilities.video)}
            {@const externalReason = availabilityReason(api.capabilities.external_player)}
            {@const volumeReason = videoReason && externalReason ? videoReason : undefined}
            <label class="row">
              <span>{t('viewerQuality')}<small>{viewerReason ?? t('viewerHint')}</small></span>
              <select
                value={preferences.viewer.quality}
                disabled={!!viewerReason}
                onchange={(e) => {
                  const viewer = preferences!.viewer;
                  const quality = e.currentTarget.value as typeof viewer.quality;
                  e.currentTarget.value = viewer.quality;
                  void edit({ kind: 'viewer', viewer: { ...viewer, quality } });
                }}
              >
                <option value="on_demand">{t('viewerOnDemand')}</option>
                <option value="sample_first">{t('viewerSampleFirst')}</option>
                <option value="original">{t('viewerOriginal')}</option>
              </select>
            </label>
            {#each ['pin', 'swap'] as key}
              <label class="row">
                <span>
                  {t(key === 'pin' ? 'viewerPin' : 'viewerSwap')}{key === 'swap' && wheel === null
                    ? ' · ' + ui.custom
                    : ''}
                </span>
                <input
                  type="checkbox"
                  checked={key === 'pin' ? preferences.viewer.pin : wheel === true}
                  disabled={!!viewerReason}
                  onchange={(e) => {
                    const checked = e.currentTarget.checked;
                    e.currentTarget.checked = !checked;
                    if (key === 'swap') return swap(checked);
                    void edit({
                      kind: 'viewer',
                      viewer: { ...preferences!.viewer, [key]: checked },
                    });
                  }}
                />
              </label>
            {/each}
            {#each ['video', 'animation'] as kind}
              {@const unavailable = kind === 'video' ? videoReason : animationReason}
              <h3>{t(kind === 'video' ? 'playbackVideo' : 'playbackAnimation')}</h3>
              {#if unavailable}<small>{unavailable}</small>{/if}
              {#each ['playbackFeed', 'playbackPanel', 'playbackViewer'] as label, i}
                {@const field = kind === 'video' ? 'video' : 'animation'}
                <label class="row">
                  <span>{t(label as 'playbackFeed' | 'playbackPanel' | 'playbackViewer')}</span>
                  <input
                    type="checkbox"
                    checked={preferences.playback[field][i]}
                    disabled={!!unavailable}
                    onchange={(e) => {
                      const p = preferences!.playback;
                      const next = [...p[field]];
                      next[i] = e.currentTarget.checked;
                      e.currentTarget.checked = !next[i];
                      void edit({ kind: 'playback', playback: { ...p, [field]: next } });
                    }}
                  />
                </label>
              {/each}
            {/each}
            {#if !animationReason}<small>{t('playbackHint')}</small>{/if}
            {#each Object.entries( { external: 'playbackExternal', mute: 'playbackMute', remember: 'playbackRemember', repeat: 'playbackRepeat', minimize: 'playbackMinimize', controls: 'playbackControls' } as const ) as [key, label]}
              <label class="row">
                <span>
                  {t(label)}{#if key === 'minimize'}<small>
                      {t('playbackFocus')}
                    </small>{/if}{#if key === 'external'}<small>
                      {externalReason ?? t('externalHint')}
                    </small>{/if}
                </span>
                <input
                  type="checkbox"
                  checked={!!preferences.playback[key as keyof typeof preferences.playback]}
                  disabled={key === 'external'
                    ? !canToggleExternalPlayer(
                        api.capabilities.external_player,
                        preferences.playback.external,
                      )
                    : !!animationReason}
                  onchange={(e) => {
                    const next = e.currentTarget.checked;
                    e.currentTarget.checked = !next;
                    void edit({
                      kind: 'playback',
                      playback: { ...preferences!.playback, [key]: next },
                    });
                  }}
                />
              </label>
            {/each}
            {#each ['volume', 'cache'] as key}
              {@const field = key === 'volume' ? 'volume' : 'cache'}
              <label class="row">
                <span>{t(field === 'volume' ? 'playbackVolume' : 'playbackCache')}</span>
                <input
                  type="number"
                  min={field === 'volume' ? 0 : 1}
                  max={field === 'volume' ? 100 : 8}
                  value={preferences.playback[field]}
                  disabled={!!volumeReason}
                  title={volumeReason}
                  onchange={(e) => {
                    const v = e.currentTarget.valueAsNumber;
                    const ok = e.currentTarget.validity.valid && Number.isInteger(v);
                    e.currentTarget.value = String(preferences!.playback[field]);
                    if (ok)
                      void edit({
                        kind: 'playback',
                        playback: { ...preferences!.playback, [field]: v },
                      });
                  }}
                />
              </label>
            {/each}
          {:else if shown === 'bookmarks'}<label class="row">
              <span>{t('bmAuto')}<small>{t('bmAutoHint')}</small></span><input
                type="checkbox"
                checked={preferences.bookmark_original}
                onchange={(e) => {
                  const enabled = e.currentTarget.checked;
                  e.currentTarget.checked = preferences!.bookmark_original;
                  void edit({ kind: 'bookmark_original', enabled });
                }}
              />
            </label>
          {:else if shown === 'downloads'}
            {@render folderRow(preferences)}
            <div class="row">
              <button
                disabled={preferences.system_folder}
                onclick={() => edit({ kind: 'reset_folder' })}
              >
                {t('downloads.system')}
              </button>
            </div>
            <label class="row">
              <span>{t('downloads.quality')}<small>{t('downloads.fallback')}</small></span>
              <select
                value={preferences.download_quality}
                onchange={(e) =>
                  edit({
                    kind: 'download_scheme',
                    quality: e.currentTarget.value === 'sample' ? 'sample' : 'original',
                    folders: preferences!.download_folders,
                    filename: preferences!.download_filename,
                  })}
              >
                <option value="original">{t('downloads.original')}</option><option value="sample">
                  {t('downloads.sample')}
                </option>
              </select>
            </label>
            <DownloadScheme {preferences} preview={api.templatePreview} {edit} />
          {:else if shown === 'appearance'}
            <div class="themes">
              {#each Object.entries(themeNames) as [theme, name] (theme)}
                <button
                  class="theme"
                  class:chosen={!selected(preferences) && preferences.theme === theme}
                  class:graphite={theme === 'B1'}
                  aria-pressed={!selected(preferences) && preferences.theme === theme}
                  onclick={() => edit({ kind: 'theme', theme: theme as Theme })}
                >
                  <span class="sample" aria-hidden="true">
                    <span class="mini-top"></span><span class="mini-feed">
                      <i></i><i></i><i></i><i></i>
                    </span><span class="mini-panel"><i></i><b></b><b></b></span>
                  </span>
                  <span>{name} <small>{theme}</small></span>
                </button>
              {/each}
            </div>
            {@render scaleSelect(preferences)}
            <label class="row">
              <span>{text.transitions}</span>
              <input
                type="checkbox"
                checked={preferences.color_transitions}
                onchange={(e) => {
                  const enabled = e.currentTarget.checked;
                  e.currentTarget.checked = preferences!.color_transitions;
                  void edit({ kind: 'color_transitions', enabled });
                }}
              />
            </label>
            <div class="row">
              <button
                type="button"
                onclick={() => {
                  if (window.confirm(text.confirmReset)) void edit({ kind: 'reset_appearance' });
                }}
              >
                {text.reset}
              </button>
            </div>
            {#if custom}{#key selected(preferences)?.name ?? preferences.theme}<Layout
                  value={custom}
                  save={personalize}
                /><Themes
                  value={custom}
                  theme={preferences.theme}
                  save={personalize}
                  exchange={(out) => exchange(true, out)}
                />{/key}{/if}
          {:else if shown === 'blacklist'}
            <div class="row">
              <label>
                {t('ruleEditing')}
                <select
                  value={site}
                  onchange={(e) => {
                    const el = e.currentTarget;
                    if (!editor?.selectSite(el.value as Site)) el.value = site;
                  }}
                >
                  {#each Object.entries(sites) as [id, name]}<option value={id}>
                      {name}
                    </option>{/each}
                </select>
              </label>
            </div>
          {:else if shown === 'sites'}
            <button
              onclick={() => {
                query = '';
                target = { id: null };
                chooseSection('blacklist');
              }}
            >
              {t('ruleLocal', { site: sites[site] })}
            </button>
            <div class="row">
              <span>{text.defaultSite}</span><span>{sites[preferences.default_site]}</span>
            </div>
            {#if preferences.active_site}<div class="row">
                <span>{text.currentSite}</span><span>{sites[preferences.active_site]}</span>
              </div>{/if}
            <div class="site-options">
              {#each Object.entries(sites) as [id, name] (id)}
                <button
                  type="button"
                  aria-pressed={site === id}
                  onclick={() => {
                    if (!editor?.selectSite(id as Site)) return;
                    userId = '';
                    key = '';
                  }}
                >
                  {name}
                </button>
              {/each}
            </div>
            <button
              type="button"
              disabled={preferences.active_site === site}
              onclick={() => perform(() => api!.switchSite(site))}
            >
              {text.useSite}
            </button>
            {#if site === 'gelbooru'}
              <form autocomplete="off" onsubmit={account}>
                <h2>{searchText.account}</h2>
                <label class="row">
                  <span>{searchText.userId}</span><input
                    inputmode="numeric"
                    pattern="[0-9]+"
                    required
                    bind:value={userId}
                  />
                </label>
                <label class="row">
                  <span>{searchText.apiKey}</span><input
                    type="password"
                    autocomplete="new-password"
                    required
                    bind:value={key}
                  />
                </label>
                <p>{searchText.accountHint}</p>
                <button type="submit">{searchText.saveAccount}</button>
              </form>
            {/if}
            {#if policy}
              <fieldset class="ratings">
                <legend>{text.ratings}</legend>
                {#each policy.supported as rating (rating)}
                  <label>
                    <input
                      type="checkbox"
                      checked={policy.effective.includes(rating)}
                      onchange={(e) => {
                        e.currentTarget.checked = policy!.effective.includes(rating);
                        toggleRating(rating);
                      }}
                    />
                    {labels[rating]}
                  </label>
                {/each}
              </fieldset>
              <button
                type="button"
                disabled={policy.inherits}
                onclick={() => edit({ kind: 'ratings', site, ratings: 'default' })}
              >
                {text.inherits}
              </button>
            {/if}
          {:else}
            <label class="row">
              <span>{text.history}</span><select value={preferences.history} onchange={setHistory}>
                {#each Object.entries(historyNames) as [id, name] (id)}<option value={id}>
                    {name}
                  </option>{/each}
              </select>
            </label>
            <div class="row">
              <button
                type="button"
                onclick={() => {
                  if (window.confirm(text.confirmClear))
                    void perform(async () => {
                      await api!.clearHistory();
                      notice = text.historyCleared;
                    });
                }}
              >
                {text.clearHistory}
              </button>
            </div>
          {/if}
        </fieldset>
      {:else}<p>{text.noMatches}</p>{/if}
      {#if api}
        <div hidden={shown !== 'blacklist'}>
          <Editor
            bind:this={editor}
            {api}
            {preferences}
            {edit}
            bind:site
            {target}
            {counts}
            active={shown === 'blacklist'}
          />
        </div>
      {/if}
    </main>
  </div>
{:else}
  <main>
    {#if error}<p class="error" role="alert">{error}</p>
      <button onclick={load}>{text.retry}</button>
    {:else}<p role="status">{text.loading}</p>{/if}
  </main>
{/if}

{#snippet themeSelect(snapshot: Preferences)}
  <label class="row">
    <span>{text.theme}</span>
    <select
      value={selected(snapshot) ? 'custom' : snapshot.theme}
      onchange={(e) => edit({ kind: 'theme', theme: resetChoice(e, snapshot.theme) as Theme })}
    >
      {#if selected(snapshot)}<option disabled value="custom">
          {selected(snapshot)?.name}
        </option>{/if}
      {#each Object.entries(themeNames) as [id, name] (id)}<option value={id}>{name}</option>{/each}
    </select>
  </label>
{/snippet}

{#snippet scaleSelect(snapshot: Preferences)}
  <label class="row">
    <span>{text.scale}</span>
    <select
      value={String(snapshot.interface_scale)}
      onchange={(e) =>
        edit({
          kind: 'interface_scale',
          scale: Number(resetChoice(e, String(snapshot.interface_scale))) as InterfaceScale,
        })}
    >
      {#each interfaceScales as scale (scale)}<option value={String(scale)}>{scale}%</option>{/each}
    </select>
  </label>
{/snippet}

{#snippet folderRow(preferences: Preferences)}
  <div class="row">
    <span>
      {text.folder}<small>{preferences.download_folder ?? t('bridge.directory_required')}</small>
    </span>
    <button
      type="button"
      onclick={() =>
        perform(async () => {
          const shownRevision = preferences!.revision;
          const folder = await api!.pickPreferenceFolder();
          if (folder)
            await save(shownRevision, {
              kind: 'download_folder',
              folder_token: folder.token,
            });
        })}
    >
      {text.browse}
    </button>
  </div>
{/snippet}

<style>
  .settings {
    display: grid;
    grid-template-columns: minmax(10rem, 24%) minmax(0, 1fr);
    height: 100dvh;
  }
  aside {
    min-width: 0;
    overflow: auto;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }
  .filter {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--surface);
    padding: var(--space-3) var(--space-2);
  }
  input[type='search'] {
    width: 100%;
  }
  nav {
    padding: 0 var(--space-2);
  }
  nav button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    border: 0;
    border-inline-start: 2px solid transparent;
    border-radius: 0;
    background: transparent;
    text-align: left;
  }
  nav svg {
    flex: 0 0 var(--icon-size);
  }
  nav .current {
    background: var(--surface-active);
    border-inline-start-color: var(--accent);
    color: var(--accent);
  }
  nav .divider {
    border-top: 1px solid var(--border);
  }
  main {
    overflow: auto;
    min-width: 0;
    padding: var(--space-6);
  }
  h1 {
    margin: 0 0 var(--space-4);
    font-size: var(--text-title);
  }
  h2 {
    font-size: 1.1rem;
    margin: var(--space-4) 0 var(--space-1);
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    min-width: 0;
  }
  .row {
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
  small {
    display: block;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .page :global(button),
  .page :global(select),
  .page :global(input:not([type='checkbox'], [type='color'], [type='range'])),
  button,
  select,
  input:not([type='checkbox']) {
    background: var(--surface-active);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    min-height: var(--control-height);
    padding: 0 var(--space-2);
    font: inherit;
    max-width: 100%;
  }
  button:disabled {
    opacity: 0.6;
  }
  button[aria-pressed='true'] {
    border-color: var(--accent);
  }
  .site-options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-3) 0;
  }
  .ratings {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: var(--space-4) 0 var(--space-2);
  }
  .ratings legend {
    font-weight: 600;
  }
  .error {
    color: var(--error);
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .themes .theme {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-2);
    text-align: start;
  }
  .themes .chosen {
    border-color: var(--accent);
  }
  .sample {
    display: grid;
    grid-template: 0.8rem 1fr / 3fr 2fr;
    gap: 2px;
    min-height: 5rem;
    border: 1px solid var(--border);
    background: #151311;
    padding: 3px;
  }
  .graphite .sample {
    background: #141619;
  }
  .mini-top {
    grid-column: span 2;
    background: #2c2a27;
    border-left: 3px solid #84c5f8;
  }
  .graphite .mini-top {
    background: #292d32;
  }
  .mini-feed {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px;
  }
  .mini-feed i,
  .mini-panel i {
    background-image: url('../assets/theme-previews.webp');
    background-size: 200% 200%;
    background-position: left top;
  }
  .mini-feed i:nth-child(2) {
    background-position: right top;
  }
  .mini-feed i:nth-child(3) {
    background-position: left bottom;
  }
  .mini-feed i:nth-child(4),
  .mini-panel i {
    background-position: right bottom;
  }
  .mini-panel {
    display: grid;
    grid-template-rows: 1fr 0.2rem 0.2rem;
    background: #1f1d1b;
    padding: 2px;
    gap: 2px;
  }
  .graphite .mini-panel {
    background: #1d2024;
  }
  .mini-panel b {
    width: 75%;
    background: #736d66;
  }
</style>
