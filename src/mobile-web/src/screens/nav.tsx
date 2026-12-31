// The bar at the bottom of the main screens, and what its "Add" offers.

import { useState } from 'react';
import { useWords } from '../i18n/strings';
import { lastTask } from '../state/last-task';
import { go } from '../state/router';
import { Icon, type IconName } from '../ui/icons';
import { MenuSheet } from '../ui/menu';
import { AddPoint } from './add-point';

const TABS = [
  { id: 'tasks', icon: 'list-todo', label: 'nav.tasks', to: '#/' },
  { id: 'add', icon: 'square-plus', label: 'nav.add', to: null },
  { id: 'projects', icon: 'folder', label: 'nav.projects', to: '#/projects' },
  { id: 'accounts', icon: 'gauge', label: 'nav.accounts', to: '#/accounts' },
] as const satisfies readonly { id: string; icon: IconName; label: string; to: string | null }[];

export function Nav({ on, waiting }: { on: 'tasks' | 'projects' | 'accounts'; waiting: { tasks?: boolean; projects?: boolean } }) {
  const { t } = useWords();
  const [open, setOpen] = useState<'add' | 'point' | null>(null);
  return (
    <>
      <nav className="nav" aria-label={t('nav.label')}>
        {TABS.map((tab) => {
          if (tab.to === null) {
            return (
              <button type="button" key={tab.id} aria-haspopup="dialog" onClick={() => setOpen('add')}>
                <span className="nav-icon">
                  <Icon name={tab.icon} size={22} />
                </span>
                {t(tab.label)}
              </button>
            );
          }
          const dot = tab.id !== 'accounts' && waiting[tab.id];
          return (
            <a key={tab.id} href={tab.to} aria-current={tab.id === on ? 'page' : undefined}>
              <span className="nav-icon">
                <Icon name={tab.icon} size={22} />
                {dot ? <span className="nav-dot" /> : null}
              </span>
              {t(tab.label)}
              {dot ? <span className="sr-only">, {t('nav.waiting')}</span> : null}
            </a>
          );
        })}
      </nav>
      {open === 'add' ? (
        <MenuSheet
          title={t('nav.add')}
          groups={[
            [
              { icon: 'sticky-note-plus', label: t('add.point'), hint: t('add.point_hint'), more: true, act: () => setOpen('point') },
              { icon: 'list-todo', label: t('add.task'), more: true, act: () => go('#/new') },
              { icon: 'messages-square', label: t('add.chat'), hint: t('add.chat_hint'), more: true, act: () => go('#/chats/new') },
            ],
          ]}
          onClose={() => setOpen(null)}
        />
      ) : null}
      {open === 'point' ? <AddPoint first={lastTask()} onClose={() => setOpen(null)} /> : null}
    </>
  );
}
