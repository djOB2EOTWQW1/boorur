import type { Job, PostId } from '../bridge/types';

export function active(job: Job) {
  return !['cancelled', 'failed', 'succeeded'].includes(job.state.status);
}

export function forPost(jobs: Job[], post: PostId) {
  let latest: Job | undefined;
  for (const job of jobs) {
    if (job.post.site !== post.site || job.post.number !== post.number) continue;
    if (active(job)) return job;
    latest = job;
  }
  return latest;
}

export function action(job: Job) {
  switch (job.state.status) {
    case 'running':
    case 'waiting_retry':
    case 'queued':
      return 'cancel';
    case 'cancelled':
    case 'failed':
      return job.saved_file ? 'retryMetadata' : 'retry';
  }
}

export function percent(job: Job) {
  const total = BigInt(job.total_bytes ?? '0');
  if (total <= 0n) return;
  return Math.min(100, Number((BigInt(job.bytes_written) * 100n) / total));
}

export function size(value: string) {
  const bytes = BigInt(value);
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB', 'EiB'];
  let scale = 1n,
    i = 0;
  while (bytes >= scale * 1024n) {
    scale *= 1024n;
    i++;
  }
  const tenth = (bytes * 10n + scale / 2n) / scale;
  return Number(tenth) / 10 + ' ' + units[i];
}
