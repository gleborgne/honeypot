// Whether this phone rings when something waits.

import { useEffect, useState } from 'react';
import { api } from '../api/client';
import { useWords } from '../i18n/strings';
import { pushSupport, receives, turnOn, unsubscribe } from '../state/push';
import { useResource } from '../state/resource';
import { tell } from '../state/told';
import { Button } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { useDoing } from './doing';

export function Notifications({ secure }: { secure: boolean }) {
  const { t } = useWords();
  const can = secure && pushSupport() === 'yes';
  return (
    <section className="section">
      <h2 className="themes-title">{t('notify.title')}</h2>
      {can ? <Toggle /> : <p className="subtle">{t(secure ? 'notify.needs_install' : 'notify.needs_https')}</p>}
    </section>
  );
}

function Toggle() {
  const { t } = useWords();
  const online = useOnline();
  const { run, disabled } = useDoing();
  const known = useResource('push', api.push).data;
  /** `null`: the phone was not asked yet. */
  const [here, setHere] = useState<boolean | null>(null);
  useEffect(() => {
    receives().then(setHere, () => setHere(false));
  }, []);
  if (!known || here === null) return null;
  // Both halves are needed: the PC calls, the phone receives.
  const on = known.on && here;

  const start = async () => {
    const done = await run(() => turnOn({ title: t('notify.message_title'), body: t('notify.message') }));
    if (!done) return;
    setHere(done.value === 'on');
    tell({ text: t(done.value === 'on' ? 'notify.turned_on' : `notify.${done.value}`), failed: done.value !== 'on' });
  };
  const stop = async () => {
    if (!(await run(api.pushOff, t('notify.turned_off')))) return;
    setHere(false);
    await unsubscribe().catch(() => {});
  };
  return (
    <>
      <p className="subtle">{t(on ? 'notify.is_on' : 'notify.hint')}</p>
      <Button disabled={disabled || !online} onClick={() => void (on ? stop() : start())}>
        {t(on ? 'notify.off' : 'notify.on')}
      </Button>
    </>
  );
}
