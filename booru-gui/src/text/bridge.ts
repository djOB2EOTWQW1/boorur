import { t } from './catalog';
import type { Availability, BridgeError } from '../bridge/types';

export const bridgeErrors = {
  command_unavailable: t('bridge.command_unavailable'),
  invalid_arguments: t('bridge.invalid_arguments'),
  unavailable: t('bridge.unavailable'),
  credentials_required: t('bridge.credentials_required'),
  invalid_credentials: t('bridge.invalid_credentials'),
  credential_store: t('bridge.credential_store'),
  unknown_site: t('bridge.unknown_site'),
  site_required: t('bridge.site_required'),
  stale: t('bridge.stale'),
  unknown_selection: t('bridge.unknown_selection'),
  unknown_job: t('bridge.unknown_job'),
  invalid_job_state: t('bridge.invalid_job_state'),
  post_active: t('bridge.post_active'),
  limit_exceeded: t('bridge.limit_exceeded'),
  rate_limited: t('bridge.rate_limited'),
  access_denied: t('bridge.access_denied'),
  transport: t('bridge.transport'),
  provider_failed: t('bridge.provider_failed'),
  missing_original_url: t('bridge.missing_original_url'),
  original_failed: t('bridge.original_failed'),
  file_changed: t('bridge.file_changed'),
  open_failed: t('bridge.open_failed'),
  clipboard_busy: t('bridge.clipboard_busy'),
  clipboard_empty: t('bridge.clipboard_empty'),
  clipboard_failed: t('bridge.clipboard_failed'),
  invalid_template: t('bridge.invalid_template'),
  directory_required: t('bridge.directory_required'),
  invalid_folder: t('bridge.invalid_folder'),
  file_failed: t('bridge.file_failed'),
  cleanup_failed: t('bridge.cleanup_failed'),
  write_failed: t('bridge.file_failed'),
  metadata_failed: t('bridge.metadata_failed'),
  cancelled: t('bridge.cancelled'),
  download_failed: t('bridge.download_failed'),
  thumbnail_failed: t('bridge.thumbnail_failed'),
  unsupported_image: t('bridge.unsupported_image'),
  preview_capacity: t('bridge.preview_capacity'),
} satisfies Record<BridgeError['code'], string>;

export function availabilityReason(status: Availability): string | undefined {
  if (status !== 'available') return t(`bridge.${status}`);
}
