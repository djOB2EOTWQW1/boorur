<script lang="ts">
  import { t } from '../text/catalog';
  import { logText as labels } from '../text/maintenance';
  import type { BridgeError } from '../bridge/types';
  import { safeText } from './details';
  let {
    error,
    time,
    source,
    extra = '',
  }: { error: BridgeError; time?: number; source: string; extra?: string } = $props();
  const first = Date.now();
  let text = $derived(safeText(error, time ?? error.details?.time_ms ?? first, source) + extra);
  let status = $state('');
  function copy() {
    const box = document.createElement('textarea');
    const prior = document.activeElement;
    box.value = text;
    document.body.append(box);
    box.select();
    try {
      status = document.execCommand('copy') ? labels.copied : labels.failed;
    } catch {
      status = labels.failed;
    } finally {
      box.remove();
      if (prior instanceof HTMLElement) prior.focus({ preventScroll: true });
    }
  }
</script>

<details>
  <summary>{t('errorDetails')}</summary><span>{text}</span>
  <button onclick={copy}>{labels.copy}</button> <small role="status">{status}</small>
</details>

<style>
  details {
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
    user-select: text;
  }
  summary {
    cursor: pointer;
    color: var(--accent);
  }
</style>
