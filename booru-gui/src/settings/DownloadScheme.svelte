<script lang="ts">
  import type { Preferences, PreferenceEdit } from '../bridge/types';
  import { describe } from '../text/search';
  import { t } from '../text/catalog';
  let {
    preferences,
    preview,
    edit,
  }: {
    preferences: Preferences;
    preview: (folders: string[], filename: string) => Promise<{ path: string }>;
    edit: (change: PreferenceEdit) => void;
  } = $props();
  const presets = [
    { label: t('downloads.flat'), parts: [] },
    { label: t('downloads.site'), parts: ['{site}'] },
    { label: t('downloads.day'), parts: ['{date}'] },
    { label: t('downloads.siteDate'), parts: ['{site}', '{date}'] },
  ];
  let folders = $state<string[]>([]);
  let filename = $state('');
  let example = $state('');
  let error = $state('');
  const saved = $derived(
    JSON.stringify([preferences.download_folders, preferences.download_filename]),
  );
  const dirty = $derived(saved !== JSON.stringify([folders, filename]));
  const preset = $derived(
    presets.findIndex((p) => JSON.stringify(p.parts) === JSON.stringify(folders)),
  );
  $effect(() => {
    const [parts, name] = JSON.parse(saved);
    folders = parts;
    filename = name;
  });
  $effect(() => {
    preferences.download_folder;
    const parts = [...folders],
      name = filename;
    example = '';
    error = '';
    let valid = true;
    const timer = setTimeout(async () => {
      try {
        const result = await preview(parts, name);
        if (valid) example = result.path;
      } catch (e) {
        if (valid) error = describe(e);
      }
    }, 120);
    return () => {
      valid = false;
      clearTimeout(timer);
    };
  });
  function move(index: number, offset: number) {
    const copy = [...folders];
    copy.splice(index + offset, 0, ...copy.splice(index, 1));
    folders = copy;
  }
</script>

<label>
  {t('downloads.scheme')}
  <select
    value={preset}
    onchange={(e) => {
      const entry = presets[Number(e.currentTarget.value)];
      if (entry) folders = [...entry.parts];
    }}
  >
    {#each presets as p, i}<option value={i}>{p.label}</option>{/each}
    <option value={-1} disabled>{t('downloads.custom')}</option>
  </select>
</label>
{#each folders as _, i}
  <div class="part">
    <input aria-label={t('downloads.component') + ' ' + (i + 1)} bind:value={folders[i]} />
    <button aria-label={t('downloads.up')} disabled={i === 0} onclick={() => move(i, -1)}>↑</button>
    <button
      aria-label={t('downloads.down')}
      disabled={i === folders.length - 1}
      onclick={() => move(i, 1)}
    >
      ↓
    </button>
    <button onclick={() => folders.splice(i, 1)}>{t('downloads.remove')}</button>
  </div>
{/each}
<div><button onclick={() => folders.push('{site}')}>{t('downloads.add')}</button></div>
<label>{t('downloads.filename')}<input bind:value={filename} /></label>
<small>{t('downloads.hint')}</small>
<output>{t('downloads.example')} · {example || '…'}</output>
{#if error}<span role="alert">{error}</span>{/if}
<div>
  <button
    disabled={!dirty || !example}
    onclick={() =>
      edit({
        kind: 'download_scheme',
        quality: preferences.download_quality,
        folders: [...folders],
        filename,
      })}
  >
    {t('downloads.apply')}
  </button>
</div>

<style>
  label,
  .part {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.45rem;
  }
  input,
  button,
  select {
    min-width: 0;
    background: var(--surface-active);
    color: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 0.38rem 0.55rem;
    font: inherit;
  }
  .part input {
    flex: 1;
  }
  button:hover:enabled {
    color: var(--accent);
  }
  button:disabled,
  small {
    color: var(--muted);
  }
  output {
    overflow-wrap: anywhere;
    user-select: text;
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
