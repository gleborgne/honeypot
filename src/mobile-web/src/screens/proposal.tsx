// A task an agent proposes, in the conversation of the task it works on.

import { api } from '../api/client';
import type { ThreadBlock } from '../api/types/ThreadBlock';
import { useWords } from '../i18n/strings';
import { go, href } from '../state/router';
import { startNext } from '../state/to-start';
import { tell } from '../state/told';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useDoing } from './doing';

export function Proposal({ block }: { block: Extract<ThreadBlock, { type: 'proposal' }> }) {
  const { t } = useWords();
  const { run, disabled } = useDoing();
  if (block.state === 'dismissed') return <p className="event event-line"><span>{t('proposal.dismissed', { title: block.title })}</span></p>;
  const create = async (start: boolean) => {
    const made = await run(() => api.acceptProposal(block.proposal));
    if (!made) return;
    const page = href('tasks', made.value.id);
    if (start) {
      startNext(made.value.id);
      go(page);
    } else tell({ text: t('proposal.created'), undo: () => go(page), label: t('proposal.open') });
  };
  return (
    <section className="card gl-card" aria-label={t('proposal.title')}>
      <span className="gl-kind">
        <Icon name="lightbulb" size={14} />
        {t('proposal.title')}
      </span>
      <h2 className="gl-title lb-whole">{block.title}</h2>
      {block.state === 'accepted' ? (
        block.task ? (
          <a className="gl-quiet" href={href('tasks', block.task)}>
            {t('proposal.see')}
          </a>
        ) : (
          <p className="gl-small">{t('proposal.created')}</p>
        )
      ) : (
        <>
          <p>{t('proposal.ask')}</p>
          <div className="buttons">
            <Button disabled={disabled} onClick={() => void run(() => api.dismissProposal(block.proposal))}>
              {t('proposal.dismiss')}
            </Button>
            <Button disabled={disabled} onClick={() => void create(false)}>
              {t('proposal.create')}
            </Button>
          </div>
          <Button tone="primary" disabled={disabled} onClick={() => void create(true)}>
            {t('proposal.create_start')}
          </Button>
        </>
      )}
    </section>
  );
}
