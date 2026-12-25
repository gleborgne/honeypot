// The points to review across the tasks: what "5 points to review" of the Board opens.

import { api } from '../api/client';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Empty } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Loaded, Screen } from '../ui/layout';
import { PointCard, PointRow } from './points-parts';
import { Head } from './reading';

export function ToCheck() {
  const read = useResource('to-check', api.toCheck);
  const view = read.data;
  return (
    <Screen className="points" header={<Head title={view?.title ?? ''} home="#/" />}>
      <Loaded resource={read}>
        {(found) => (
          <>
            {found.count === 0 ? <Empty title={found.title} /> : <p className="meta">{found.hint}</p>}
            {found.tasks.map((task) => (
              <section className="gl-list" key={task.task}>
                <div>
                  <GroupTitle title={task.title} count={task.rows.length}>
                    <a className="gl-all" href={href('tasks', task.task)}>
                      {task.open}
                    </a>
                  </GroupTitle>
                  {task.project ? <span className="meta">{task.project}</span> : null}
                </div>
                <PointCard>
                  {task.rows.map((row) => (
                    <PointRow key={row.key.id} task={task.task} row={row} />
                  ))}
                </PointCard>
              </section>
            ))}
            <a className="btn btn-secondary" href="#/">
              {found.all}
            </a>
          </>
        )}
      </Loaded>
    </Screen>
  );
}
