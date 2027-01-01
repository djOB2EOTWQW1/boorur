import { t } from './catalog';
import type { Availability, BridgeError } from '../bridge/types';

export const bridgeErrors = {
  get command_unavailable() {
    return t('bridge.command_unavailable');
  },
  get invalid_arguments() {
    return t('bridge.invalid_arguments');
  },
  get unavailable() {
    return t('bridge.unavailable');
  },
  get credentials_required() {
    return t('bridge.credentials_required');
  },
  get invalid_credentials() {
    return t('bridge.invalid_credentials');
  },
  get credential_store() {
    return t('bridge.credential_store');
  },
  get unknown_site() {
    return t('bridge.unknown_site');
  },
  get site_required() {
    return t('bridge.site_required');
  },
  get stale() {
    return t('bridge.stale');
  },
  get unknown_selection() {
    return t('bridge.unknown_selection');
  },
  get unknown_job() {
    return t('bridge.unknown_job');
  },
  get invalid_job_state() {
    return t('bridge.invalid_job_state');
  },
  get post_active() {
    return t('bridge.post_active');
  },
  get limit_exceeded() {
    return t('bridge.limit_exceeded');
  },
  get rate_limited() {
    return t('bridge.rate_limited');
  },
  get access_denied() {
    return t('bridge.access_denied');
  },
  get transport() {
    return t('bridge.transport');
  },
  get provider_failed() {
    return t('bridge.provider_failed');
  },
  get missing_original_url() {
    return t('bridge.missing_original_url');
  },
  get original_failed() {
    return t('bridge.original_failed');
  },
  get file_changed() {
    return t('bridge.file_changed');
  },
  get open_failed() {
    return t('bridge.open_failed');
  },
  get clipboard_busy() {
    return t('bridge.clipboard_busy');
  },
  get clipboard_empty() {
    return t('bridge.clipboard_empty');
  },
  get clipboard_failed() {
    return t('bridge.clipboard_failed');
  },
  get invalid_template() {
    return t('bridge.invalid_template');
  },
  get directory_required() {
    return t('bridge.directory_required');
  },
  get invalid_folder() {
    return t('bridge.invalid_folder');
  },
  get file_failed() {
    return t('bridge.file_failed');
  },
  get cleanup_failed() {
    return t('bridge.cleanup_failed');
  },
  get write_failed() {
    return t('bridge.file_failed');
  },
  get metadata_failed() {
    return t('bridge.metadata_failed');
  },
  get cancelled() {
    return t('bridge.cancelled');
  },
  get download_failed() {
    return t('bridge.download_failed');
  },
  get thumbnail_failed() {
    return t('bridge.thumbnail_failed');
  },
  get unsupported_image() {
    return t('bridge.unsupported_image');
  },
  get preview_capacity() {
    return t('bridge.preview_capacity');
  },
} satisfies Record<BridgeError['code'], string>;

export function availabilityReason(status: Availability): string | undefined {
  if (status !== 'available') return t(`bridge.${status}`);
}
