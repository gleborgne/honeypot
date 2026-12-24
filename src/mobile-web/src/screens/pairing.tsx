// Pairing with the six digits shown on the PC, and the screen of a phone that lost its access.
// The code is typed by the human: no address ever carries it.

import { useState } from 'react';
import logo from '../../../../docs/honeypot-logo-simple.svg';
import { api } from '../api/client';
import { ApiError, Unreachable } from '../api/http';
import { useWords, type Words } from '../i18n/strings';
import { markPaired, pairing } from '../state/connection';
import { go } from '../state/router';
import { Button, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Foot, Screen, Title } from '../ui/layout';

function defaultName({ t }: Words): string {
  const agent = navigator.userAgent;
  if (/iPhone/.test(agent)) return 'iPhone';
  if (/iPad/.test(agent)) return 'iPad';
  return t(/Android/.test(agent) ? 'pair.default_android' : 'pair.default_phone');
}

export function formatCode(value: string): string {
  const digits = value.replace(/\D/g, '').slice(0, 6);
  return digits.length > 3 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : digits;
}

type Refusal = { expired: true } | { expired: false; text: string };

export function Pairing() {
  const words = useWords();
  const { t } = words;
  const [code, setCode] = useState('');
  const [name, setName] = useState(() => defaultName(words));
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const complete = code.replace(/\D/g, '').length === 6 && name.trim() !== '';

  const submit = async () => {
    if (refusal?.expired) {
      setCode('');
      setRefusal(null);
      document.getElementById('code')?.focus();
      return;
    }
    if (!complete || busy) return;
    setBusy(true);
    setRefusal(null);
    try {
      await api.pair({ code: code.replace(/\D/g, ''), name: name.trim() });
      go('#/', true);
      markPaired();
    } catch (error) {
      if (error instanceof ApiError && (error.code === 'bad_code' || error.code === 'pairing_closed')) {
        setRefusal({ expired: true });
      } else {
        const text = error instanceof Unreachable ? t('offline.title') : (error as Error).message || t('common.failed');
        setRefusal({ expired: false, text });
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="form-screen"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <Screen
        foot={
          <Foot>
            <Button type="submit" tone="primary" disabled={busy || (!refusal?.expired && !complete)}>
              {t(refusal?.expired ? 'pair.another' : 'pair.button')}
            </Button>
          </Foot>
        }
      >
        <div className="hero">
          <img src={logo} alt="" width={76} height={76} />
          <Title>{t('pair.title')}</Title>
          <p className="subtle">{t('pair.intro')}</p>
        </div>
        <div className="labelled">
          <label htmlFor="code">{t('pair.code')}</label>
          <input
            id="code"
            className="code-input"
            inputMode="numeric"
            autoComplete="one-time-code"
            value={code}
            aria-invalid={refusal?.expired || undefined}
            aria-describedby={refusal ? 'code-error' : undefined}
            onChange={(event) => {
              setCode(formatCode(event.target.value));
              setRefusal(null);
            }}
          />
          {refusal ? (
            <Notice id="code-error" tone="danger" icon="triangle-alert">
              {refusal.expired ? (
                <>
                  <strong>{t('pair.expired_title')}</strong>
                  <br />
                  {t('pair.expired_text')}
                </>
              ) : (
                refusal.text
              )}
            </Notice>
          ) : null}
        </div>
        {refusal?.expired ? null : (
          <>
            <label className="labelled">
              {t('pair.name')}
              <input className="field" value={name} maxLength={60} onChange={(event) => setName(event.target.value)} />
            </label>
            <p className="with-icon subtle">
              <Icon name="shield" size={18} />
              <span>{t('pair.warning')}</span>
            </p>
          </>
        )}
      </Screen>
    </form>
  );
}

export function Revoked() {
  const { t } = useWords();
  return (
    <Screen
      foot={
        <Foot>
          <Button tone="primary" onClick={() => pairing.set('unpaired')}>
            {t('revoked.again')}
          </Button>
        </Foot>
      }
    >
      <div className="hero">
        <img src={logo} alt="" width={76} height={76} />
        <Title>{t('revoked.title')}</Title>
        <p className="subtle">{t('revoked.text')}</p>
      </div>
    </Screen>
  );
}
