import type { BridgeError } from '../bridge/types';
export function safeText(error: BridgeError, time: number, source: string) {
  const d = error.details;
  return [
    new Date(time || d?.time_ms || 0).toISOString(),
    d?.source ?? source,
    d?.operation,
    d?.reason ?? error.code,
    d?.status ? 'HTTP ' + d.status : null,
    d?.retry_seconds != null ? 'Retry-After ' + d.retry_seconds + ' s' : null,
  ]
    .filter(Boolean)
    .join(' · ');
}
