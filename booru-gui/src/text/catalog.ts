type PluralMessage = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };
type Message = string | PluralMessage;
type Parameters = Readonly<Record<string, string | number>>;

export const english = {
  next: 'Next suggestion',
  previous: 'Previous suggestion',
  accept: 'Accept suggestion',
  dismiss: 'Dismiss suggestions',
  submit: 'Search',
  title: 'boorur',
  toggleFullscreen: 'Toggle fullscreen',
  'search.yande.re': 'yande.re',
  'search.danbooru': 'Danbooru',
  'search.gelbooru': 'Gelbooru',
  'search.safe': 'Safe',
  'search.general': 'General',
  'search.sensitive': 'Sensitive',
  'search.questionable': 'Questionable',
  'search.explicit': 'Explicit',
  'search.site': 'Site',
  'search.commands': 'Application menu',
  'search.account': 'Gelbooru account',
  'search.userId': 'User ID',
  'search.apiKey': 'API key',
  'search.accountHint':
    'Find both values in Gelbooru’s Account Options under API Access Credentials. They will be checked with Gelbooru and saved in your system keyring.',
  'search.saveAccount': 'Verify and save',
  'search.verifying': 'Verifying…',
  'search.cancel': 'Cancel',
  'search.ratings': 'Ratings',
  'search.defaults': 'Reset',
  'search.tags': 'Tags',
  'search.placeholder': 'Search tags…',
  'search.suggestions': 'Tag suggestions',
  'search.hint': 'Separate tags with spaces',
  'search.empty': 'No posts found.',
  'search.none': 'Select a rating to see posts.',
  'search.loading': 'Loading…',
  'search.end': 'End of results',
  'search.retry': 'Retry',
  'search.more': 'Load more',
  'search.missing': 'No preview',
  'search.broken': 'Preview unavailable',
  'search.cache': 'Preview cache unavailable',
  'search.results': 'Search results',
  'search.fullscreen': 'Fullscreen',
  'search.noNew': 'No new matches on this page.',
  'bridge.invalid_arguments': 'Check the request parameters.',
  'bridge.unavailable': 'Could not start the application service.',
  'bridge.credentials_required': 'Set up your Gelbooru account to search.',
  'bridge.invalid_credentials': 'Check the Gelbooru user ID and API key.',
  'bridge.credential_store': 'Could not access the system keyring. Unlock it and try again.',
  'bridge.unknown_site': 'This site is not supported.',
  'bridge.site_required': 'Choose a site first.',
  'bridge.stale': 'This request is out of date.',
  'bridge.unknown_selection': 'This post is no longer on the current page.',
  'bridge.unknown_job': 'This download no longer exists.',
  'bridge.invalid_job_state': 'This download cannot be retried now.',
  'bridge.post_active': 'This post is already downloading.',
  'bridge.limit_exceeded': 'The request exceeds a site limit.',
  'bridge.rate_limited': 'The site asked us to wait before trying again.',
  'bridge.access_denied': 'Access denied.',
  'bridge.transport': 'Could not reach the site.',
  'bridge.provider_failed': 'The site could not complete the request.',
  'bridge.missing_original_url': 'No original file is available.',
  'bridge.original_failed': 'Could not retrieve the original file.',
  'bridge.invalid_folder': 'Choose a local folder with a valid UTF-8 path.',
  'bridge.file_failed': 'Could not save the file.',
  'bridge.metadata_failed': 'The file was saved, but its metadata could not be recorded.',
  'bridge.cancelled': 'Download cancelled.',
  'bridge.download_failed': 'The download failed.',
  'bridge.thumbnail_failed': 'Could not load the preview.',
  'bridge.unsupported_image': 'Unsupported preview format.',
  'bridge.preview_capacity': 'The preview memory or item limit was reached.',
  'downloads.downloads': 'Downloads',
  'downloads.download': 'Download',
  'downloads.again': 'Download again',
  'downloads.back': 'Back to search',
  'downloads.change': 'Change',
  'downloads.reset': 'Default',
  'downloads.folder': 'Download folder',
  'downloads.folderHint':
    'Applies to new downloads this session. Retries keep their original folder.',
  'downloads.empty': 'No downloads yet. Select a post and choose Download.',
  'downloads.retry': 'Retry',
  'downloads.retryMetadata': 'Retry metadata',
  'downloads.cancel': 'Cancel',
  'downloads.finishing': 'Finishing…',
  'downloads.status.queued': 'Queued',
  'downloads.status.running': 'Downloading',
  'downloads.status.waiting_retry': 'Waiting to retry',
  'downloads.status.cancelling': 'Cancelling…',
  'downloads.status.cancelled': 'Cancelled',
  'downloads.status.succeeded': 'Completed',
  'downloads.status.failed': 'Failed',
  'downloads.saving': 'Saving metadata…',
  'downloads.saved': 'File saved',
  'downloads.close': 'Close post',
  'downloads.resize': 'Resize post panel',
  'downloads.tags': 'Tags',
  'downloads.missing': 'No tags',
  'downloads.confirm': 'Downloads are still active',
  'downloads.keep': 'Keep downloading',
  'downloads.quit': 'Cancel and quit',
  'downloads.prompt': 'Quitting will cancel unfinished downloads. Saved files will be kept.',
  'errors.fullscreen': 'Could not change fullscreen mode.',
  'search.post': 'Post #{number} · {rating}',
  'search.count': { one: '{count} post', other: '{count} posts' },
  'search.skipped': '{count} skipped',
  'search.limit': '{message} Maximum: {maximum}.',
  'search.rateLimit': '{message} Retry in {seconds} s.',
  'downloads.post': '{site} #{number}',
  'downloads.attempt': 'Attempt {count}',
  'downloads.count': '{active} active · {failed} failed',
  toggleMenu: 'Toggle application menu',
  dismissMenu: 'Dismiss menu',
  openTagBackground: 'Open tag in a background tab',
  closePanel: 'Close panel',
  widenPanel: 'Widen panel',
  narrowPanel: 'Narrow panel',
  resetPanel: 'Reset panel width',
  selectPost: 'Select post',
  previousPost: 'Previous post',
  nextPost: 'Next post',
  enlargeCards: 'Enlarge cards',
  shrinkCards: 'Shrink cards',
  zoomIn: 'Zoom in',
  zoomOut: 'Zoom out',
  toggleVideoControls: 'Toggle video controls',
} satisfies Record<string, Message>;

export type MessageKey = keyof typeof english;
type Translation = Partial<Record<MessageKey, Message>>;

export function createCatalog(translation?: Translation, extended = false, locale = 'en') {
  const plurals = new Intl.PluralRules(locale);
  const englishPlurals = new Intl.PluralRules('en');

  return (key: MessageKey, parameters: Parameters = {}) => {
    const localized = translation?.[key];
    const message: Message = localized ?? english[key];
    const rules = localized === undefined ? englishPlurals : plurals;
    const template =
      typeof message === 'string'
        ? message
        : (message[rules.select(Number(parameters.count))] ?? message.other);
    const value = template.replace(/\{([a-zA-Z]\w*)\}/g, (original, name: string) => {
      return Object.hasOwn(parameters, name) ? String(parameters[name]) : original;
    });
    return extended ? `[ ${value} · ${'~'.repeat(Math.ceil(value.length * 0.4))} ]` : value;
  };
}

export const t = createCatalog(undefined, import.meta.env.MODE === 'long-labels');
