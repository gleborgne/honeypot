// The questions a document asks. One also asked in the conversation is the same card: the PC sends
// the answer to both. An answer is chosen here, and leaves with the others: see `SendAnswers`.

import { useEffect, useId, useState } from 'react';
import type { QuestionView } from '../api/types/QuestionView';
import { useWords } from '../i18n/strings';
import { choose, chosenFor, chosenIn, questionKey } from '../state/answers';
import { documentHref } from '../state/router';
import { useStore } from '../state/store';
import { Button } from '../ui/controls';
import { WritingSheet } from '../ui/writing';
import { useShiftGuard, type Guard } from './quick-answer';
import { reveal } from '../state/appear';

type Common = { task: string; question: QuestionView; guard: Guard };

/** The choices, and one's own words. */
function Answers({ task, question, guard, keep }: Common & { keep?: () => void }) {
  const { t } = useWords();
  const name = useId();
  const chosen = chosenFor(useStore(chosenIn(task)), question);
  const own = chosen && 'text' in chosen ? chosen.text : null;
  // The question as it was when the sheet opened: the words typed answer that one.
  const [writing, setWriting] = useState<QuestionView | null>(null);
  const [moved, setMoved] = useState(false);
  const [text, setText] = useState(own ?? '');

  const write = () => {
    setMoved(false);
    setWriting(question);
  };
  const done = (read: QuestionView) => {
    if (read.mark !== question.mark) {
      setMoved(true);
      return;
    }
    choose(task, question, { mark: question.mark, text: text.trim() });
    setWriting(null);
  };
  const choices = question.choices.length > 0;
  return (
    <>
      {choices || own !== null ? (
        <fieldset className="options" aria-label={question.text}>
          {question.choices.map((choice) => (
            <label key={choice.id}>
              <input
                type="radio"
                name={name}
                checked={chosen !== null && 'option' in chosen && chosen.option === choice.id}
                onChange={() => {
                  if (guard.open()) choose(task, question, { mark: question.mark, option: choice.id });
                }}
              />
              <span>{choice.label}</span>
              {choice.recommended ? <span className="tag">{choice.recommended}</span> : null}
            </label>
          ))}
          {own !== null ? (
            <label>
              <input type="radio" name={name} checked readOnly />
              <span className="own-words">{own}</span>
            </label>
          ) : null}
        </fieldset>
      ) : null}
      {choices || own !== null ? (
        <button type="button" className="gl-quiet" onClick={write}>
          {t(own !== null ? 'question.edit' : 'task.other_answer')}
        </button>
      ) : (
        <div className="buttons gl-buttons">
          <Button onClick={write}>{t('question.reply')}</Button>
        </div>
      )}
      {keep ? (
        <button type="button" className="gl-quiet" onClick={keep}>
          {t('question.keep')}
        </button>
      ) : null}
      {writing ? (
        <WritingSheet
          title={t(choices ? 'task.other_answer' : 'question.reply')}
          about={writing.text}
          placeholder={t('request.answer_placeholder')}
          send={t('question.use')}
          text={text}
          edit={setText}
          busy={false}
          problem={moved ? t('question.changed') : null}
          look={moved ? t('question.look_again') : null}
          done={() => done(writing)}
          onClose={() => setWriting(null)}
        />
      ) : null}
    </>
  );
}

function Open(props: Common & { here: boolean }) {
  const { question, task, here } = props;
  return (
    <section className={`card gl-card${question.mood === 'yours' ? ' waiting' : ''}`}>
      <div className="gl-head">
        {/* The document already has "To decide" over its cards. */}
        {here && question.mood !== 'yours' ? null : <h2 className="gl-title">{question.title}</h2>}
        <span className="gl-when">{question.detail}</span>
      </div>
      <p>{question.text}</p>
      {question.why ? <p className="gl-small">{question.why}</p> : null}
      <Answers {...props} />
      {here ? null : (
        <a className="gl-small lb-asked" href={documentHref(task, question.document)}>
          {question.asked}
        </a>
      )}
    </section>
  );
}

function Answered(props: Common) {
  const { question } = props;
  const [changing, setChanging] = useState(() => chosenFor(chosenIn(props.task).get(), question) !== null);
  const { answered } = question;
  const chosen = chosenFor(useStore(chosenIn(props.task)), question) !== null;
  // Sent, or given up.
  useEffect(() => {
    if (!chosen) setChanging(false);
  }, [chosen]);
  if (!answered) return null;
  return (
    <li>
      <p>{question.text}</p>
      <p className="lb-answer">
        <strong>{answered.text}</strong>
        {answered.change && !changing ? (
          <button type="button" className="gl-link" aria-label={`${answered.change}: ${question.text}`} onClick={(event) => reveal(event.currentTarget.closest('li'), () => setChanging(true))}>
            {answered.change}
          </button>
        ) : null}
      </p>
      {answered.note ? <p className="gl-small">{answered.note}</p> : null}
      {changing && answered.change ? (
        <Answers
          {...props}
          keep={() => {
            choose(props.task, question, null);
            setChanging(false);
          }}
        />
      ) : null}
    </li>
  );
}

/** `here`: on the page of the document that asks. */
export function Questions({ task, questions, here = false }: {
  task: string;
  questions: QuestionView[];
  here?: boolean;
}) {
  const { t } = useWords();
  const open = questions.filter((question) => !question.answered);
  const answered = questions.filter((question) => question.answered);
  // The mark too: a question written again under the finger is another one.
  const guard = useShiftGuard(open.map((question) => `${questionKey(question)}/${question.mark}`));
  return (
    <>
      {open.map((question) => (
        <Open key={questionKey(question)} task={task} question={question} guard={guard} here={here} />
      ))}
      {answered.length > 0 ? (
        <section className="card gl-card">
          <h2 className="gl-small">{t('question.answered')}</h2>
          <ul className="lb-answered">
            {answered.map((question) => (
              <Answered key={questionKey(question)} task={task} question={question} guard={guard} />
            ))}
          </ul>
        </section>
      ) : null}
    </>
  );
}
