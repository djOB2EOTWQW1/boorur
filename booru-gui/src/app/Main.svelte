<script lang="ts">
  import { setLanguage } from '../text/locale.svelte';
  import type { Language } from '../bridge/types';
  import { selected } from '../settings/themes/theme';
  import { activate } from '../actions/registry';
  import { current } from '../settings/keybindings/profile';
  import { onMount } from 'svelte';
  import { BridgeFailure, connect, type Client, type ClientUpdate } from '../bridge/client';
  import type { PreferenceEdit, Preferences } from '../bridge/types';
  import { acceptPreferences } from '../settings/preferences';
  import { describe } from '../text/search';
  import { settingsText as text } from '../text/settings';
  import { applyAppearance, type Appearance } from './appearance';
  import { decideStartup, submitWelcome, type StartupDecision } from '../welcome/startup';
  import Search from '../search/Search.svelte';
  import Welcome from '../welcome/Welcome.svelte';

  let { appearance }: { appearance?: Appearance } = $props();
  let api = $state.raw<Client>();
  let snapshot = $state.raw<Preferences>();
  let startup = $state.raw<StartupDecision>();
  let preview = $state<Appearance>();
  let languagePreview = $state<Language>();

  $effect(() => setLanguage(languagePreview ?? snapshot?.language ?? 'en'));
  let error = $state('');
  let disposed = false;
  let queue = $state.raw<Extract<ClientUpdate, { kind: 'queue' }>>();
  let listener: ((event: ClientUpdate) => void) | undefined;

  $effect(() =>
    applyAppearance(
      document.documentElement,
      preview ??
        appearance ??
        (snapshot && {
          skin: selected(snapshot),
          theme: snapshot.theme,
          scale: snapshot.interface_scale / 100,
          motion: snapshot.color_transitions,
        }),
    ),
  );

  function accept(incoming: Preferences) {
    snapshot = acceptPreferences(snapshot, incoming);
    const v = current(snapshot);
    activate(v.profiles[v.active]!.bindings);
  }

  function listen(handler: (event: ClientUpdate) => void) {
    listener = handler;
    if (queue) handler(queue);
    return () => {
      listener = undefined;
    };
  }

  async function load() {
    error = '';
    try {
      if (!api) {
        const client = await connect((event) => {
          if (disposed) return;
          if (event.kind === 'preferences') accept(event.preferences);
          if (event.kind === 'queue') queue = event;
          listener?.(event);
        });
        if (disposed) {
          await client.disconnect();
          return;
        }
        api = client;
      }
      accept(await api.preferences());
      if (snapshot) startup = decideStartup(snapshot);
    } catch (reason) {
      error = describe(reason);
    }
  }

  async function save(revision: string, edit: PreferenceEdit) {
    if (!api) throw new BridgeFailure({ code: 'stale' });
    const client = api;
    await submitWelcome(
      async () => {
        try {
          const saved = await client.editPreferences(revision, edit);
          accept(saved);
          return saved;
        } catch (reason) {
          if (reason instanceof BridgeFailure && reason.detail.code === 'stale') {
            try {
              accept(await client.preferences());
            } catch {
              // Keep the original error and the uncommitted form.
            }
          }
          throw reason;
        }
      },
      (decision) => {
        preview = undefined;
        languagePreview = undefined;
        startup = decision;
      },
    );
  }

  onMount(() => {
    void load();
    return () => {
      disposed = true;
      void api?.disconnect().catch(() => {});
    };
  });
</script>

{#if startup?.screen === 'welcome' && snapshot && api}
  <Welcome
    preferences={snapshot}
    {save}
    pickFolder={api.pickPreferenceFolder}
    preview={(draft) => (preview = draft)}
    previewLanguage={(draft) => (languagePreview = draft)}
  />
{:else if startup?.screen === 'search' && api}
  <Search jobs={queue?.jobs ?? []} {api} start={startup} {listen} preferences={snapshot} />
{:else}
  <main>
    {#if error}<p role="alert">{error}</p>
      <button onclick={load}>{text.retry}</button>
    {:else}<p role="status">{text.loading}</p>{/if}
  </main>
{/if}

{#if snapshot?.history_unavailable}
  <p class="history-error" role="alert">{text.historyUnavailable}</p>
{/if}

<style>
  .history-error {
    position: fixed;
    right: var(--space-4);
    bottom: var(--space-4);
    z-index: 4;
    margin: 0;
    padding: var(--space-2);
    background: var(--canvas);
  }
  main {
    display: grid;
    align-content: center;
    justify-items: center;
    min-height: 100dvh;
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
