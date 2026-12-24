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
