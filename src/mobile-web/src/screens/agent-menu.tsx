// What is changed on an agent: its model, its effort, its name; and the stop of what it does.

import { useState } from 'react';
import { api } from '../api/client';
import type { AgentPageView } from '../api/types/AgentPageView';
import type { AgentPlace } from '../api/types/AgentPlace';
import { useWords } from '../i18n/strings';
import { IconButton } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { MenuSheet } from '../ui/menu';
import { WordsSheet } from '../ui/words-sheet';
import { useDoing } from './doing';
import { EngineSheet } from './engine';

export function AgentMenu({ task, place, page }: { task: string; place: AgentPlace; page: AgentPageView }) {
  const { t } = useWords();
  const online = useOnline();
  const { run, disabled } = useDoing();
  const [open, setOpen] = useState<'menu' | 'model' | 'effort' | 'name' | null>(null);
  const close = () => setOpen(null);
  const { agent, session } = page;
  const talk = { task, place };
  const state = t(`agent.state.${agent.state}`);
  const line = agent.line === state ? null : agent.line;
  return (
    <>
      <IconButton icon="ellipsis" label={t('agent.actions')} aria-haspopup="dialog" disabled={!online} onClick={() => setOpen('menu')} />
      {open === 'menu' ? (
        <MenuSheet
          title={agent.name}
          detail={[state, line].filter(Boolean).join(' · ')}
          close={t('common.close')}
          groups={[
            [
              session.can_change_model && { icon: 'bot', label: t('engine.model'), side: session.model, more: true, act: () => setOpen('model') },
              session.can_change_effort && { icon: 'gauge', label: t('engine.effort'), side: session.effort ?? t('engine.usual'), more: true, act: () => setOpen('effort') },
              session.rights !== null && { icon: 'lock', label: t('agent.rights'), hint: t('agent.rights_hint'), side: session.rights, disabled: true, act: close },
            ],
            [{ icon: 'pencil', label: t('agent.rename'), act: () => setOpen('name') }],
            [
              session.can_stop && {
                icon: 'square',
                label: t('agent.stop'),
                hint: t('agent.stop_hint'),
                danger: true,
                disabled,
                act: () => {
                  close();
                  void run(() => api.stop(talk), t('agent.stopped', { name: agent.name }));
                },
              },
            ],
          ]}
          onClose={close}
        />
      ) : null}
      {open === 'model' || open === 'effort' ? <EngineSheet talk={talk} about={agent.name} only={open} onClose={close} /> : null}
      {open === 'name' ? (
        <WordsSheet
          title={t('agent.rename')}
          label={t('agent.name')}
          first={agent.name}
          disabled={disabled}
          save={async (name) => (await run(() => api.renameAgent(task, place, name), t('agent.renamed'))) !== null}
          onClose={close}
        />
      ) : null}
    </>
  );
}
