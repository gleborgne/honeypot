// What the phone itself can change: its theme, its language, and whether it stays paired.

import { useId, useState } from 'react';
import { api } from '../api/client';
import { ApiError, deviceKey } from '../api/http';
import { chooseLanguage, useWords, type Lang } from '../i18n/strings';
import { markForgotten } from '../state/connection';
import { forgetDrafts } from '../state/draft';
import { unsubscribe } from '../state/push';
import { forgetData, useResource } from '../state/resource';
import { go } from '../state/router';
import { useStore } from '../state/store';
import { chooseTheme, theme, type Theme } from '../state/theme';
import { Button, IconLink, Notice } from '../ui/controls';
import { Screen, Title, useOnline } from '../ui/layout';
import { useConfirm } from '../ui/sheet';
import { failure } from './failure';
import { Notifications } from './notifications';

/** Each language names itself, whatever the page speaks. */
const LANGUAGES: readonly [Lang, string][] = [
  ['en', 'English'],
  ['fr', 'Français'],
];

const LIGHT = { bg: '#F6F5F1', card: '#FFFFFF', ink: '#1C1B19' };
const DARK = { bg: '#161513', card: '#2D2B27', ink: '#ECE9E2' };

/** The Board in small, in the colours of that theme; cut in two for the one of the phone. */
function Swatch({ look }: { look: Theme }) {
  const half = useId();
  const page = ({ bg, card, ink }: typeof LIGHT) => (
    <>
      <rect width="100" height="84" fill={bg} />
      <rect x="8" y="10" width="84" height="26" rx="5" fill="#F8B806" />
      <rect x="8" y="44" width="84" height="32" rx="5" fill={card} />
      <rect x="15" y="52" width="46" height="5" rx="2" fill={ink} />
      <rect x="15" y="63" width="62" height="4" rx="2" fill={ink} opacity="0.5" />
    </>
  );
  return (
    <svg viewBox="0 0 100 84" preserveAspectRatio="none" aria-hidden="true">
      {page(look === 'dark' ? DARK : LIGHT)}
      {look === 'auto' ? (
        <>
          <clipPath id={half}>
            <path d="M100 0V84H0Z" />
          </clipPath>
          <g clipPath={`url(#${half})`}>{page(DARK)}</g>
        </>
      ) : null}
    </svg>
  );
}

const THEMES: readonly Theme[] = ['auto', 'light', 'dark'];

function ThemeChoice() {
  const { t } = useWords();
  const chosen = useStore(theme);
  return (
    <div>
      <fieldset>
        <legend className="themes-title">{t('settings.theme')}</legend>
        <div className="themes">
          {THEMES.map((look) => (
            <label key={look}>
              <input type="radio" name="theme" checked={chosen === look} onChange={() => chooseTheme(look)} />
              <Swatch look={look} />
              <span>{t(`settings.theme_${look}`)}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <p className="gl-small themes-hint">{t('settings.theme_hint')}</p>
    </div>
  );
}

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
    void unsubscribe().catch(() => {});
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
        <ThemeChoice />
        <fieldset className="options">
          <legend>{t('settings.language')}</legend>
          {LANGUAGES.map(([code, name]) => (
            <label key={code} lang={code}>
              <input type="radio" name="language" checked={lang === code} onChange={() => chooseLanguage(code)} />
              <span>{name}</span>
            </label>
          ))}
        </fieldset>
        {session.data ? <Notifications secure={session.data.secure} /> : null}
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
