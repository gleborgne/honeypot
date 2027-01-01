// The file of a task: what it changed and wrote, and what it was asked.

import { api } from '../api/client';
import type { TaskView } from '../api/types/TaskView';
import { useWords } from '../i18n/strings';
import { GIT_APART_MS, useResource } from '../state/resource';
import { documentHref, href } from '../state/router';
import { GroupTitle } from '../ui/glance';
import { Line, Lines } from '../ui/lines';
import { Markdown } from '../ui/markdown';
import { Logbook } from './logbook';

export function TaskFile({ task }: { task: TaskView }) {
  const { t } = useWords();
  // Read apart: git takes its time, and the rest of the task does not wait for it.
  const branches = useResource(`branches:${task.id}`, () => api.branches(task.id), true, true, GIT_APART_MS).data?.text;
  return (
    <div className="gl-list">
      <Lines>
        <Line to={href('tasks', task.id, 'diff')} icon="file-pen" tone="run" name={t('task.changes')} say={branches} />
      </Lines>
      {task.documents.length > 0 ? (
        <section className="gl-list">
          <GroupTitle title={t('task.documents')} count={task.documents.length} />
          <Lines>
            {task.documents.map((document) => (
              <Line key={document.name} to={documentHref(task.id, document.name)} icon="file-text" tone="run" name={document.title} />
            ))}
          </Lines>
        </section>
      ) : null}
      {task.logbook ? <Logbook log={task.logbook} task={task.id} /> : null}
      <section className="gl-list">
        <GroupTitle title={t('task.description')}>
          <a className="gl-quiet" href={href('tasks', task.id, 'request')}>
            {t('request_edit.edit')}
          </a>
        </GroupTitle>
        {task.description ? (
          <div className="card">
            <Markdown text={task.description} />
          </div>
        ) : null}
      </section>
    </div>
  );
}
