<script lang="ts">
  import { tick } from 'svelte';
  import type { connectSettings } from '../bridge/client';
  import type {
    Rules,
    RuleRow,
    RuleEdit,
    Site,
    Scope,
    Preferences,
    PreferenceEdit,
  } from '../bridge/types';
  import { t } from '../text/catalog';
  import { sites, describe } from '../text/search';
  import { mergeText, replaceLine, summary, nextScope, pendingSwitch, LatestRead } from './rules';
  let {
    api,
    preferences,
    edit,
    site = $bindable(),
    active,
    counts,
    target,
  }: {
    api: Awaited<ReturnType<typeof connectSettings>>;
    preferences: Preferences;
    edit: (value: PreferenceEdit) => void;
    site: Site;
    active: boolean;
    counts: number;
    target?: { id: string | null };
  } = $props();
  let doc = $state.raw<Rules>();
  let area = $state<Scope>('');
  let list = $state(true);
  let query = $state('');
  let draft = $state<string>();
  let line = $state(0);
  let value = $state('');
  let problem = $state('');
  let error = $state('');
  let busy = $state(false);
  let imported = $state<string>();
  let seen: typeof target;
  let serial = 0;
  const reads = new LatestRead();
  export function selectSite(next: Site) {
    if (busy) return false;
    const scope = nextScope(area, next, leave);
    if (scope === undefined) return false;
    area = scope;
    site = next;
    return true;
  }
  const source = $derived(doc?.texts[area] ?? '');
  const dirty = $derived(draft !== undefined && draft !== source);
  const scopeName = (s: Scope) => (s ? t('ruleLocal', { site: sites[s] }) : t('ruleGlobal'));
  const scopes = $derived<Scope[]>(['', site]);
  function reset() {
    serial++;
    draft = undefined;
    line = 0;
    problem = '';
    error = '';
    imported = undefined;
  }
  export function canClose() {
    if (busy) return false;
    if (active && imported !== undefined) {
      imported = undefined;
      return false;
    }
    return !dirty || window.confirm(t('ruleDiscard'));
  }
  function leave() {
    if (dirty && !window.confirm(t('ruleDiscard'))) return false;
    reset();
    return true;
  }
  async function guard(fn: () => Promise<void>) {
    error = '';
    try {
      await fn();
    } catch (e) {
      error = describe(e);
    }
  }
  async function load(request: typeof target) {
    const current = reads.begin();
    const next = await api.rules();
    if (!current() || !active || request !== target) return;
    if (doc && BigInt(doc.revision) > BigInt(next.revision)) return;
    doc = next;
    if (request && request !== seen) {
      seen = request;
      if (!leave()) return;
      const row = next.rows.find((r) => r.id === request.id);
      if (row?.scope) site = row.scope;
      area = row?.scope ?? site;
      query = '';
      list = true;
      await tick();
      if (request.id === 'new') start(area);
      if (row) document.getElementById('rule-' + row.id)?.focus();
    }
  }
  $effect(() => {
    counts;
    preferences.revision;
    const request = target;
    if (active) void guard(() => load(request));
  });
  function validate(text: string) {
    draft = text;
    problem = '';
    const ticket = ++serial;
    if (!doc || !dirty) return;
    const revision = doc.revision,
      scope = area;
    setTimeout(async () => {
      if (ticket !== serial) return;
      try {
        const result = await api.editRules(revision, { kind: 'text', scope, text, apply: false });
        if (ticket === serial && 'line' in result)
          problem = t('ruleLine', result) + ' · ' + result.reason;
      } catch (e) {
        if (ticket === serial) problem = describe(e);
      }
    }, 180);
  }
  async function save(change: RuleEdit) {
    if (!doc || busy) return;
    busy = true;
    serial++;
    await guard(async () => {
      const result = await api.editRules(doc!.revision, change);
      if ('line' in result) problem = t('ruleLine', result) + ' · ' + result.reason;
      else if ('rows' in result) {
        doc = result;
        reset();
      }
    });
    busy = false;
  }
  function start(scope: Scope, row?: RuleRow) {
    if (!leave()) return;
    list = true;
    area = scope;
    line =
      row?.line ??
      (source === '' ? 1 : source.split('\n').length + (source.endsWith('\n') ? 0 : 1));
    value = row?.text ?? '';
    draft = source;
    void tick().then(() => document.getElementById('rule-input')?.focus());
  }
  function apply() {
    if (draft !== undefined) void save({ kind: 'text', scope: area, text: draft, apply: true });
  }
  function mode(next: boolean) {
    if (next === list || !leave()) return;
    list = next;
  }
  function transfer(replace: boolean) {
    if (imported === undefined || (replace && !window.confirm(t('ruleConfirm')))) return;
    list = false;
    line = 0;
    validate(replace ? imported : mergeText(draft ?? source, imported));
    imported = undefined;
  }
  function resets(key: 'search' | 'site' | 'restart', enabled: boolean) {
    edit({
      kind: 'resets',
      search: preferences.reset_search ?? true,
      site: preferences.reset_site ?? true,
      restart: preferences.reset_restart ?? true,
      [key]: enabled,
    });
  }
