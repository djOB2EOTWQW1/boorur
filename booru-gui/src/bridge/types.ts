export type Availability =
  | 'available'
  | 'unsupported_platform'
  | 'missing_libmpv'
  | 'missing_external_mpv'
  | 'memory_measurement_unavailable';

export type Capabilities = Readonly<{
  viewer: Availability;
  detached_viewer: Availability;
  video: Availability;
  animation: Availability;
  inline_playback: Availability;
  external_player: Availability;
  open_saved: Availability;
  open_folder: Availability;
  open_link: Availability;
  copy_post: Availability;
  memory: Availability;
}>;

export type Connection = { client: string; context: string; capabilities: Capabilities };

export type Site = 'gelbooru' | 'danbooru' | 'yande.re';
export type Rating = 'safe' | 'general' | 'sensitive' | 'questionable' | 'explicit';
export type Ratings = 'default' | readonly Rating[];
export type PostId = { site: Site; number: string };
export type SavedFile = { path: string; bytes_written: string };

export type BridgeError = { details?: import('./service').Entry } & (
  | { code: 'command_unavailable'; reason: Exclude<Availability, 'available'> }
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
        | 'invalid_template'
        | 'directory_required'
        | 'open_failed'
        | 'clipboard_busy'
        | 'clipboard_empty'
        | 'clipboard_failed'
        | 'file_changed'
        | 'file_failed'
        | 'cleanup_failed'
        | 'write_failed'
        | 'cancelled'
        | 'download_failed'
        | 'thumbnail_failed'
        | 'unsupported_image'
        | 'preview_capacity';
    }
);

export type Category = 'artist' | 'character' | 'copyright' | 'general' | 'meta' | 'other';
export type TagInfo = { name: string; category: Category | null };
export type DisplayOptions = {
  layout: number;
  card_size: number | null;
  image_height: number | null;
  pinned: boolean;
  wrap_tags: boolean;
  image_collapsed: boolean;
  info_collapsed: boolean;
};
export type SearchPost = {
  playback_kind?: 'video' | 'animation' | null;
  returned?: boolean;
  selection: string;
  post: PostId;
  rating: Rating;
  tags: TagInfo[];
  media?: {
    width: number | null;
    height: number | null;
    size: string | null;
    format: string | null;
    kind: 'image' | 'animation' | 'video' | null;
  };
  has_preview: boolean;
  has_original: boolean;
  has_sample?: boolean;
};
export type Page = {
  token?: string;
  selection_scope?: string;
  shown?: boolean;
  hidden?: number;
  posts: SearchPost[];
  skipped: { number: string | null; reason: 'unknown_rating'; rating_code: string }[];
  has_next: boolean;
};
type Failed = { status: 'failed'; error: BridgeError };
export type Suggestions =
  | { status: 'pending' }
  | Failed
  | {
      status: 'ready';
      items: { name: string; category?: Category | null; post_count: string | null }[];
    };
export type Card = {
  selection: string;
  post: PostId;
  state:
    | { status: 'queued' | 'loading' | 'missing_preview' }
    | Failed
    | { status: 'ready'; uri: string };
  cache_errors: ('read' | 'write')[];
};
export type Quality = 'original' | 'sample';
export type PanelPreviewQuality = 'thumbnail' | 'sample' | 'original';
export type Job = {
  quality: Quality;
  job_id: string;
  post: PostId;
  attempt: number;
  bytes_written: string;
  total_bytes: string | null;
  saved_file: SavedFile | null;
  can_add_to_library?: boolean;
  state:
    | { status: 'queued' | 'running' | 'cancelling' | 'cancelled' | 'succeeded' }
    | (Failed & {
        diagnostic?: {
          source: string;
          code: string;
          http: number | null;
          time: number | null;
          retry_after_ms: number | null;
        };
      })
    | { status: 'waiting_retry'; retry_after_ms: number };
};

