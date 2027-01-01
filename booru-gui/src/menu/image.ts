import { actions, effective, bindingLabel, type ActionId } from '../actions/registry';
import { actionAvailability } from '../actions/availability';
import { availabilityReason } from '../text/bridge';
import type { Capabilities, SearchPost } from '../bridge/types';
import { t } from '../text/catalog';

export type MenuItem = {
  group: number;
  parent: string;
  label: string;
  action: string;
  enabled: boolean;
  reason?: string;
};
function hint(id: ActionId) {
  const action = actions.find((a) => a.id === id);
  if (!action) return '';
  const keys = effective(action).filter((k) => k !== 'DoubleClick');
  return (
    bindingLabel({ ...action, id: '', bindings: keys.slice(0, 2) }).replace(/\b[a-z]\b/g, (x) =>
      x.toUpperCase(),
    ) + (keys.length > 2 ? ' …' : '')
  );
}
export function imageMenu(
  post: SearchPost,
  unavailable: boolean,
  capabilities: Capabilities,
): MenuItem[] {
  const rows: MenuItem[] = [];
  const viewable = !!(post.has_sample || post.has_preview || post.has_original);
  const reasons: Record<string, string> = {
    viewer: t('viewerNoSource'),
    window: t('viewerNoSource'),
    download: t('viewerDownload'),
    save: t('viewerDownload'),
    tags: t('viewerNoTags'),
    why: t('viewerNoMatch'),
    image: t('viewerNoLink'),
  };
  function item(
    group: number,
    action: string,
    label: string,
    parent = '',
    enabled = true,
    id?: ActionId,
    platform: import('../bridge/types').Availability = id
      ? actionAvailability(id, capabilities)
      : 'available',
  ) {
    const reason =
      availabilityReason(platform) ??
      (enabled ? undefined : (reasons[action] ?? t('viewerNoCategory')));
    rows.push({
      reason,
      group,
      action,
      label: label + (id ? '\t' + hint(id) : ''),
      parent,
      enabled: !reason,
    });
  }
  item(0, 'preview', t('openPreview'));
  item(0, 'viewer', t('openViewer'), '', viewable, 'feed.view');
  item(0, 'window', t('newViewer'), '', viewable, undefined, capabilities.detached_viewer);
  item(1, 'download', t('downloads.download'), '', !unavailable, 'post.download');
  item(1, 'save', t('downloads.saveAs'), '', !unavailable, 'post.saveAs');
  item(1, 'bookmark', t('bmChoose'), t('bmAdd'), true, 'post.bookmark');
  item(1, 'folder', t('bmNew') + '…', t('bmAdd'));
  item(1, 'rules', t('bmRules'), t('bmAdd'));
  item(2, 'page', t('postUrl'), t('imageCopy'), true, undefined, capabilities.copy_post);
  item(
    2,
    'image',
    t('imageUrl'),
    t('imageCopy'),
    post.has_original,
    undefined,
    capabilities.copy_post,
  );
  item(
    2,
    'tags',
    t('imageTags'),
    t('imageCopy'),
    !!post.tags.length,
    undefined,
    capabilities.copy_post,
  );
  item(2, 'id', t('postId'), t('imageCopy'), true, undefined, capabilities.copy_post);
  for (const category of ['artist', 'character', 'copyright'] as const)
    item(
      2,
      category,
      t(
        category === 'artist'
          ? 'byArtist'
          : category === 'character'
            ? 'byCharacter'
            : 'byCopyright',
      ),
      t('imageSearch'),
      post.tags.some((tag) => tag.category === category),
    );
  item(2, 'why', t('ruleWhy'), t('blacklist'), !!post.returned);
  item(2, 'addRule', t('ruleAdd') + '…', t('blacklist'));
  item(2, 'editRules', t('editRules'), t('blacklist'));
  item(3, 'browser', t('downloads.browser'), '', true, 'post.openPage');
  item(3, 'information', t('postInformation'));
  return rows;
}

export function viewerText() {
  return {
    keys: Object.fromEntries(
      actions.filter((a) => a.context === 'video').flatMap((a) => a.bindings.map((k) => [k, a.id])),
    ),
    loading: t('search.loading'),
    retry: t('search.retry'),
    details: t('errorDetails'),
    original: t('viewerOriginal'),
    failed: t('bridge.original_failed'),
    decode: t('bridge.unsupported_image'),
    limit: t('viewerLimit'),
    missing: t('viewerMissing'),
    missing_libmpv: t('bridge.missing_libmpv'),
    missing_external_mpv: t('bridge.missing_external_mpv'),
  };
}
export const icons: Record<string, string> = {
  preview: 'M3 4h18v16H3zM14 4v16',
  viewer: 'M4 10V4h6m4 0h6v6M4 14v6h6m4 0h6v-6',
  window: 'M3 5h18v14H3zM3 9h18',
  download: 'M4 14v6h16v-6M12 3v13m-5-5 5 5 5-5',
  save: 'M3 5h7l2 3h9v12H3zM3 11h18',
  bookmark: 'M5 3h14v18l-7-5-7 5z',
  page: 'M9 9h12v12H9zM6 15H3V3h12v3',
  artist: 'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0zm-2 5 6 6',
  why: 'M3 3l18 18M9 5Q17 4 22 12l-3 4M5 7l-3 5q6 9 14 6M10 10a3 3 0 0 0 4 4',
  browser: 'M5 19 19 5M6 5h13v13',
  information: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM12 11v6m0-10v1',
};