</script>

<svelte:window
  onbeforeunload={(e) => {
    if (dirty) {
      e.preventDefault();
      e.returnValue = true;
    }
  }}
/>
{#if error}<p role="alert">{error}</p>{/if}
{#if doc}
  <fieldset disabled={busy}>
    <div class="bar">
      <input
        type="search"
        placeholder={t('ruleSearch')}
        aria-label={t('ruleSearch')}
        bind:value={query}
        disabled={!list}
      />
      <button aria-pressed={list} onclick={() => mode(true)}>{t('ruleList')}</button>
      <button aria-pressed={!list} onclick={() => mode(false)}>{t('ruleText')}</button>
      <button
        class="add"
        onclick={() => {
          start(area);
        }}
      >
        + {t('ruleAdd')}
      </button>
    </div>
    {#if list}
      <div class="row head">
        <span>{t('ruleLabel')}</span><span>{t('ruleMatches')}</span><span>{t('ruleActive')}</span>
      </div>
      {#each scopes as scope}
        <div class="bar heading">
          <strong>{scopeName(scope)}</strong>
          {#if !scope}<label>
              {t('ruleUse', { site: sites[site] })}
              <input
                disabled={dirty}
                type="checkbox"
                checked={doc.globals[site]}
                onchange={(e) =>
                  save({ kind: 'globals', site, enabled: pendingSwitch(e.currentTarget) })}
              />
            </label>{/if}
          <button aria-label={t('ruleAdd') + ' · ' + scopeName(scope)} onclick={() => start(scope)}>
            +
          </button>
        </div>
        {#each doc.rows.filter((r) => r.scope === scope && r.text
              .toLowerCase()
              .includes(query.toLowerCase())) as row (row.id)}
          <div class="row">
            <button class="name" id={'rule-' + row.id} onclick={() => start(scope, row)}>
              {row.text}
              {#if row.duplicate}<small>{t('ruleDuplicate')}</small>{/if}
            </button>
            <span>{row.count ?? '—'}</span>
            <div class="switches">
              {#if !scope}
                <input
                  type="checkbox"
                  disabled={dirty || !doc.globals[site]}
                  title={t('ruleUse', { site: sites[site] })}
                  aria-label={t('ruleUse', { site: sites[site] }) + ' ' + row.text}
                  checked={!row.except.includes(site)}
                  onchange={(e) =>
                    save({
                      kind: 'except',
                      site,
                      id: row.id,
                      excluded: !pendingSwitch(e.currentTarget),
                    })}
                />
              {/if}
              <input
                role="switch"
                type="checkbox"
                disabled={dirty}
                aria-label={t('ruleActive') + ' ' + row.text}
                checked={row.enabled}
                onchange={(e) =>
                  save({ kind: 'enabled', id: row.id, enabled: pendingSwitch(e.currentTarget) })}
              />
            </div>
          </div>
        {/each}
      {/each}
    {/if}
    {#if line || !list}
      <p>{scopeName(area)} · {t('ruleHint')}</p>
      {#if line}
        <input
          id="rule-input"
          aria-label={t('ruleLabel')}
          {value}
          oninput={(e) => {
            value = e.currentTarget.value;
            validate(replaceLine(source, line, value));
          }}
        />
      {:else}
        <textarea
          rows="9"
          spellcheck="false"
          aria-label={scopeName(area)}
          value={draft ?? source}
          oninput={(e) => validate(e.currentTarget.value)}></textarea>
      {/if}
      <div class="bar">
        <button class="add" disabled={!dirty || !!problem} onclick={apply}>
          {t('ruleApply')}
        </button><button onclick={reset}>{t('ruleCancel')}</button>
        {#if problem}<span role="alert">{problem}</span>{/if}
      </div>
    {/if}
    <p>{t('ruleCount', { site: doc.site ? sites[doc.site] : '—', summary: summary(doc) })}</p>
    <div class="bar">
      <select
        aria-label={t('ruleEditing')}
        value={area}
        onchange={(e) => {
          const el = e.currentTarget;
          if (leave()) area = el.value as Scope;
          else el.value = area;
        }}
      >
        {#each scopes as s}<option value={s}>{scopeName(s)}</option>{/each}
      </select>
      <button
        disabled={!!line}
        onclick={() =>
          guard(async () => {
            imported = (await api.importRules()).text ?? undefined;
          })}
      >
        {t('ruleImport')}
      </button>
      <button
        onclick={() =>
          guard(async () => {
            await api.exportRules(area, doc!.revision);
          })}
      >
        {t('ruleExport')}
      </button>
      {#if !problem && !dirty}<small>{t('ruleNoErrors')}</small>{/if}
    </div>
    <small>{t('ruleFormat')}</small>
    {#if imported !== undefined}
      <textarea readonly aria-label={t('ruleImport')} value={imported}></textarea>
      <div class="bar">
        <button onclick={() => transfer(false)}>{t('ruleAppend')}</button><button
          onclick={() => transfer(true)}
        >
          {t('ruleReplace')}
        </button><button onclick={() => (imported = undefined)}>{t('ruleCancel')}</button>
      </div>
    {/if}
    <p>{t('ruleReset')}</p>
    <div class="bar">
      {#each ['search', 'site', 'restart'] as const as key}
        <label>
          <input
            type="checkbox"
            checked={preferences[`reset_${key}`] ?? true}
            onchange={(e) => resets(key, pendingSwitch(e.currentTarget))}
          />{t(key === 'search' ? 'ruleNew' : key === 'site' ? 'ruleSite' : 'ruleRestart')}
        </label>
      {/each}
    </div>
  </fieldset>
{/if}

<style>
  fieldset {
    padding: 0;
    margin: 0;
    border: 0;
    min-width: 0;
  }
  .bar,
  .switches,
  label {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-wrap: wrap;
  }
  .bar {
    margin: 0.65rem 0;
  }
  input,
  textarea,
  button,
  select {
    font: inherit;
    color: inherit;
    background: var(--surface-active);
    border: 0;
    border-radius: var(--radius-sm);
    min-height: var(--control-height);
    padding: 0.35rem 0.65rem;
    min-width: 0;
  }
  textarea,
  #rule-input {
    width: 100%;
    font-family: monospace;
  }
  input[type='search'],
  strong {
    flex: 1;
  }
  input[type='checkbox'] {
    accent-color: var(--accent);
    min-height: 0;
  }
  [role='switch'] {
    appearance: none;
    width: 2.1rem;
    height: 1.15rem;
    border-radius: 1rem;
    background: var(--scroll);
    padding: 2px;
    cursor: pointer;
  }
  [role='switch']:before {
    display: block;
    content: '';
    height: 0.9rem;
    width: 0.9rem;
    border-radius: 50%;
    background: var(--canvas);
  }
  [role='switch']:checked {
    background: var(--accent);
  }
  [role='switch']:checked:before {
    margin-left: auto;
  }
  .row {
    display: grid;
    align-items: center;
    grid-template-columns: minmax(0, 1fr) 5rem 5rem;
    min-height: 2.5rem;
    border-bottom: 1px solid var(--border);
    text-align: center;
  }
  .switches {
    justify-content: end;
  }
  .heading {
    background: var(--canvas);
    padding: 0.3rem 0.5rem;
    margin: 0;
  }
  .head,
  small,
  p {
    color: var(--muted);
  }
  .head span:first-child,
  .name {
    text-align: left;
  }
  .name {
    background: transparent;
    overflow-wrap: anywhere;
  }
  button:hover,
  .name:focus-visible,
  button[aria-pressed='true'] {
    color: var(--accent);
  }
  button.add {
    background: var(--accent);
    color: var(--canvas);
    font-weight: 600;
  }
  :disabled {
    opacity: 0.6;
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
