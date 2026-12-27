export type Entry = {
  time_ms: number;
  level: string;
  source: string;
  operation: string;
  reason: string;
  status: number | null;
  retry_seconds: number | null;
  count?: number;
};
export type Inventory = {
  rows: { class: string; path: string | null; bytes: string | null }[];
  images: string | null;
  revision: string;
  cache: { days: number; mib: number };
};
type Folder = 'metadata' | 'cache' | 'downloads';
export type ServiceAction =
  | { kind: 'favorites'; site: string }
  | { kind: 'remove_favorite'; site: string; tag: string }
  | {
      kind:
        | 'inventory'
        | 'logs'
        | 'clear_logs'
        | 'diagnostics'
        | 'export_settings'
        | 'version'
        | 'github'
        | 'issue'
        | 'restore'
        | 'backup'
        | 'expire'
        | 'compact'
        | 'clear_cache'
        | 'clear_named'
        | 'clear_thumbnails';
    }
  | { kind: 'open_folder'; class: Folder | 'images' | 'settings' }
  | { kind: 'move'; class: Folder }
  | { kind: 'policy'; cache: Inventory['cache']; revision: string }
  | { kind: 'export_report'; token: string };
export type Report = { text: string; token: string };
export type ServiceReply<K> = K extends 'favorites'
  ? { tags: string[] }
  : K extends 'logs' | 'clear_logs'
    ? { entries: Entry[] }
    : K extends 'diagnostics'
      ? Report
      : K extends 'inventory'
        ? Inventory
        : K extends 'version'
          ? { version: string }
          : null;
export type Service = <A extends ServiceAction>(action: A) => Promise<ServiceReply<A['kind']>>;
