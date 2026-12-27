<script lang="ts">
  import { ui } from '../text/personalization';
  import { commands, defaults, visible, move, label } from '../menu/layout';
  import type { Personalization } from '../bridge/types';
  let { value, save }: { value: Personalization; save: (v: Personalization) => void } = $props();
  let group = $state('toolbar');
  let active = $derived(visible(value.layout, group));
  let options = $derived(defaults.sections!.includes(group) ? commands : defaults[group]!);
  function update(list: string[]) {
    save({ ...value, layout: { ...value.layout, [group]: list } });
  }
</script>

<details>
  <summary>{ui.layout}</summary>
  <select aria-label={ui.layout} bind:value={group}>
    {#each Object.keys(defaults) as id}<option value={id}>{label(id)}</option>{/each}
  </select>
  <button
    onclick={() => {
      if (confirm(ui.confirm)) update(defaults[group]!);
    }}
  >
    {ui.reset}
  </button>
  {#each [...active, ...options.filter((x) => !active.includes(x))] as id, i (id)}
    <div>
      <label>
        <input
          type="checkbox"
          checked={active.includes(id)}
          disabled={group === 'toolbar' && id === 'settings'}
          onchange={(e) =>
            update(e.currentTarget.checked ? [...active, id] : active.filter((x) => x !== id))}
        />{label(id)}
      </label>
      {#if i < active.length}
        <button title={ui.up} disabled={!i} onclick={() => update(move(active, i, -1))}>↑</button>
        <button
          title={ui.down}
          disabled={i + 1 === active.length}
          onclick={() => update(move(active, i, 1))}
        >
          ↓
        </button>
      {/if}
    </div>
  {/each}
</details>

<style>
  summary {
    cursor: pointer;
    padding: 1rem 0;
  }
  div {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: var(--control-height);
  }
  label {
    flex: 1;
  }
</style>
