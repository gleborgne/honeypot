// The subscriptions: every account of the PC and what is used of it. Nothing is changed from here.

import { api } from '../api/client';
import type { AccountLimitView } from '../api/types/AccountLimitView';
import type { AccountRow } from '../api/types/AccountRow';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { Empty } from '../ui/controls';
import { Loaded, Screen, Title } from '../ui/layout';
import { Nav } from './nav';

function Limit({ limit }: { limit: AccountLimitView }) {
  return (
    <li className={`ac-limit ac-${limit.level}`}>
      <span className="ac-line">
        <span>{limit.name}</span>
        <strong>{limit.share}</strong>
      </span>
      {/* Decoration: the share is in words above. Unknown is not an empty bar, which would say that nothing is used. */}
      {limit.used === null ? null : (
        <span className="ac-bar" aria-hidden="true">
          <span style={{ inlineSize: `${limit.used}%` }} />
        </span>
      )}
      <span className="meta">{limit.when}</span>
    </li>
  );
}

function Account({ account }: { account: AccountRow }) {
  return (
    <section className="card stacked">
      <h2 className="strong">{account.name}</h2>
      {account.limits.length === 0 ? null : (
        <ul className="stacked">
          {account.limits.map((limit, index) => (
            <Limit key={index} limit={limit} />
          ))}
        </ul>
      )}
      {account.note ? <p className="subtle">{account.note}</p> : null}
    </section>
  );
}

export function Accounts() {
  const { t } = useWords();
  const accounts = useResource('accounts', api.accounts);
  const board = useResource('board', api.board);
  return (
    <Screen
      header={
        <header className="home-head">
          <Title>{t('accounts.title')}</Title>
        </header>
      }
      foot={
        <Nav
          on="accounts"
          waiting={{ tasks: (board.data?.turns.length ?? 0) > 0, projects: (board.data?.chats_waiting ?? 0) > 0 }}
        />
      }
    >
      <Loaded resource={accounts}>
        {(rows) =>
          rows.length === 0 ? (
            <Empty title={t('accounts.empty_title')} text={t('accounts.empty_text')} />
          ) : (
            rows.map((account) => <Account key={account.id} account={account} />)
          )
        }
      </Loaded>
    </Screen>
  );
}
