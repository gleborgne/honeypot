// What the phone itself can change: its language, and whether it stays paired.

import { useState } from 'react';
import { api } from '../api/client';
import { ApiError, deviceKey } from '../api/http';
import { chooseLanguage, useWords, type Lang } from '../i18n/strings';
import { markForgotten } from '../state/connection';
import { forgetDrafts } from '../state/draft';
import { forgetData, useResource } from '../state/resource';
import { go } from '../state/router';
import { Button, IconLink, Notice } from '../ui/controls';
import { Screen, Title, useOnline } from '../ui/layout';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';

/** Each language names itself, whatever the page speaks. */
const LANGUAGES: readonly [Lang, string][] = [
  ['en', 'English'],
  ['fr', 'Français'],
];

export function Settings() {
  const words = useWords();
  const { t, lang } = words;
  const online = useOnline();
  const session = useResource('session', api.session);
  const { sheet, ask } = useConfirm();
  const [problem, setProblem] = useState<string | null>(null);

  const forget = async () => {
    const yes = await ask({
      title: t('confirm.forget_title'),
      text: t('confirm.forget_text'),
      safe: t('common.cancel'),
      button: t('confirm.forget_button'),
    });
    if (!yes) return;
    const used = deviceKey();
    try {
      await api.unpair();
    } catch (error) {
      if (!(error instanceof ApiError && error.code === 'not_paired')) return setProblem(failure(words, error as Error));
    }
    // Another tab paired again meanwhile: that pairing stays.
    if (deviceKey() !== used && deviceKey() !== null) return;
    forgetData();
    forgetDrafts();
    markForgotten();
    go('#/', true);
  };

  return (
    <Screen
      header={
        <header className="page-head">
          <IconLink icon="chevron-left" label={t('common.back')} to="#/" />
          <Title>{t('settings.title')}</Title>
          <span className="spacer" />
        </header>
      }
    >
      <div className="stacked">
        <fieldset className="options">
          <legend>{t('settings.language')}</legend>
          {LANGUAGES.map(([code, name]) => (
            <label key={code} lang={code}>
              <input type="radio" name="language" checked={lang === code} onChange={() => chooseLanguage(code)} />
              <span>{name}</span>
            </label>
          ))}
        </fieldset>
        {session.data ? (
          <section className="section">
            <p>{t('settings.device', { name: session.data.device_name })}</p>
            <p className="subtle">{t(session.data.secure ? 'settings.install' : 'settings.not_encrypted')}</p>
            <p className="meta">{t('settings.version', { version: session.data.version })}</p>
          </section>
        ) : null}
        {problem ? (
          <Notice tone="danger" icon="triangle-alert">
            {problem}
          </Notice>
        ) : null}
        <Button tone="danger-outline" disabled={!online} onClick={() => void forget()}>
          {t('settings.forget')}
        </Button>
      </div>
      {sheet}
    </Screen>
  );
}
