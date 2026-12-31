// What a task did: the text of where it stands, what its last run gave, and its batches.

import { useState } from 'react';
import type { BatchView } from '../api/types/BatchView';
import type { LogbookPage } from '../api/types/LogbookPage';
import type { MeasureView } from '../api/types/MeasureView';
import type { ReportView } from '../api/types/ReportView';
import type { StandingView } from '../api/types/StandingView';
import { useWords } from '../i18n/strings';
import { documentHref, href } from '../state/router';
import { Facts } from '../ui/facts';
import { GroupTitle, Measure } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Markdown } from '../ui/markdown';
import { NoteTools } from './note';

/** "Where it stands", or "What was done" once the task is over. */
export function Told({ standing, measure, task, factsOnly = false }: {
  standing: StandingView; measure: MeasureView | null; task: string; factsOnly?: boolean;
}) {
  if (factsOnly && !measure && standing.facts.length === 0) return null;
  return (
    <section className="card gl-card">
      {factsOnly ? null : (
        <>
          <div className="gl-head">
            <h2 className="gl-title">{standing.title}</h2>
            {standing.when ? <span className="gl-when">{standing.when}</span> : null}
          </div>
          <Markdown text={standing.text} />
        </>
      )}
      {measure ? <Measure measure={measure} /> : null}
      <Facts facts={standing.facts} task={task} changes={href('tasks', task, 'diff')} />
      {!factsOnly && standing.author ? <span className="gl-small">{standing.author}</span> : null}
      {!factsOnly && standing.before ? <span className="gl-small">{standing.before}</span> : null}
      {!factsOnly && standing.document ? (
        <a className="gl-link lb-link" href={documentHref(task, standing.document.name)}>
          {standing.document.title}
        </a>
      ) : null}
    </section>
  );
}

/** What a run gave: before a review, or when it stopped. */
export function Report({ report, task, changes }: { report: ReportView; task: string; changes: string }) {
  const { t } = useWords();
  const { document } = report;
  return (
    <section className="card gl-card">
      <div className="gl-head">
        {report.failed ? (
          <span className="gl-alert">
            <Icon name="circle-x" size={16} />
          </span>
        ) : null}
        <h2 className="gl-title lb-whole">{report.title}</h2>
      </div>
      {report.text ? <Markdown text={report.text} /> : null}
      <Facts facts={report.facts} task={task} changes={changes} />
      {report.notes.map((note, index) => (
        <p key={index} className="gl-small">
          {note}
        </p>
      ))}
      {report.author ? <span className="gl-small">{report.author}</span> : null}
      {document ? (
        <a className="gl-link lb-link" href={documentHref(task, document.name, document.version)}>
          {t('logbook.read_document')}
        </a>
      ) : null}
    </section>
  );
}

function BatchBody({ batch, task }: { batch: BatchView; task: string }) {
  return (
    <>
      {batch.rows.length > 0 ? (
        <dl className="lb-rows">
          {batch.rows.map((row, index) => (
            <div key={index}>
              <dt>{row.label}</dt>
              {row.lines.map((line, at) => (
                <dd key={at}>
                  {line.text}
                  {line.answer ? <strong> {line.answer}</strong> : null}
                  {line.when ? <span className="gl-small"> {line.when}</span> : null}
                </dd>
              ))}
            </div>
          ))}
        </dl>
      ) : null}
      {batch.writing ? <span className="gl-small">{batch.writing}</span> : null}
      {batch.stopped ? <span className="gl-small gl-alert">{batch.stopped}</span> : null}
      {batch.author ? <span className="gl-small">{batch.author}</span> : null}
      <Facts facts={batch.facts} task={task} changes={href('tasks', task, 'diff')} />
      <NoteTools batch={batch} task={task} />
    </>
  );
}

function Batch({ batch, task }: { batch: BatchView; task: string }) {
  // The one read now does not fold because a newer one came.
  const [whole] = useState(batch.open);
  const [open, setOpen] = useState(false);
  if (whole) {
    return (
      <section className="card gl-card lb-batch">
        <div className="gl-head">
          <h3 className="gl-title lb-whole">{batch.title}</h3>
          <span className="gl-when">{batch.took}</span>
        </div>
        <BatchBody batch={batch} task={task} />
      </section>
    );
  }
  return (
    <details className="card gl-card lb-batch" open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>
        <h3>{batch.title}</h3>
        {open ? <span className="gl-when">{batch.took}</span> : batch.folded ? <span className="lb-folded">{batch.folded}</span> : null}
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={18} />
      </summary>
      <BatchBody batch={batch} task={task} />
    </details>
  );
}

export function Logbook({ log, task }: { log: LogbookPage; task: string }) {
  const { t } = useWords();
  const { current } = log;
  return (
    <section className="gl-list">
      <GroupTitle title={t('logbook.title')} />
      {current ? (
        <div className="card gl-card">
          <p className="lb-now">
            <span className={`gl-dot${current.turns ? ' gl-dot-moving' : ''}`} />
            <span>{current.text}</span>
          </p>
          {current.asked ? <span className="gl-small">{current.asked}</span> : null}
        </div>
      ) : null}
      {log.batches.map((batch) => (
        <Batch key={batch.number} batch={batch} task={task} />
      ))}
      {log.more ? <p className="gl-small">{log.more}</p> : null}
      {log.unavailable ? <p className="gl-small">{log.unavailable}</p> : null}
    </section>
  );
}
