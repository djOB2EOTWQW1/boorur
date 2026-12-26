import { describe, expect, it, vi } from 'vitest';
import type { Preferences } from '../bridge/types';
import { decideStartup, submitWelcome } from './startup';

const snapshot = {
  welcome_completed: false,
  default_site: 'yande.re',
  startup: 'fresh_feed',
} as Preferences;

describe('startup', () => {
  it('starts Welcome for a clean or inherited profile and gates all startup routes', () => {
    expect(decideStartup(snapshot)).toEqual({ screen: 'welcome' });
    expect(decideStartup({ ...snapshot, welcome_completed: true })).toEqual({
      screen: 'search',
      site: 'yande.re',
      fresh: true,
    });
    expect(
      decideStartup({ ...snapshot, welcome_completed: true, startup: 'bookmarks' }),
    ).toMatchObject({ screen: 'search', library: true, fresh: false });
    for (const startup of ['empty', 'restore_session'] as const) {
      expect(decideStartup({ ...snapshot, startup, welcome_completed: true })).toEqual({
        screen: 'search',
        site: 'yande.re',
        fresh: false,
      });
    }
  });

  it('waits for successful durable completion before starting', async () => {
    const start = vi.fn();
    const save = vi
      .fn<() => Promise<Preferences>>()
      .mockRejectedValueOnce(new Error('disk'))
      .mockResolvedValueOnce({ ...snapshot, welcome_completed: true });
    await expect(submitWelcome(save, start)).rejects.toThrow('disk');
    expect(start).not.toHaveBeenCalled();
    await submitWelcome(save, start);
    expect(start).toHaveBeenCalledExactlyOnceWith({
      screen: 'search',
      site: 'yande.re',
      fresh: true,
    });
  });
});
