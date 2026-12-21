export type Site = 'gelbooru' | 'danbooru' | 'yande.re';
export type Rating = 'safe' | 'general' | 'sensitive' | 'questionable' | 'explicit';
export type Ratings = 'default' | readonly Rating[];
export type PostId = { site: Site; number: string };
export type SavedFile = { path: string; bytes_written: string };

export type BridgeError =
  | { code: 'limit_exceeded'; maximum: number }
  | { code: 'rate_limited'; retry_after_ms: number | null }
  | { code: 'metadata_failed'; saved_file: SavedFile }
  | {
      code:
        | 'invalid_arguments'
        | 'unavailable'
        | 'unknown_site'
        | 'credentials_required'
        | 'invalid_credentials'
        | 'credential_store'
        | 'site_required'
        | 'stale'
        | 'unknown_selection'
        | 'unknown_job'
        | 'invalid_job_state'
        | 'post_active'
        | 'access_denied'
        | 'transport'
        | 'provider_failed'
        | 'missing_original_url'
        | 'original_failed'
        | 'invalid_folder'
        | 'file_failed'
        | 'cancelled'
        | 'download_failed'
        | 'thumbnail_failed'
        | 'unsupported_image'
        | 'preview_capacity';
    };

export type SearchPost = {
  selection: string;
  post: PostId;
  rating: Rating;
  tags: string[];
  has_preview: boolean;
  has_original: boolean;
};
export type Page = {
  posts: SearchPost[];
  skipped: { number: string | null; reason: 'unknown_rating'; rating_code: string }[];
  has_next: boolean;
};
type Failed = { status: 'failed'; error: BridgeError };
export type Suggestions =
  | { status: 'pending' }
  | Failed
  | { status: 'ready'; items: { name: string; post_count: string | null }[] };
export type Card = {
  selection: string;
  post: PostId;
  state:
    | { status: 'queued' | 'loading' | 'missing_preview' }
    | Failed
    | { status: 'ready'; uri: string };
  cache_errors: ('read' | 'write')[];
};
export type Job = {
  job_id: string;
  post: PostId;
  attempt: number;
  bytes_written: string;
  total_bytes: string | null;
  saved_file: SavedFile | null;
  state:
    | { status: 'queued' | 'running' | 'cancelling' | 'cancelled' | 'succeeded' }
    | Failed
    | { status: 'waiting_retry'; retry_after_ms: number };
};

export type Folder = { path: string | null; is_default: boolean };
export type WindowEvent = { kind: 'disconnected' } | { kind: 'revoked'; grant: string };
export type WireUpdate =
  Update | { kind: 'invalidated'; context: string; ratings: Ratings } | { kind: 'disconnected' };
export type Update =
  | { kind: 'sample'; context: string; revision: number; selection: string; uri: string | null }
  | { kind: 'confirm_quit' }
  | { kind: 'queue'; jobs: Job[] }
  | { kind: 'suggestions'; context: string; revision: number; state: Suggestions }
  | { kind: 'thumbnails'; context: string; revision: number; cards: Card[] };

export type Context = { context: string; ratings: Ratings };
export type Policy = { ratings: Ratings; revision: string };
export type Resumed = Context & {
  tab: string;
  tabs: string[];
  private: boolean;
  posts: SearchPost[];
  after: number | null;
  revision: number;
};
type Operations = {
  resume: [{}, Resumed];
  new_tab: [{ private: boolean }, Resumed];
  activate: [{ tab: string }, Resumed];
  unload: [{ tab: string }, null];
  drop_tab: [{ tab: string }, null];
  grant_view: [{ selection: string }, null];
  policy: [{ site: Site }, Policy];
  change_policy: [{ site: Site; revision: string; ratings: Ratings }, Policy];
  view: [{}, { post: PostId; grant: string }];
  open: [{ site: Site }, Context];
  save_gelbooru: [{ user_id: string; api_key: string }, Context];
  close: [{}, Context];
  ratings: [{}, Context];
  set_ratings: [{ ratings: Ratings }, Context];
  suggest: [{ revision: number; prefix: string; limit?: number }, null];
  search: [{ context: string; revision: number; tags: string[]; page: number; size: number }, Page];
  load_more: [{ context: string; revision: number; after: number }, Page];
  visible: [{ revision: number; selections: string[]; focus?: string }, null];
  folder: [{}, Folder];
  select_folder: [{}, Folder];
  default_folder: [{}, Folder];
  cancel_and_quit: [{}, null];
  keep_running: [{}, null];
  download: [{ selection: string }, { post: PostId; file: SavedFile }];
  enqueue: [{ selection: string }, { job_id: string }];
  jobs: [{}, { jobs: Job[] }];
  cancel: [{ job_id: string }, { status: 'requested' | 'too_late' }];
  retry: [{ job_id: string }, { job_id: string }];
  disconnect: [{}, null];
};
export type Op = keyof Operations;
export type Command<K extends Op = Op> = { [P in K]: { op: P } & Operations[P][0] }[K];
export type Reply<K extends Op> = Operations[K][1];
