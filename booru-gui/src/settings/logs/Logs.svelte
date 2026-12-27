<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { Service, Entry, Report } from '../../bridge/service';
  import { logText as t } from '../../text/maintenance';
  let { service }: { service: Service } = $props();
  let data = $state.raw<Entry[]>([]),
    query = $state(''),
    level = $state(''),
    source = $state(''),
    paused = $state(false),
    diagnostics = $state(false),
    report = $state.raw<Report>(),
    error = $state(''),
    busy = $state(false),
    output = $state<HTMLTextAreaElement>();
  let sources = $derived([...new Set(data.map((e) => e.source))].sort());
  let lines = $derived(
    data
      .filter((e) => (!level || level === e.level) && (!source || source === e.source))
      .map((e) =>
        [
          new Date(e.time_ms).toLocaleTimeString(),
          e.level,
          e.source,
          e.operation !== e.source && e.operation,
          e.reason,
          e.count,
          e.status && 'HTTP ' + e.status,
          e.retry_seconds !== null ? e.retry_seconds + ' s' : '',
        ]
          .filter(
            (value) => value !== false && value !== undefined && value !== null && value !== '',
          )
          .join(' · '),
      )
      .filter((s) => s.toLowerCase().includes(query.toLowerCase()))
      .join('\n'),
  );
  async function run(kind: 'logs' | 'clear_logs' | 'diagnostics' | 'export_report') {
    if (busy) return;
    busy = true;
    error = '';
    try {
      if (kind === 'diagnostics') report = await service({ kind });
      else if (kind === 'export_report' && report) await service({ kind, token: report.token });
      else if (kind === 'logs' || kind === 'clear_logs') {
        data = (await service({ kind })).entries;
        await tick();
        if (!paused && output) output.scrollTop = output.scrollHeight;
      }
    } catch {
      error = t.failed;
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void run('logs');
    const timer = setInterval(() => {
      if (!diagnostics && !document.hidden) void run('logs');
    }, 1500);
    return () => clearInterval(timer);
  });
</script>

<div class="bar">
  <button aria-pressed={!diagnostics} onclick={() => (diagnostics = false)}>{t.logs}</button>
  <button
    disabled={busy}
    aria-pressed={diagnostics}
    onclick={() => {
      diagnostics = true;
      void run('diagnostics');
    }}
  >
    {t.diagnostics}
  </button>
</div>
{#if error}<p role="alert">{error}</p>{/if}
{#if diagnostics}
  <p>{t.metrics}</p>
  <p>{t.safe}</p>
  <div class="bar">
    <button disabled={busy} onclick={() => run('diagnostics')}>{t.preview}</button><button
      disabled={busy || !report}
      onclick={() => run('export_report')}
    >
      {t.save}
    </button>
  </div>
  <textarea aria-label={t.diagnostics} readonly value={report?.text ?? t.wait}></textarea>
{:else}
  <p>{t.memory}</p>
  <div class="bar">
    <input type="search" aria-label={t.search} placeholder={t.search} bind:value={query} />
    <select aria-label={t.all} bind:value={level}>
      <option value="">
        {t.all}
      </option>{#each ['ERROR', 'WARN', 'INFO', 'DEBUG', 'TRACE'] as item}<option>
          {item}
        </option>{/each}
    </select>
    <select aria-label={t.sources} bind:value={source}>
      <option value="">{t.sources}</option>{#each sources as item}<option>{item}</option>{/each}
    </select>
  </div>
  <textarea aria-label={t.logs} readonly bind:this={output} value={lines || t.empty}></textarea>
  <div class="bar">
    <label><input type="checkbox" bind:checked={paused} />{t.pause}</label><button
      disabled={busy}
      onclick={() => {
        if (confirm(t.confirm)) {
          source = '';
          report = undefined;
          void run('clear_logs');
        }
      }}
    >
      {t.clear}
    </button>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
  button[aria-pressed='true'] {
    color: var(--accent);
    border-color: var(--accent);
  }
  textarea {
    display: block;
    width: 100%;
    height: 46vh;
    resize: vertical;
    white-space: pre;
    overflow: auto;
    background: var(--canvas);
    color: var(--text);
    border: 1px solid var(--border);
    padding: var(--space-3);
    font: var(--text-sm)/1.6 monospace;
    margin: var(--space-3) 0;
  }
  p {
    color: var(--muted);
  }
</style>