export type Startup = 'fresh_feed' | 'empty' | 'restore_session' | 'bookmarks';
export type Theme = 'A1' | 'B1';
export type InterfaceScale = 75 | 100 | 125 | 150;
export type HistoryPolicy = 'never' | 'session' | 'days_7' | 'days_30' | 'days_90' | 'forever';
export type SitePolicy = {
  effective: readonly Rating[];
  inherits: boolean;
  supported: readonly Rating[];
};
export type Profile = { name: string; bindings: Record<string, string[]> };
export type Skin = {
  name: string;
  colors: string[];
  size: number;
  system: boolean;
  density: number;
  gap: number;
  scroll: number;
};
export type Personalization = {
  version: number;
  profiles: Profile[];
  active: number;
  themes: Skin[];
  selected: number | null;
  layout: Record<string, string[]>;
};
export type Preferences = {
  suggestions?: boolean;
  personalization?: Personalization;
  revision: string;
  reset_site?: boolean;
  reset_restart?: boolean;
  reset_search?: boolean;
  language: Language;
  default_site: Site;
  startup: Startup;
  unload_minutes?: number | null;
  unload_mib?: number | null;
  theme: Theme;
  interface_scale: InterfaceScale;
  color_transitions: boolean;
  history: HistoryPolicy;
  history_unavailable: boolean;
  welcome_completed: boolean;
  download_folder: string | null;
  system_folder: boolean;
  download_quality: Quality;
  panel_preview_quality: PanelPreviewQuality;
  playback: {
    video: boolean[];
    animation: boolean[];
    mute: boolean;
    volume: number;
    repeat: boolean;
    remember: boolean;
    minimize: boolean;
    controls: boolean;
    cache: number;
    external: boolean;
  };
  viewer: { quality: 'on_demand' | 'sample_first' | 'original'; swap: boolean; pin: boolean };
  bookmark_original: boolean;
  download_folders: string[];
  download_filename: string;
  active_site: Site | null;
  sites: Record<Site, SitePolicy>;
};
export type FolderChoice = { token: string; path: string };
export type Language = 'en' | 'ru';

export type PreferenceEdit =
  | { kind: 'language'; language: Language }
  | { kind: 'suggestions'; enabled: boolean }
  | { kind: 'personalize'; value: Personalization }
  | { kind: 'reset_personalization' }
  | { kind: 'resets'; site: boolean; restart: boolean; search: boolean }
  | { kind: 'default_site'; site: Site }
  | { kind: 'unload'; minutes: number | null; mib: number | null }
  | { kind: 'playback'; playback: Preferences['playback'] }
  | { kind: 'viewer'; viewer: Preferences['viewer'] }
  | { kind: 'panel_preview_quality'; quality: PanelPreviewQuality }
  | { kind: 'bookmark_original'; enabled: boolean }
  | { kind: 'startup'; mode: Startup }
  | { kind: 'theme'; theme: Theme }
  | { kind: 'interface_scale'; scale: InterfaceScale }
  | { kind: 'color_transitions'; enabled: boolean }
  | { kind: 'history'; policy: HistoryPolicy; confirm_prune: boolean }
  | { kind: 'ratings'; site: Site; ratings: Ratings }
  | { kind: 'reset_folder' }
  | { kind: 'download_scheme'; quality: Quality; folders: string[]; filename: string }
  | { kind: 'download_folder'; folder_token: string }
  | { kind: 'reset_appearance' }
  | {
      kind: 'welcome';
      language?: Language;
      site: Site;
      theme?: Theme;
      interface_scale?: InterfaceScale;
      history?: HistoryPolicy;
      confirm_prune: boolean;
      ratings?: Ratings;
      folder_token?: string;
    };
type PreferencesEvent = { kind: 'preferences'; preferences: Preferences };
export type WindowEvent =
  | { kind: 'rule_counts' | 'locate_rule' }
  | { kind: 'disconnected' }
  | { kind: 'revoked'; grant: string }
  | PreferencesEvent;
export type WireUpdate =
  | Update
  | { kind: 'invalidated'; context: string; ratings: Ratings; refresh?: boolean }
  | { kind: 'disconnected' };
export type Update =
  | {
      kind: 'viewer_action';
      revision: number;
      selection: string;
      action: string;
      detached: boolean;
    }
  | { kind: 'filtered'; context: string }
  | PreferencesEvent
  | { kind: 'switch_site'; site: Site }
  | { kind: 'account_saved' }
  | {
      kind: 'sample';
      context: string;
      revision: number;
      selection: string;
      uri: string | null;
      pending?: boolean;
    }
  | { kind: 'save_failed' }
  | { kind: 'confirm_quit' }
  | { kind: 'queue'; jobs: Job[] }
  | { kind: 'suggestions'; context: string; revision: number; state: Suggestions }
  | { kind: 'thumbnails'; context: string; revision: number; cards: Card[] };

