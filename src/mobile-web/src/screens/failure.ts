import { ApiError, Unreachable } from '../api/http';
import type { Words } from '../i18n/strings';

/**
 * Why something did not go, in words to show. When the PC does not answer, it may have received
 * it all the same: `draft` is what is written, and stays there to be sent again.
 */
export function failure({ t }: Words, error: Error, draft = false): string {
  if (error instanceof ApiError) {
    // The PC may have done it: said the same way wherever it happens.
    if (error.code === 'not_confirmed') return t('write.check_board');
    if (error.status === 413) return t('write.too_large');
    if (error.message) return error.message;
  }
  if (error instanceof Unreachable) return t(draft ? 'write.not_sent_offline' : 'write.unconfirmed');
  return t('write.not_sent');
}
