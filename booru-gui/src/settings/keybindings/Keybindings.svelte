<script lang="ts">
  import { actions, actionLabel, chord, type Action } from '../../actions/registry';
  import { bindingAvailability } from '../../actions/availability';
  import { availabilityReason } from '../../text/bridge';
  import type { Capabilities, Personalization } from '../../bridge/types';
  import { t } from '../../text/catalog';
  import { ui } from '../../text/personalization';
  import { conflict, supported } from './profile';
  let {
    value,
    capabilities,
    save,
    exchange,
    reset,
  }: {
    value: Personalization;
    capabilities: Capabilities;
    save: (v: Personalization) => void;
    exchange: (out: boolean) => void;
    reset: () => void;
  } = $props();
  let profile = $derived(value.profiles[value.active]!);
  let query = $state(''),
    context = $state(''),
    name = $state(''),
    error = $state('');
  let recording = $state<Action>();
  function update(bindings: Record<string, string[]>) {
    const reason = conflict(bindings);
    if (reason) {
      error = ui.conflict + ' · ' + reason;
      return;
    }
    const v = structuredClone(value);
    v.profiles[v.active]!.bindings = bindings;
    save(v);
    error = '';
    recording = undefined;
  }
  function change(op: 'copy' | 'rename' | 'remove' | 'new') {
    const v = structuredClone(value);
    const title = name.trim();
    if (op === 'remove') {
      if (!confirm(ui.delete)) return;
      v.profiles.splice(v.active, 1);
      v.active = 0;
    } else {
      if (!title || v.profiles.some((p) => p.name === title)) {
        error = ui.duplicate;
        return;
      }
      if (op === 'rename') v.profiles[v.active]!.name = title;
      else
        v.active =
          v.profiles.push({
            name: title,
            bindings: op === 'new' ? {} : v.profiles[v.active]!.bindings,
          }) - 1;
    }
    error = '';
    recording = undefined;
    name = '';
    save(v);
  }
  function record(e: KeyboardEvent | MouseEvent, k: string) {
    e.preventDefault();
    e.stopPropagation();
    const a = recording;
    if (!a) return;
    const key = k === 'Alt' ? 'Alt' : chord(e, k, k === '+' ? false : e.shiftKey);
    if (!supported(a.id, key)) {
      error = ui.invalid;
      return;
    }
    const bindings = profile.bindings;
    update({ ...bindings, [a.id]: [...(bindings[a.id] ?? a.bindings), key] });
  }
  function capture(e: KeyboardEvent) {
    if (
      !recording ||
      e.repeat ||
      e.isComposing ||
      e.getModifierState?.('AltGraph') ||
      ['Shift', 'Meta', 'Control', 'Alt', 'AltGraph', 'Process', 'Dead'].includes(e.key)
    )
      return;
    record(e, /^[A-Z]$/.test(e.key) ? e.key.toLowerCase() : e.key);
  }
  function gesture(e: MouseEvent) {
    if (!recording || e.button === 1 || (e.detail === 0 && e.button === 0)) return;
    const type =
      recording.id === 'viewer.pan'
        ? 'Drag'
        : recording.id === 'feed.view' || recording.id === 'panel.reset'
          ? 'DoubleClick'
          : 'Click';
    record(e, e.button === 2 ? 'RightClick' : type);
  }
  const display = (key: string) => (key === ' ' ? 'Space' : key);
</script>

<div class="bar">
  <select
    aria-label={ui.profile}
    value={value.active}
    onchange={(e) => {
      recording = undefined;
      save({ ...value, active: +e.currentTarget.value });
    }}
  >
    {#each value.profiles as p, i}<option value={i}>{p.name}</option>{/each}
  </select>
  <button onclick={() => exchange(false)}>{ui.load}</button><button onclick={() => exchange(true)}>
    {ui.save}
  </button>
  <button
    onclick={() => {
      if (confirm(ui.confirm)) update({});
    }}
  >
    {ui.resetKeys}
  </button>
</div>
<div class="bar">
  <input maxlength="50" placeholder={ui.name} bind:value={name} /><button
    disabled={!name.trim()}
    onclick={() => change('new')}
  >
    {ui.newProfile}
  </button><button disabled={!name.trim()} onclick={() => change('copy')}>{ui.copy}</button><button
    disabled={!name.trim()}
    onclick={() => change('rename')}
  >
    {ui.rename}
  </button><button disabled={value.profiles.length === 1} onclick={() => change('remove')}>
    {ui.remove}
  </button>
</div>
<div class="bar">
  <input type="search" placeholder={ui.filter} bind:value={query} /><select
    aria-label={ui.context}
    bind:value={context}
  >
    <option value="">
      {ui.context}
    </option>{#each [...new Set(actions.map((a) => a.context))] as c}<option value={c}>
        {t(`context.${c}`)}
      </option>{/each}
  </select>
</div>
<p>{ui.hint}</p>
<button onclick={reset}>{ui.all}</button>
{#each actions as a}
  {@const keys = profile.bindings[a.id] ?? a.bindings}
  {@const unavailable = availabilityReason(bindingAvailability(a, capabilities))}
  {#if (!context || context === a.context) && [actionLabel(a), a.id, ...keys.map(display)]
      .join(' ')
      .toLowerCase()
      .includes(query.toLowerCase())}
    <details>
      <summary>
        <kbd>{keys.map(display).join(' / ') || ui.empty}</kbd>{actionLabel(a)}
        <small>{unavailable ?? t(`context.${a.context}`)}</small>
      </summary>
      <div class="bar">
        {#each keys as key}<button
            title={ui.remove}
            onclick={() => update({ ...profile.bindings, [a.id]: keys.filter((x) => x !== key) })}
          >
            {display(key)} ×
          </button>{/each}
        <button
          disabled={!!unavailable}
          title={unavailable}
          onclick={() => {
            error = '';
            recording = a;
            requestAnimationFrame(() => document.getElementById('record')?.focus());
          }}
        >
          {ui.record}
        </button>
        <button
          onclick={() => {
            if (confirm(ui.confirm)) {
              const map = { ...profile.bindings };
              delete map[a.id];
              update(map);
            }
          }}
        >
          {ui.reset}
        </button>
      </div>
      {#if recording?.id === a.id}
        <button
          id="record"
          onkeydown={capture}
          onkeyup={(e) => {
            if (e.key === 'Alt' && a.id === 'menu.toggle') record(e, 'Alt');
          }}
          onclick={gesture}
          oncontextmenu={gesture}
          onwheel={(e) => record(e, e.deltaY < 0 ? 'WheelUp' : 'WheelDown')}
        >
          {ui.capture}
        </button>
        <button onclick={() => (recording = undefined)}>{ui.cancel}</button>
      {/if}
    </details>
  {/if}
{/each}
{#if error}<div role="alert">{error}</div>{/if}

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin: 0.5rem 0;
  }
  input {
    flex: 1;
    min-width: 8rem;
  }
  summary {
    cursor: pointer;
    padding: 0.55rem 0;
    overflow-wrap: anywhere;
  }
  details {
    border-bottom: 1px solid var(--border);
  }
  kbd {
    float: right;
    color: var(--accent);
    max-width: 45%;
  }
  small,
  p {
    color: var(--muted);
  }
  [role='alert'] {
    position: sticky;
    bottom: 0;
    background: var(--surface);
    color: var(--error);
    padding: 0.75rem;
  }
  #record {
    border: 2px solid var(--accent);
  }
</style>
