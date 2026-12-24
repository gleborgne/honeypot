// Words the second confirmation of an answer.

import type { Choice } from '../api/types/Choice';
import type { Confirm } from '../api/types/Confirm';
import type { Words } from '../i18n/strings';
import type { ConfirmSpec } from './sheet';

export function confirmSpec({ t }: Words, choice: Choice, confirm: Confirm | null, command: string | null): ConfirmSpec {
  return {
    title: confirm?.title ?? t('confirm.title'),
    text: confirm?.text ?? t('confirm.text'),
    command,
    safe: choice.kind === 'allow' ? t('confirm.dont_allow') : t('common.cancel'),
    button: confirm?.button ?? t('confirm.button', { choice: choice.label }),
  };
}

/** Starting something that acts outside at once: `what` is what starts. */
export function startSpec({ t }: Words, confirm: Confirm | null, why: string | null, what: string): ConfirmSpec {
  return {
    title: confirm?.title ?? t('confirm.title'),
    text: confirm?.text ?? why ?? t('confirm.text'),
    command: what,
    safe: t('common.cancel'),
    button: confirm?.button ?? t('confirm.start_button'),
  };
}
