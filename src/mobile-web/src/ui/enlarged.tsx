// A picture over the page: whole first, then at its own size when tapped, to read its details.

import { useState } from 'react';
import { useWords } from '../i18n/strings';
import { Sheet } from './sheet';

export function Enlarged({ src, name, onClose }: { src: string; name: string; onClose: () => void }) {
  const { t } = useWords();
  const [real, setReal] = useState(false);
  return (
    <Sheet labelledBy="picture-name" onClose={onClose}>
      <h2 id="picture-name" className="sr-only">
        {name}
      </h2>
      <button type="button" className="picture-zoom" aria-pressed={real} aria-label={t('text.real_size')} onClick={() => setReal(!real)}>
        <img src={src} alt={name} />
      </button>
      <button type="button" className="btn btn-secondary" data-first onClick={onClose}>
        {t('common.close')}
      </button>
    </Sheet>
  );
}
