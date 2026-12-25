// The questions a document asks. One also asked in the conversation is the same card: the PC sends
// the answer to both.

import { useState } from 'react';
import { api } from '../api/client';
import type { QuestionAnswerBody } from '../api/types/QuestionAnswerBody';
import type { QuestionView } from '../api/types/QuestionView';
import { useWords } from '../i18n/strings';
import { refresh } from '../state/resource';
import { documentHref } from '../state/router';
import { Button, Notice } from '../ui/controls';
import { useOnline } from '../ui/layout';
import { WritingSheet } from '../ui/writing';
import { failure } from './failure';
import { useShiftGuard, type Guard } from './quick-answer';

type Common = { task: string; question: QuestionView; fresh: boolean; guard: Guard; said: (text: string) => void };

/** The choices, and one's own words. */
function Answers({ task, question, fresh, guard, said, keep }: Common & { keep?: () => void }) {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const [writing, setWriting] = useState(false);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const blocked = !fresh || !online;

  const send = async (body: QuestionAnswerBody) => {
    if (!guard.open()) return;
    setBusy(true);
    setProblem(null);
    try {
      await api.answerQuestion(task, question.document, question.id, body);
      setWriting(false);
      said(t('answered.reply'));
      keep?.();
    } catch (error) {
      setProblem(failure(words, error as Error, body.text !== undefined));
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const write = question.choices.length > 0 ? null : (
    <Button disabled={blocked || busy} onClick={() => setWriting(true)}>
      {t('question.reply')}
    </Button>
  );
  return (
    <>
      {problem && !writing ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
      <div className="buttons gl-buttons">
        {question.choices.map((choice) => (
          <Button
            key={choice.id}
            tone={choice.recommended ? 'primary' : 'secondary'}
            disabled={blocked || busy}
            onClick={() => void send({ option: choice.id })}
          >
            <span>
              {choice.label}
              {choice.recommended ? <span className="sr-only">, {choice.recommended}</span> : null}
            </span>
          </Button>
        ))}
        {write}
      </div>
      {write ? null : (
        <button type="button" className="gl-quiet" disabled={blocked || busy} onClick={() => setWriting(true)}>
          {t('task.other_answer')}
        </button>
      )}
      {keep ? (
        <button type="button" className="gl-quiet" onClick={keep}>
          {t('question.keep')}
        </button>
      ) : null}
      {writing ? (
        <WritingSheet
          title={t(write ? 'question.reply' : 'task.other_answer')}
          about={question.text}
          placeholder={t('request.answer_placeholder')}
          send={t('write.send')}
          text={text}
          edit={setText}
          busy={busy}
          blocked={!fresh}
          problem={problem}
          done={() => void send({ text: text.trim() })}
          onClose={() => setWriting(false)}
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
  const [changing, setChanging] = useState(false);
  const { answered } = question;
  if (!answered) return null;
  return (
    <li>
      <p>{question.text}</p>
      <p className="lb-answer">
        <strong>{answered.text}</strong>
        {answered.change && !changing ? (
          <button type="button" className="gl-link" aria-label={`${answered.change}: ${question.text}`} onClick={() => setChanging(true)}>
            {answered.change}
          </button>
        ) : null}
      </p>
      {answered.note ? <p className="gl-small">{answered.note}</p> : null}
      {changing && answered.change ? <Answers {...props} keep={() => setChanging(false)} /> : null}
    </li>
  );
}

/** `here`: on the page of the document that asks. */
export function Questions({ task, questions, fresh, here = false }: {
  task: string;
  questions: QuestionView[];
  fresh: boolean;
  here?: boolean;
}) {
  const { t } = useWords();
  const open = questions.filter((question) => !question.answered);
  const answered = questions.filter((question) => question.answered);
  const id = (question: QuestionView) => `${question.document}/${question.id}`;
  const guard = useShiftGuard(open.map(id));
  const [said, setSaid] = useState('');
  return (
    <>
      <p className="sr-only" role="status">
        {said}
      </p>
      {open.map((question) => (
        <Open key={id(question)} task={task} question={question} fresh={fresh} guard={guard} said={setSaid} here={here} />
      ))}
      {answered.length > 0 ? (
        <section className="card gl-card">
          <h2 className="gl-small">{t('question.answered')}</h2>
          <ul className="lb-answered">
            {answered.map((question) => (
              <Answered key={id(question)} task={task} question={question} fresh={fresh} guard={guard} said={setSaid} />
            ))}
          </ul>
        </section>
      ) : null}
    </>
  );
}
