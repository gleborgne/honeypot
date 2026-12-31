// A new task made from a ticket of GitHub or Azure DevOps: the PC reads them with its own sign-in.

import { useEffect, useId, useRef, useState } from 'react';
import { api } from '../api/client';
import type { TicketRow } from '../api/types/TicketRow';
import { useWords } from '../i18n/strings';
import { edit, type Draft } from '../state/draft';
import { useStore, type Store } from '../state/store';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { Sheet } from '../ui/sheet';
import { failure } from './failure';

/** The button that imports, or the ticket the task is linked to. */
export function TicketEntry({ store, disabled }: { store: Store<Draft>; disabled: boolean }) {
  const { t } = useWords();
  const { ticket } = useStore(store);
  const [open, setOpen] = useState(false);
  if (ticket) {
    const unlink = () => {
      // The text goes with it, unless the person changed it.
      const untouched = store.get().text.trim() === ticket.own.trim();
      edit(store, { ticket: null, ...(untouched ? { text: '' } : {}) });
    };
    return (
      <p className="tk-linked">
        <span className="gl-small">{t('tickets.linked')}</span>
        <a href={ticket.url} target="_blank" rel="noreferrer">
          {ticket.reference || ticket.url}
          <Icon name="external-link" size={16} />
        </a>
        <span className="spacer" />
        <IconButton icon="x" label={t('tickets.unlink')} disabled={disabled} onClick={unlink} />
      </p>
    );
  }
  return (
    <>
      <Button className="tk-open" disabled={disabled} onClick={() => setOpen(true)}>
        <Icon name="list-todo" size={18} /> {t('tickets.import')}
      </Button>
      {open ? <TicketSheet store={store} onClose={() => setOpen(false)} /> : null}
    </>
  );
}

type Account = Awaited<ReturnType<typeof api.ticketAccounts>>[number];

function TicketSheet({ store, onClose }: { store: Store<Draft>; onClose: () => void }) {
  const words = useWords();
  const { t } = words;
  const id = useId();
  const online = useOnline();
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [account, setAccount] = useState<string | null>(null);
  const [typed, setTyped] = useState('');
  /** `null`: no list was read. */
  const [found, setFound] = useState<TicketRow[] | null>(null);
  const [busy, setBusy] = useState(true);
  const [failed, setFailed] = useState<string | null>(null);
  // Only the answer to the last question counts, and none once the sheet is closed.
  const last = useRef(0);

  const asking = async (work: (current: () => boolean) => Promise<void>) => {
    const mine = (last.current += 1);
    const current = () => last.current === mine;
    setBusy(true);
    setFailed(null);
    try {
      await work(current);
    } catch (error) {
      if (current()) setFailed(failure(words, error as Error));
    } finally {
      if (current()) setBusy(false);
    }
  };

  const take = async (link: string, current: () => boolean) => {
    const { text, ticket } = store.get();
    const { text: filled, ...kept } = await api.importTicket({ link, text, before: ticket?.own ?? null });
    if (!current()) return;
    edit(store, { text: filled, ticket: kept });
    onClose();
  };

  const look = async (where: string | null, what: string, current: () => boolean) => {
    const answer = await api.tickets({ account: where, words: what });
    if (!current()) return;
    if (answer.link) await take(answer.link, current);
    else setFound(where === null ? null : answer.tickets);
  };

  useEffect(() => {
    void asking(async (current) => {
      const known = await api.ticketAccounts();
      if (!current()) return;
      const first = known[0]?.id ?? null;
      setAccounts(known);
      setAccount(first);
      if (first !== null) await look(first, '', current);
    });
    return () => {
      last.current += 1;
    };
    // Read once, when the sheet opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="stacked"
        onSubmit={(event) => {
          event.preventDefault();
          if (online && !busy) void asking((current) => look(account, typed, current));
        }}
      >
        <h2 id={id} className="sheet-title">
          {t('tickets.title')}
        </h2>
        {accounts && accounts.length > 0 ? (
          <div className="select-row tk-account">
            <label htmlFor={`${id}-account`}>{t('tickets.account')}</label>
            <select
              id={`${id}-account`}
              value={account ?? ''}
              onChange={(event) => {
                const next = event.target.value;
                setAccount(next);
                setFound(null);
                // A link names its own place: it does not search another account.
                const what = typed.includes('://') ? '' : typed;
                setTyped(what);
                void asking((current) => look(next, what, current));
              }}
            >
              {accounts.map((other) => (
                <option key={other.id} value={other.id}>
                  {other.name}
                </option>
              ))}
            </select>
            <Icon name="chevron-right" size={18} />
          </div>
        ) : null}
        <label className="labelled">
          {t('tickets.search')}
          <input
            type="text"
            className="field"
            enterKeyHint="search"
            autoCapitalize="none"
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
          />
        </label>
        {failed ? (
          <Notice tone="danger" icon="triangle-alert">
            {failed}
          </Notice>
        ) : null}
        <div role="status">
          {busy ? <p className="gl-small">{t('tickets.loading')}</p> : null}
          {!busy && !failed && accounts?.length === 0 ? <p className="gl-small">{t('tickets.no_account')}</p> : null}
          {!busy && !failed && found?.length === 0 ? <p className="gl-small">{t('tickets.none')}</p> : null}
        </div>
        {found && found.length > 0 ? (
          <ul className="card lines tk-list">
            {found.map((ticket) => (
              <li key={ticket.url}>
                <button type="button" className="line" disabled={busy || !online} onClick={() => void asking((current) => take(ticket.url, current))}>
                  <span className="line-words">
                    <span className="line-name">{ticket.title}</span>
                    <span className="line-say">{[ticket.reference, ticket.detail].filter(Boolean).join(' · ')}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : null}
        <div className="sheet-buttons">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <button type="submit" className="btn btn-primary" disabled={busy || !online}>
            {t('tickets.go')}
          </button>
        </div>
      </form>
    </Sheet>
  );
}
