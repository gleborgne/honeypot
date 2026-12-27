// What each kind of request shows above its buttons.

import { useId, useState } from 'react';
import type { Choice } from '../api/types/Choice';
import type { HandEditsPart } from '../api/types/HandEditsPart';
import type { PermissionPart } from '../api/types/PermissionPart';
import type { PlanPart } from '../api/types/PlanPart';
import type { ReviewPart } from '../api/types/ReviewPart';
import { useWords } from '../i18n/strings';
import { href } from '../state/router';
import { Notice } from '../ui/controls';
import { Icon } from '../ui/icons';
import { Markdown } from '../ui/markdown';

/** Longer than this, a command hides the buttons and the warning. */
const LONG_COMMAND = { characters: 160, lines: 4 };

const isLong = (command: string) => command.length > LONG_COMMAND.characters || command.split('\n').length > LONG_COMMAND.lines;

/** First what it does and what it risks, in words, then the command itself: never cut without saying so. */
export function Permission({ part }: { part: PermissionPart }) {
  const { t } = useWords();
  const id = useId();
  const [whole, setWhole] = useState(false);
  const long = isLong(part.command);
  return (
    <>
      <p className="strong">{part.says}</p>
      <div className={`risk${part.risk ? '' : ' harmless'}`}>
        {part.risk ? <strong>{part.risk}</strong> : null}
        {part.acts.length > 0 ? (
          <div className="risk-acts">
            <span>{t('request.acts')}</span>
            <ul>
              {part.acts.map((act, index) => (
                <li key={index}>
                  <code>{act}</code>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        <code id={id} className={long && !whole ? 'risk-folded' : undefined}>
          {part.command}
        </code>
        {long ? (
          <button type="button" className="risk-more" aria-expanded={whole} aria-controls={id} onClick={() => setWhole(!whole)}>
            {t(whole ? 'request.hide_command' : 'request.show_command')}
          </button>
        ) : null}
      </div>
      {part.facts.length > 0 ? (
        <dl className="facts">
          {part.facts.map((fact) => (
            <div key={fact.label}>
              <dt>{fact.label}</dt>
              <dd>{fact.value}</dd>
            </div>
          ))}
        </dl>
      ) : null}
    </>
  );
}

/** What each answer does, when its label does not say it all. */
export function Explained({ choices }: { choices: Choice[] }) {
  const explained = choices.filter((choice) => choice.explains);
  if (explained.length === 0) return null;
  return (
    <dl className="facts explained">
      {explained.map((choice) => (
        <div key={choice.kind}>
          <dt>{choice.label}</dt>
          <dd>{choice.explains}</dd>
        </div>
      ))}
    </dl>
  );
}

/** The agent itself wrote which one it recommends, at the end of the option: nothing else says it. */
const RECOMMENDED = /\s*\((?:recommended|recommandée?|conseillée?)\)\s*$/i;

export function Question({ options, picked, pick, disabled }: {
  options: string[];
  picked: string;
  pick: (option: string) => void;
  disabled: boolean;
}) {
  const { t } = useWords();
  if (options.length === 0) return null;
  return (
    <fieldset className="options" disabled={disabled}>
      <legend className="sr-only">{t('request.options')}</legend>
      {options.map((option) => (
        <label key={option}>
          <input type="radio" name="option" checked={picked === option} onChange={() => pick(option)} />
          <span>{option.replace(RECOMMENDED, '') || option}</span>
          {RECOMMENDED.test(option) ? <span className="tag">{t('request.recommended')}</span> : null}
        </label>
      ))}
    </fieldset>
  );
}

const CRITERION_ICON = { true: 'circle-check', false: 'triangle-alert', null: 'circle' } as const;

export function HandEdits({ part }: { part: HandEditsPart }) {
  return (
    <section className="section">
      <h3>{part.title}</h3>
      <ul className="criteria">
        {part.lines.map((line) => (
          <li key={line.text}>
            <Icon name="file-text" />
            <span>
              {line.text}
              <span className="meta">{line.detail}</span>
            </span>
          </li>
        ))}
      </ul>
      {part.notes.map((note) => (
        <p key={note} className="subtle">
          {note}
        </p>
      ))}
      {part.put_aside ? (
        <Notice tone="danger" icon="triangle-alert">
          {part.put_aside}
        </Notice>
      ) : null}
    </section>
  );
}

export function Review({ part, request }: { part: ReviewPart; request: string }) {
  const words = useWords();
  const { t } = words;
  return (
    <>
      {part.verdict ? (
        <Notice tone={part.approved ? 'ok' : 'danger'} icon={part.approved ? 'check' : 'triangle-alert'}>
          <strong>{part.verdict}</strong>
        </Notice>
      ) : null}
      {part.summary ? <Markdown text={part.summary} /> : null}
      {part.criteria.length > 0 ? (
        <section className="section">
          <h3>{t('request.criteria')}</h3>
          <ul className="criteria">
            {part.criteria.map((criterion) => (
              <li key={criterion.text} className={`met-${criterion.met}`}>
                <Icon name={CRITERION_ICON[`${criterion.met}`]} />
                <span>
                  {criterion.text}
                  <span className="meta">{criterion.proof}</span>
                </span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {part.unreadable ? (
        <Notice tone="danger" icon="triangle-alert">
          {part.unreadable}
        </Notice>
      ) : (
        <a className="row-card" href={href('requests', request, 'diff')}>
          <Icon name="file-text" />
          <span className="grow">{words.plural('request.files', part.files)}</span>
          <code className="added">+{part.added}</code>
          <code className="removed">−{part.removed}</code>
          <Icon name="chevron-right" size={18} />
        </a>
      )}
    </>
  );
}

export function Plan({ part }: { part: PlanPart }) {
  const { t } = useWords();
  return (
    <section className="section">
      <h3>{part.title}</h3>
      <ol className="plan">
        {part.steps.map((step, index) => (
          <li key={index}>{step}</li>
        ))}
      </ol>
      {part.criteria.length > 0 ? (
        <>
          <h3>{t('request.criteria')}</h3>
          <ul className="plan">
            {part.criteria.map((criterion, index) => (
              <li key={index}>{criterion}</li>
            ))}
          </ul>
        </>
      ) : null}
    </section>
  );
}
