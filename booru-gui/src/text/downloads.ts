import { t } from './catalog';
import type { Job, PostId } from '../bridge/types';
import { sites } from './search';
export const labels = {
  get downloads() {
    return t('downloads.downloads');
  },
  get download() {
    return t('downloads.download');
  },
  get again() {
    return t('downloads.again');
  },
  get back() {
    return t('downloads.back');
  },
  get change() {
    return t('downloads.change');
  },
  get reset() {
    return t('downloads.reset');
  },
  get folder() {
    return t('downloads.folder');
  },
  get folderHint() {
    return t('downloads.folderHint');
  },
  get empty() {
    return t('downloads.empty');
  },
  get retry() {
    return t('downloads.retry');
  },
  get retryMetadata() {
    return t('downloads.retryMetadata');
  },
  get cancel() {
    return t('downloads.cancel');
  },
  get finishing() {
    return t('downloads.finishing');
  },
  title: (post: PostId) => t('downloads.post', { site: sites[post.site], number: post.number }),
  statuses: {
    get queued() {
      return t('downloads.status.queued');
    },
    get running() {
      return t('downloads.status.running');
    },
    get waiting_retry() {
      return t('downloads.status.waiting_retry');
    },
    get cancelling() {
      return t('downloads.status.cancelling');
    },
    get cancelled() {
      return t('downloads.status.cancelled');
    },
    get succeeded() {
      return t('downloads.status.succeeded');
    },
    get failed() {
      return t('downloads.status.failed');
    },
  } satisfies Record<Job['state']['status'], string>,
  get saving() {
    return t('downloads.saving');
  },
  get saved() {
    return t('downloads.saved');
  },
  attempt: (n: number) => t('downloads.attempt', { count: n }),
  count: (n: number, m: number) => t('downloads.count', { active: n, failed: m }),
  get close() {
    return t('downloads.close');
  },
  get resize() {
    return t('downloads.resize');
  },
  get tags() {
    return t('downloads.tags');
  },
  get missing() {
    return t('downloads.missing');
  },
  get confirm() {
    return t('downloads.confirm');
  },
  get keep() {
    return t('downloads.keep');
  },
  get quit() {
    return t('downloads.quit');
  },
  get prompt() {
    return t('downloads.prompt');
  },
};
