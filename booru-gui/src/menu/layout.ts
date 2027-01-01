import { ui } from '../text/personalization';
import { t } from '../text/catalog';
import { actions, actionLabel } from '../actions/registry';
export const defaults: Record<string, string[]> = {
  toolbar: ['settings', 'hidden', 'library', 'search'],
  post: ['download', 'save', 'bookmark'],
  sections: ['file', 'edit', 'view', 'submit', 'tabs', 'bookmarks', 'tools', 'help'],
  file: ['new', 'private', 'ordinary', 'sites', 'close'],
  edit: ['selectAll'],
  view: ['masonry', 'cells', 'rows', 'fullscreen'],
  submit: ['search'],
  tabs: ['new', 'private', 'ordinary', 'duplicate', 'close', 'reopen', 'unload', 'others', 'sites'],
  bookmarks: ['library'],
  tools: ['media', 'downloads', 'settings'],
  help: ['shortcuts'],
};
export const commands = [...new Set(defaults.sections!.flatMap((k) => defaults[k]!))];
export function visible(layout: Record<string, string[]>, key: string) {
  const items = layout[key] ?? defaults[key] ?? [];
  return key === 'toolbar' && !items.includes('settings') ? ['settings', ...items] : items;
}
export function move(items: string[], i: number, offset: number) {
  const list = items.slice();
  list.splice(i + offset, 0, ...list.splice(i, 1));
  return list;
}
export function label(id: string) {
  const names: Record<string, string> = {
    file: t('file'),
    view: t('view'),
    submit: t('submit'),
    tabs: t('tabs'),
    tools: t('tools'),
    bookmarks: t('settings.startup.bookmarks'),
    help: ui.help,
    edit: ui.edit,
    library: t('settings.startup.bookmarks'),
    hidden: t('blacklist'),
    settings: t('settings.title'),
    media: t('media.title'),
    downloads: t('downloads.downloads'),
    fullscreen: t('toggleFullscreen'),
    search: t('focusSearch'),
    shortcuts: ui.bindings,
    selectAll: ui.selectAll,
    sites: ui.sites,
    masonry: t('masonry'),
    cells: t('cells'),
    rows: t('rows'),
    download: t('downloads.download'),
    save: t('downloads.saveAs'),
    bookmark: t('bmAdd'),
    toolbar: ui.toolbar,
    post: ui.post,
    sections: ui.sections,
  };
  const action = actions.find((a) => a.id === 'tab.' + id);
  return action ? actionLabel(action) : (names[id] ?? id);
}
