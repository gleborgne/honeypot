// The last report of a task: what was done, what is left for the human, and one button to read it all.

import type { LatestReportView } from '../api/types/LatestReportView';
import { useWords } from '../i18n/strings';
import { documentHref } from '../state/router';
import { ButtonLink } from '../ui/controls';

export function LatestReport({ report, task }: { report: LatestReportView; task: string }) {
  const { t } = useWords();
  return (
    <section className="card gl-card">
      <div className="gl-head">
        <h2 className="gl-title">{t('report.title')}</h2>
        <span className="gl-when">{report.when}</span>
      </div>
      <strong>{report.title}</strong>
      {report.text ? <p>{report.text}</p> : null}
      {report.attention ? (
        <p>
          <strong>{t('report.attention')}</strong> {report.attention}
        </p>
      ) : null}
      {report.unread || report.changed ? (
        <span className="gl-small">{[report.unread ? t('report.unread') : null, report.changed].filter(Boolean).join(' · ')}</span>
      ) : null}
      {/* Dark until it is read: after that, it no longer calls. */}
      <ButtonLink tone={report.unread ? 'primary' : 'secondary'} to={documentHref(task, report.document)}>
        {t('report.read')}
      </ButtonLink>
    </section>
  );
}
