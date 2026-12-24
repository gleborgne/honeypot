import { ApiError, Unreachable } from '../api/http';
import type { Words } from '../i18n/strings';

/** Why something did not go, in words to show. */
export function failure({ t }: Words, error: Error): string {
  if (error instanceof ApiError) {
    if (error.status === 413) return t('write.too_large');
    if (error.message) return error.message;
  }
  if (error instanceof Unreachable) return t('write.not_sent_offline');
  return t('write.not_sent');
}