export type Context = { context: string; ratings: Ratings };
export type Policy = { ratings: Ratings; revision: string };
export type Entry = {
  key: string;
  site: Site | null;
  tags: string[];
  pending: boolean;
  unloaded: boolean;
};
export type Resumed = Context & {
  display: DisplayOptions;
  token: string;
  selection_scope: string;
  shown: boolean;
  hidden_selection: boolean;
  hidden: number;
  entries: Entry[];
  anchor: string | null;
  offset: number;
  width: number | null;
  selected: string | null;
  opened: boolean;
  tab: string;
  tabs: string[];
  posts: SearchPost[];
  after: number | null;
  revision: number;
};
export type Scope = Site | '';
export type RuleRow = {
  id: string;
  scope: Scope;
  text: string;
  line: number;
  enabled: boolean;
  duplicate: boolean;
  except: Site[];
  count: number | null;
};
export type Rules = {
  revision: string;
  texts: Record<Scope, string>;
  globals: Record<Site, boolean>;
  rows: RuleRow[];
  site: Site | null;
  total: number | null;
  matched: number;
};
export type RuleEdit =
  | { kind: 'text'; scope: Scope; text: string; apply: boolean }
  | { kind: 'enabled'; id: string; enabled: boolean }
  | { kind: 'except'; site: Site; id: string; excluded: boolean }
  | { kind: 'globals'; site: Site; enabled: boolean };
export type Folder = { id: string; parent: string | null; name: string; count: number };
export type FolderRule = { id: string; site: Site | null; tag: string };
export type LibraryTree = {
  revision: string;
  all: number;
  unsorted: number;
  folders: Folder[];
  automatic: string[];
  rules: FolderRule[];
};
export type BookmarkDraft = LibraryTree & { members: string[]; suggested: string[] };
export type LocalPost = { key: string; tags: TagInfo[]; rating: Rating };
export type LibraryPage = LibraryTree & { posts: LocalPost[]; total: number; inspection: string };
export type BookmarkPreview = {
  selection: string;
  image: string | null;
  tags: TagInfo[];
  rating: Rating;
};
export type BookmarkEdit =
  | { kind: 'create'; parent: string | null; name: string }
  | { kind: 'rename'; id: string; name: string }
  | { kind: 'move_folder'; id: string; parent: string | null; index: number }
  | { kind: 'delete_folder'; id: string }
  | { kind: 'auto_add'; id: string; enabled: boolean }
  | ({ kind: 'rule'; enabled: boolean } & FolderRule)
  | { kind: 'cover'; id: string; key: string | null }
  | { kind: 'delete'; key: string }
  | { kind: 'move'; key: string; from: string; to: string | null }
  | { kind: 'order'; key: string; view: string; target: string };
export type LocalMediaEntry = {
  binding: string;
  id: string;
  post: PostId;
  name: string;
  path: string;
  bytes: string;
  rating: Rating;
  tags: TagInfo[];
  status: 'ready' | 'missing' | 'changed' | 'unavailable' | 'unsupported';
};
export type MediaPage = { entries: LocalMediaEntry[]; more: boolean };
export type MediaChoice = { key: string; post: PostId; path: string };
type Choices = { candidates: MediaChoice[] } | null;

