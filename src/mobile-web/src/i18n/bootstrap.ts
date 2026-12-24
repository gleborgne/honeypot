// The only words the page holds itself: what it says when the PC does not give the catalog at the
// very first start. A test keeps them equal to `mobile.offline.title` and `mobile.common.retry`.

import type { Lang } from './strings';

export const BOOTSTRAP: Record<Lang, { offline: string; retry: string }> = {
  en: { offline: 'Your PC does not answer.', retry: 'Try again' },
  fr: { offline: 'Ton PC ne répond pas.', retry: 'Réessayer' },
};
