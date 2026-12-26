import { actions, bindingLabel, type ActionId } from '../actions/registry';
import type { SearchPost } from '../bridge/types';
import { t } from '../text/catalog';

export type MenuItem = {
  group: number;
  parent: string;
  label: string;
  action: string;
  enabled: boolean;
};
function hint(id: ActionId) {
  const action = actions.find((a) => a.id === id);
  return action
    ? bindingLabel({
        ...action,
        bindings: action.bindings.filter((k) => k !== 'DoubleClick'),
      }).replace(/\b[a-z]\b/g, (x) => x.toUpperCase())
    : '';
}
export function imageMenu(post: SearchPost, unavailable: boolean): MenuItem[] {
  const rows: MenuItem[] = [];
  function item(
    group: number,
    action: string,
    label: string,
    parent = '',
    enabled = true,
    id?: ActionId,
  ) {
    rows.push({ group, action, label: label + (id ? '\t' + hint(id) : ''), parent, enabled });
  }
  item(0, 'preview', t('openPreview'));
  item(0, 'viewer', t('openViewer'), '', true, 'feed.view');
  item(0, 'window', t('newViewer'));
  item(1, 'download', t('downloads.download'), '', !unavailable, 'post.download');
  item(1, 'save', t('downloads.saveAs'), '', !unavailable);
  item(1, 'bookmark', t('bmChoose'), t('bmAdd'), true, 'post.bookmark');
  item(1, 'folder', t('bmNew') + '…', t('bmAdd'));
  item(1, 'rules', t('bmRules'), t('bmAdd'));
  item(2, 'page', t('postUrl'), t('imageCopy'));
  item(2, 'image', t('imageUrl'), t('imageCopy'), post.has_original);
  item(2, 'tags', t('imageTags'), t('imageCopy'), !!post.tags.length);
  item(2, 'id', t('postId'), t('imageCopy'));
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
  item(3, 'browser', t('downloads.browser'));
  item(3, 'information', t('postInformation'));
  return rows;
}