type Operations = {
  local_media_remove: [
    { entries: Pick<LocalMediaEntry, 'id' | 'binding'>[]; delete_files: boolean },
    { failed: string[] } | null,
  ];
  local_media_list: [{ query: string; before?: string }, MediaPage];
  local_media_preview: [
    { id: string; binding: string },
    { key: string; uri: string; video: boolean; poster: boolean },
  ];
  local_media_release: [{ key: string }, null];
  local_media_view: [{ id: string | null }, { uri: string; video: boolean } | null];
  local_media_open: [{ id: string }, null];
  local_media_discard: [{ key: string }, null];
  local_media_scan: [{}, Choices];
  local_media_import: [{ keys: string[] }, null];
  local_media_relink: [{ id: string; key?: string }, Choices];
  local_media_add_download: [{ job_id: string }, null];
  panel_preview_decoded: [{ uri: string; success: boolean }, null];
  retry_thumbnail: [{ selection: string }, null];
  service: [
    { action: import('./service').ServiceAction },
    import('./service').ServiceReply<import('./service').ServiceAction['kind']>,
  ];
  bookmark_prepare: [{ selection: string }, BookmarkDraft];
  bookmark_save: [
    { selection: string; revision: string; folders: string[]; drafts: string[] },
    { added: boolean; download_failed: boolean },
  ];
  bookmark_list: [{ view: string; query: string; recent: boolean; offset: number }, LibraryPage];
  bookmark_keys: [{ revision: string; view: string; query: string }, { keys: string[] }];
  bookmark_remove: [
    { revision: string; view: string; query: string; keys: string[]; from_folder: boolean },
    null,
  ];
  bookmark_art: [
    { selection: string },
    { image: string | null; download: boolean; viewer: boolean },
  ];
  bookmark_inspect: [{ revision: string; key: string | null }, BookmarkPreview | null];
  bookmark_visible: [{ revision: string; keys: string[] }, { images: (string | null)[] }];
  bookmark_release: [{}, null];
  bookmark_edit: [{ revision: string; edit: BookmarkEdit }, null];
  bookmark_import: [{ revision: string }, null];
  bookmark_export: [{ revision: string }, null];
  rules: [{}, Rules];
  rule_target: [{}, { id: string | null }];
  edit_rules: [
    { revision: string; edit: RuleEdit },
    Rules | { line: number; column: number; reason: string } | { checked: true },
  ];
  transfer_style: [{ theme: boolean; document: string | null }, { text: string | null }];
  import_rules: [{}, { text: string | null }];
  export_rules: [{ scope: Scope; revision: string }, null | { text: null }];
  why: [{ selection: string }, { reasons: RuleRow[] }];
  locate_rule: [{ selection: string; id: string }, null];
  reveal: [{ token: string; shown: boolean }, null];
  preferences: [{}, { preferences: Preferences }];
  edit_preferences: [{ revision: string; edit: PreferenceEdit }, { preferences: Preferences }];
  pick_preference_folder: [{}, { choice: FolderChoice | null }];
  clear_history: [{}, null];
  close_settings: [{}, null];
  open_settings: [{}, null];
  switch_site: [{ site: Site }, null];
  resume: [{}, Resumed];
  startup_tabs: [{}, Resumed];
  duplicate_tab: [{ tab: string }, Resumed];
  reopen_tab: [{}, Resumed];
  draft_tab: [{ site: Site; tags: string[] }, { entries: Entry[] }];
  reorder: [{ keys: string[] }, null];
  search_choices: [{ context: string }, { favorites: string[]; recent: string[][] }];
  favorite_tag: [{ selection: string; tag: string }, null];
  remember: [
    { display?: DisplayOptions; anchor: string | null; offset: number; width: number },
    null,
  ];
  sweep: [{}, { tab: string | null }];
  new_tab: [{}, Resumed];
  activate: [{ tab: string }, Resumed];
  unload: [{ tab: string }, null];
  drop_tab: [{ tab: string }, { truncated: boolean }];
  viewer: [
    {
      selection: string;
      detached: boolean;
      original: boolean;
      menu: {
        items: import('../menu/image').MenuItem[];
        revision: number;
        text: ReturnType<typeof import('../menu/image').viewerText>;
      };
    },
    null,
  ];
  playback_open: [
    {
      selection: string;
      original: boolean;
      bounds: import('../video/state').Bounds;
      menu: Operations['viewer'][0]['menu'];
    },
    null,
  ];
  playback_bounds: [
    { selection: string; revision: number; bounds: import('../video/state').Bounds },
    null,
  ];
  playback_close: [{ selection: string; revision: number }, null];
  close_viewer: [{}, null];
  copy_post: [{ selection: string; field: 'id' | 'page' | 'image' | 'tags' }, null];
  grant_view: [{ selection: string }, null];
  policy: [{ site: Site }, Policy];
  change_policy: [{ site: Site; revision: string; ratings: Ratings }, Policy];
  view: [{}, { post: PostId; grant: string }];
  choose_site: [{ site: Site }, Context];
  open: [{ site: Site }, Context];
  save_gelbooru: [{ user_id: string; api_key: string }, null];
  close: [{}, Context];
  ratings: [{}, Context];
  set_ratings: [{ ratings: Ratings }, Context];
  suggest: [{ revision: number; prefix: string; limit?: number }, null];
  search: [
    {
      context: string;
      revision: number;
      tags: string[];
      page: number;
      size: number;
      record_history?: boolean;
    },
    Page,
  ];
  load_more: [{ context: string; revision: number; after: number }, Page];
  visible: [
    { retain_hidden?: boolean; revision: number; selections: string[]; focus?: string },
    null,
  ];
  template_preview: [{ folders: string[]; filename: string }, { path: string; quality: Quality }];
  open_saved: [{ job_id: string }, null];
  open_post: [{ selection: string }, null];
  save_as: [{ selection: string; permanent: boolean }, { job_id: string } | null];
  download_preview: [{ selection: string }, { path: string; quality: Quality }];
  cancel_and_quit: [{}, null];
  keep_running: [{}, null];

  enqueue: [{ selection: string }, { job_id: string }];
  enqueue_batch: [
    { token: string; selections: string[]; choose_folder: boolean },
    { added: number; active: number; unavailable: string[] } | null,
  ];
  jobs: [{}, { jobs: Job[] }];
  cancel: [{ job_id: string }, { status: 'requested' | 'too_late' }];
  retry: [{ job_id: string }, { job_id: string }];
  disconnect: [{}, null];
};
export type Op = keyof Operations;
export type Command<K extends Op = Op> = { [P in K]: { op: P } & Operations[P][0] }[K];
export type Reply<K extends Op> = Operations[K][1];
