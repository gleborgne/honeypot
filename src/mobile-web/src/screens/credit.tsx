// Work that waits because an account has nothing left: try it again, or go on with another one.

import { useState } from 'react';
import type { CreditBody } from '../api/types/CreditBody';
import type { CreditView } from '../api/types/CreditView';
import { useWords } from '../i18n/strings';
import { Button } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { MenuSheet } from '../ui/menu';
import { useDoing } from './doing';

type Send = (body: CreditBody) => Promise<void>;

export function CreditSheet({ title, credit, send, onClose }: { title: string; credit: CreditView; send: Send; onClose: () => void }) {
  const { t } = useWords();
  const { run, disabled } = useDoing();
  const go = (to: string | null, said: string) => {
    onClose();
    void run(() => send({ quota: credit.quota, to }), said);
  };
  return (
    <MenuSheet
      title={title}
      detail={credit.title}
      groups={[
        [credit.can_retry && { icon: 'rotate-ccw', label: t('credit.retry'), hint: t('credit.retry_hint'), disabled, act: () => go(null, t('credit.retried')) }],
        credit.others.map((other) => ({
          icon: 'gauge',
          label: t('credit.with', { name: other.name }),
          hint: other.level,
          disabled: disabled || !other.ready,
          act: () => go(other.quota, t('credit.switched', { name: other.name })),
        })),
      ]}
      onClose={onClose}
    />
  );
}

/** What is wrong, and the way to the sheet. */
export function CreditCard({ title, credit, send }: { title: string; credit: CreditView; send: Send }) {
  const { t } = useWords();
  const online = useOnline();
  const [open, setOpen] = useState(false);
  const choice = credit.can_retry || credit.others.some((other) => other.ready);
  return (
    <section className="card gl-card waiting">
      <h2 className="gl-title lb-whole">{credit.title}</h2>
      <p>{credit.help}</p>
      {choice ? (
        <Button tone="primary" disabled={!online} onClick={() => setOpen(true)}>
          {t(credit.can_retry ? 'credit.go_on' : 'credit.switch')}
        </Button>
      ) : null}
      {open ? <CreditSheet title={title} credit={credit} send={send} onClose={() => setOpen(false)} /> : null}
    </section>
  );
}
