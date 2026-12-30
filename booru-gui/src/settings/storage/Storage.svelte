<script lang="ts">
  import { onMount } from 'svelte';
  import { BridgeFailure } from '../../bridge/client';
  import type { Service, ServiceAction, Inventory } from '../../bridge/service';
  import { storageText as t, usageNames, cacheActions, logText } from '../../text/maintenance';
  import { availabilityReason } from '../../text/bridge';
  import type { Availability } from '../../bridge/types';
  import { describe } from '../../text/search';
  let { service, openFolder }: { service: Service; openFolder: Availability } = $props();
  const openReason = $derived(availabilityReason(openFolder));
  let data = $state<Inventory>(),
    busy = $state(false),
    error = $state('');
  function size(bytes: string | null) {
    if (bytes === null) return t.memory;
    const value = Number(bytes);
    if (value < 1024) return bytes + ' B';
    return value < 1048576
      ? (value / 1024).toFixed(1) + ' KiB'
      : (value / 1048576).toFixed(2) + ' MiB';
  }
  const folders = {
    Metadata: 'metadata',
    CacheDatabase: 'cache',
    Downloads: 'downloads',
    Settings: 'settings',
  } as const;
  const actions = Object.keys(cacheActions) as (keyof typeof cacheActions)[];
  async function run(action?: ServiceAction) {
    if (busy) return;
    if (
      action &&
      (action.kind in cacheActions || action.kind === 'policy') &&
      !confirm(
        (action.kind === 'policy'
          ? t.policy
          : cacheActions[action.kind as keyof typeof cacheActions]) +
          '\n' +
          t.confirm,
      )
    )
      return;
    error = '';
    busy = true;
    try {
      if (action) await service(action);
      if (!action || action.kind === 'policy' || action.kind in cacheActions)
        data = await service({ kind: 'inventory' });
    } catch (e) {
      error =
        e instanceof BridgeFailure && e.detail.code === 'post_active'
          ? t.busy
          : e instanceof BridgeFailure && e.detail.code === 'invalid_folder'
            ? action?.kind === 'open_folder'
              ? t.openUnavailable
              : t.folder
            : describe(e);
      if (action?.kind === 'policy') {
        const updated = await service({ kind: 'inventory' }).catch(() => undefined);
        if (updated) data = updated;
      }
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void run();
  });
</script>

<fieldset disabled={busy}>
  <div class="line">
    <h2>{t.usage}</h2>
    <button onclick={() => run()}>{t.refresh}</button>
  </div>
  {#if busy}<p role="status">{logText.wait}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if data}
    {#each data.rows as row}
      {@const folder = folders[row.class as keyof typeof folders]}
      <div class="line">
        <div class="name">{usageNames[row.class]}<small>{row.path ?? t.memory}</small></div>
        <span>
          {row.bytes === null
            ? '—'
            : size(
                row.bytes,
              )}{#if ['Bookmarks', 'Thumbnails', 'NamedCache'].includes(row.class)}<small>
              {t.included}
            </small>{/if}
        </span>
        {#if folder}<button
            disabled={!!openReason}
            title={openReason}
            onclick={() => run({ kind: 'open_folder', class: folder })}
          >
            {t.open}
          </button>
          {#if folder !== 'settings'}<button onclick={() => run({ kind: 'move', class: folder })}>
              {t.move}
            </button>{/if}{/if}
      </div>
    {/each}
    {#if data.images !== data.rows.find((r) => r.class === 'Downloads')?.path}
      <div class="line">
        <div class="name">{t.images}<small>{data.images ?? t.unknown}</small></div>
        <button
          disabled={!data.images || !!openReason}
          title={openReason}
          onclick={() => run({ kind: 'open_folder', class: 'images' })}
        >
          {t.open}
        </button>
      </div>
    {/if}
    <h2>{t.clean}</h2>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        if (data) void run({ kind: 'policy', cache: { ...data.cache }, revision: data.revision });
      }}
    >
      <label class="line">
        {t.limit}<input type="number" min="1" max="65535" required bind:value={data.cache.mib} />
      </label>
      <label class="line">
        {t.ttl}<input type="number" min="1" max="65535" required bind:value={data.cache.days} />
      </label>
      <div class="line"><small>{t.policy}</small><button>{t.apply}</button></div>
    </form>
    <p>{t.cleanHelp}</p>
    <div class="buttons">
      {#each actions as kind}<button onclick={() => run({ kind })}>
          {cacheActions[kind]}
        </button>{/each}
    </div>
  {/if}
  <h2>{t.backup}</h2>
  <p>{t.restart}</p>
  <p>{t.contents}</p>
  <p>{t.restoreHelp}</p>
  <div class="buttons">
    <button onclick={() => run({ kind: 'backup' })}>{t.backup}</button><button
      onclick={() => run({ kind: 'restore' })}
    >
      {t.restore}
    </button>
  </div>
</fieldset>

<style>
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }
  .line,
  .buttons {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }
  .line {
    justify-content: space-between;
    border-bottom: 1px solid var(--border);
    padding: var(--space-2) 0;
  }
  .name {
    flex: 1 1 11rem;
    min-width: 0;
  }
  small,
  p {
    display: block;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  h2 {
    font-size: 1.05rem;
    margin: var(--space-4) 0;
  }
  input {
    width: 7rem;
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
