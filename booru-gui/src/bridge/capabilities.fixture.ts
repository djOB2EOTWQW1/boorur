import type { Availability, Capabilities } from './types';

export function capabilitiesFixture(status: Availability = 'available'): Capabilities {
  return {
    viewer: status,
    detached_viewer: status,
    video: status,
    animation: status,
    inline_playback: status,
    external_player: status,
    open_saved: status,
    open_folder: status,
    open_link: status,
    copy_post: status,
    memory: status,
  };
}
