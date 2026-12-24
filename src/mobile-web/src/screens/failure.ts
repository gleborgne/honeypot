import { ApiError, Unreachable } from '../api/http';
import type { Words } from '../i18n/strings';

/**
 * Why something did not go, in words to show. When the PC does not answer, it may have received
 * it all the same: `draft` is what is written, and can be sent again without doing it twice.
 */
export function failure({ t }: Words, error: Error, draft = false): string {
  if (error instanceof ApiError) {
    if (error.status === 413) return t('write.too_large');
    if (error.message) return error.message;
  }
  if (error instanceof Unreachable) return t(draft ? 'write.not_sent_offline' : 'write.unconfirmed');
  return t('write.not_sent');
}
