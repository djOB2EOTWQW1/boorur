import type { Capabilities, Availability } from '../bridge/types';
import type { Action, ActionId } from './registry';

export function actionAvailability(id: string, capabilities: Capabilities): Availability {
  if (id === 'feed.view' || id.startsWith('viewer.')) return capabilities.viewer;
  if (id === 'post.openPage') return capabilities.open_link;
  return 'available';
}

export function bindingAvailability(action: Action, capabilities: Capabilities): Availability {
  if (action.context === 'video' && capabilities.inline_playback !== 'available')
    return capabilities.inline_playback;
  return actionAvailability(action.id, capabilities);
}

export const feedActionAvailable = (capabilities: Capabilities) => (id: ActionId) =>
  actionAvailability(id, capabilities) === 'available';
