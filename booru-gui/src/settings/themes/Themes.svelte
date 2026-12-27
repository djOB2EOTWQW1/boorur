<script lang="ts">
  import type { Personalization, Theme, Skin } from '../../bridge/types';
  import { ui } from '../../text/personalization';
  import { base, valid } from './theme';
  let {
    value,
    theme,
    save,
    exchange,
  }: {
    value: Personalization;
    theme: Theme;
    save: (v: Personalization) => void;
    exchange: (out: boolean) => void;
  } = $props();
  let name = $state('');
  let selected = $derived(value.selected === null ? base(theme) : value.themes[value.selected]!);
  let draft = $state.raw<Skin>();
  let skin = $derived(draft ?? selected);
  let error = $state('');
  function change(s: Skin) {
    if (!valid(s)) {
      draft = s;
      error = ui.contrast;
      return;
    }
    draft = undefined;
    error = '';
    const v = structuredClone(value);
    if (v.selected === null) {
      let i = 1;
      let title = theme + ' ' + i;
      while (v.themes.some((t) => t.name === title)) title = theme + ' ' + ++i;
      v.selected = v.themes.push({ ...s, name: title }) - 1;
    } else v.themes[v.selected] = s;
    save(v);
  }
  function copy() {
    if (!name.trim() || value.themes.some((t) => t.name === name.trim())) {
      error = ui.duplicate;
      return;
    }
    const v = structuredClone(value);
    v.selected = v.themes.push({ ...skin, name: name.trim() }) - 1;
    name = '';
    save(v);
  }
  function remove() {
    if (value.selected === null || !confirm(ui.delete)) return;
    const v = structuredClone(value);
    v.themes.splice(value.selected, 1);
    v.selected = null;
    save(v);
  }
</script>

<div class="bar">
  <select
    aria-label={ui.theme}
    value={value.selected ?? -1}
    onchange={(e) => {
      draft = undefined;
      error = '';
      const id = +e.currentTarget.value;
      save({ ...value, selected: id < 0 ? null : id });
    }}
  >
    <option value={-1}>{theme}</option>{#each value.themes as t, i}<option value={i}>
        {t.name}
      </option>{/each}
  </select>
  <button onclick={() => exchange(false)}>{ui.load}</button>
  <button onclick={() => exchange(true)}>{ui.save}</button>
  <button disabled={value.selected === null} onclick={remove}>{ui.remove}</button>
</div>
<div class="bar">
  <input maxlength="50" bind:value={name} placeholder={ui.name} /><button
    disabled={!!draft || !name.trim()}
    onclick={copy}
  >
    {ui.newTheme}
  </button>
</div>
{#if error}<p role="alert">
    {error}
    <button
      onclick={() => {
        draft = undefined;
        error = '';
      }}
    >
      {ui.cancel}
    </button>
  </p>{/if}
<div class="palette">
  {#each skin.colors as color, i}
    <label>
      <input
        type="color"
        value={color}
        onchange={(e) => {
          const colors = skin.colors.slice();
          colors[i] = e.currentTarget.value;
          change({ ...skin, colors });
        }}
      />{ui.colors[i]}
    </label>
  {/each}
</div>
<label>
  <input
    type="checkbox"
    checked={skin.system}
    onchange={(e) => change({ ...skin, system: e.currentTarget.checked })}
  />{ui.system}
</label>
{#each [['size', 12, 20], ['gap', 0, 20], ['density', 85, 120], ['scroll', 4, 12]] as const as [key, min, max]}
  <label>
    {ui[key]}<input
      type="range"
      {min}
      {max}
      value={skin[key]}
      onchange={(e) => change({ ...skin, [key]: +e.currentTarget.value })}
    />{skin[key]}
  </label>
{/each}

<style>
  .bar,
  .palette {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0.75rem 0;
  }
  .palette label {
    flex: 1 0 9rem;
  }
  label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: var(--control-height);
  }
  input[type='range'] {
    margin-left: auto;
  }
  input[type='color'] {
    width: 2.5rem;
    padding: 2px;
  }
  p {
    color: var(--error);
  }
</style>
