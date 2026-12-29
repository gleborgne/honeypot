// A task's latest request and what the journal says of its steps.

import '../styles/request-standing.css';
import { useRef, useState } from 'react';
import { api } from '../api/client';
import type { RequestStageView } from '../api/types/RequestStageView';
import type { RequestStandingView } from '../api/types/RequestStandingView';
import type { RequestStepLink } from '../api/types/RequestStepLink';
import type { RequestStepView } from '../api/types/RequestStepView';
import { useWords } from '../i18n/strings';

function Step({ task, step }: { task: string; step: RequestStageView }) {
  const { t } = useWords();
  const [detail, setDetail] = useState<RequestStepView | null>();
  const latest = useRef(0);
  const load = (link: RequestStepLink) => {
    const id = ++latest.current;
    const show = (detail: RequestStepView | null) => {
      if (latest.current === id) setDetail(detail);
    };
    setDetail(undefined);
    void api.requestStep(task, link).then(show, () => show(null));
  };
  const head = (
    <>
      <span className="request-mark" aria-hidden="true">{step.marker}</span>
      <span className="request-step-name">
        <b>{step.title}</b>
        {step.detail ? <small>{step.detail}</small> : null}
      </span>
      {step.duration ? <small className="request-duration">{step.duration}</small> : null}
    </>
  );
  const kind = step.done ? ' request-step--done' : step.marker === '•' ? ' request-step--active' : step.marker === '?' ? ' request-step--waiting' : '';
  const { link } = step;
  if (!link) return <div className={`request-step${kind}`}><div className="request-step-head">{head}</div></div>;
  return (
    <details className={`request-step${kind}`} onToggle={(event) => {
      if (event.currentTarget.open) load(link);
    }}>
      <summary tabIndex={0} className="request-step-head">{head}</summary>
      <div className="request-evidence" aria-live="polite">
        {detail === undefined ? <small role="status">{t('common.loading')}</small> :
          detail === null ? <small>{t('standing.evidence_failed')}</small> :
          detail.evidence.length === 0 ? <small>{t('standing.evidence_empty')}</small> :
          <dl>{detail.evidence.map(([label, text], index) => (
            <div key={index}><dt>{label}</dt><dd>{text}</dd></div>
          ))}</dl>}
      </div>
    </details>
  );
}

export function RequestStanding({ task, view }: { task: string; view: RequestStandingView }) {
  return (
    <section className="card request-standing">
      <header className="gl-head">
        <h2 className="gl-title">{view.title}</h2>
        <span className="gl-when">{view.when}</span>
      </header>
      <dl className="request-lines">
        {view.lines.map(([label, value], index) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>
              <span className={index === 2 && view.running ? 'request-running' : index === 3 && view.waiting ? 'request-awaits' : undefined}>
                {value}
              </span>
              {index === 2 && view.now_detail ? <small>{view.now_detail}</small> : null}
            </dd>
          </div>
        ))}
      </dl>
      {view.team.map(([name, line], index) => (
        <div className="request-person" key={index}><b>{name}</b><small>{line}</small></div>
      ))}
      {view.stages ? (
        <details className="request-level">
          <summary tabIndex={0}>{view.stages}</summary>
          {view.steps.map((step, index) => (
            <Step key={step.link ? `${step.link.execution}/${step.link.agent}/${step.link.seq}/${index}` : `pending-${index}`} task={task} step={step} />
          ))}
        </details>
      ) : null}
      {view.history ? (
        <details className="request-level">
          <summary tabIndex={0}>{view.history}</summary>
          {view.earlier.map(([title, detail, result], index) => (
            <div className="request-past" key={index}><b>{title}</b><small>{detail}</small>{result ? <small>{result}</small> : null}</div>
          ))}
        </details>
      ) : null}
    </section>
  );
}
