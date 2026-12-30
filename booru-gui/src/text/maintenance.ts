import { t } from './catalog';

export const logText = {
  logs: 'Logs',
  diagnostics: 'Diagnostics',
  metrics: 'RAM (PSS), disk cache, HTTP requests, system and versions',
  search: 'Search messages',
  all: 'All levels',
  sources: 'All subsystems',
  pause: 'Pause auto-scroll',
  clear: 'Clear log',
  confirm: 'Clear all events in memory?',
  preview: 'Refresh preview',
  save: 'Export snapshot',
  copy: 'Copy',
  copied: 'Copied',
  memory: 'In memory only · up to 5,000 events or 4 MiB',
  empty: 'No matching events',
  safe: 'Preview includes all retained events. Nothing is sent automatically.',
  failed: 'Could not complete the operation.',
  wait: 'Loading…',
};
export const storageText = {
  storage: 'Storage',
  usage: 'Locations and usage',
  refresh: 'Refresh',
  open: 'Open folder',
  openUnavailable: t('bridge.folder_unavailable'),
  move: 'Move…',
  unknown: 'Unavailable',
  memory: 'Memory only',
  included: 'Included above',
  images: 'Default destination for new downloads',
  limit: 'Cache limit (MiB)',
  ttl: 'New thumbnail lifetime (days)',
  apply: 'Apply limits',
  policy: 'Lowering the limit can evict cached entries. Existing expiry dates stay unchanged.',
  confirm: 'Continue with this change?',
  backup: 'Create backup…',
  restore: 'Restore to new profile…',
  restart:
    'Choose a parent folder for a new directory. Maintenance restarts boorur. Finish downloads first. Move keeps the original files. Metadata moves together with history and saved tabs.',
  contents:
    'Backups contain settings, rules, favorite tags, bookmarks, metadata and managed downloads. Copy external downloads separately. Backups exclude credentials, search history, tabs, caches and logs.',
  restoreHelp:
    'To restore, select a backup and then a destination parent. The restored profile stays separate. Your current profile remains active.',
  busy: 'Finish active downloads before maintenance.',
  folder: 'Choose a writable folder without an existing destination of the same name.',
  clean: 'Cache maintenance',
  cleanHelp:
    'Clearing the cache keeps bookmarks and downloaded images. Compact to return unused space to the system.',
};
export const cacheActions = {
  clear_thumbnails: 'Clear thumbnails',
  clear_named: 'Clear named data',
  expire: 'Remove expired',
  clear_cache: 'Clear entire cache',
  compact: 'Compact database',
};
export const usageNames: Record<string, string> = {
  Metadata: 'Metadata and bookmarks',
  Bookmarks: 'Bookmark thumbnails',
  Downloads: 'Managed downloads',
  Settings: 'Settings and rules',
  History: 'History and favorite tags',
  TabState: 'Saved tabs',
  CacheDatabase: 'Disk cache',
  Thumbnails: 'Cached thumbnails',
  NamedCache: 'Named cache entries',
  Logs: 'Logs',
};
export const otherText = {
  search: 'Search',
  suggestions: 'Show tag suggestions while typing',
  favorites: 'Favorite tags',
  remove: 'Remove',
  confirm: 'Remove this favorite tag?',
  none: 'No favorite tags for this site.',
  private:
    'Private tabs skip search history, session restore and persistent app cache. Explicit downloads and bookmarks are kept. Child tabs inherit privacy.',
  about: 'About',
  github: 'GitHub',
  issue: 'Report a bug',
  manual: 'Attach a reviewed diagnostic report manually if needed.',
  export: 'Export settings…',
  help: 'Includes themes, shortcuts, layout and templates. Excludes accounts, local paths, site policies, history and lists.',
};
