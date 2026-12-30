// The Board of one project: which one, and the way back to all of them.

import type { BoardView } from '../api/types/BoardView';
import { useWords } from '../i18n/strings';
import { chooseProject } from '../state/project';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { MenuSheet } from '../ui/menu';

export function ProjectSheet({ board, onClose }: { board: BoardView; onClose: () => void }) {
  const { t } = useWords();
  const choose = (id: string | null) => {
    chooseProject(id);
    onClose();
  };
  return (
    <MenuSheet
      title={t('project.title')}
      close={t('common.close')}
      groups={[
        [{ icon: 'list-todo', label: t('project.all'), chosen: board.project === null, act: () => choose(null) }],
        board.projects.map((one) => ({
          icon: 'folder',
          label: one.name,
          hint: one.detail,
          chosen: board.project?.id === one.id,
          act: () => choose(one.id),
        })),
      ]}
      onClose={onClose}
    />
  );
}

/** Over the tasks, so that nobody thinks they are all there. */
export function ProjectBar({ name }: { name: string }) {
  const { t } = useWords();
  return (
    <div className="gl-filter">
      <h2>{name}</h2>
      <Button onClick={() => chooseProject(null)}>
        <Icon name="x" size={16} />
        {t('project.all')}
      </Button>
    </div>
  );
}
