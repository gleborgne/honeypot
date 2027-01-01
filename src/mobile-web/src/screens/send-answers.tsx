// The button that sends the answers to the questions of the documents, all in one message. It wakes
// up the agent that asks.

import { api } from '../api/client';
import type { QuestionView } from '../api/types/QuestionView';
import { useWords } from '../i18n/strings';
import { chosenIn, readyIn, sentFrom } from '../state/answers';
import { useStore } from '../state/store';
import { Button } from '../ui/controls';
import { Icon } from '../ui/icons';
import { useDoing } from './doing';

/** Sends what is ready, if anything is. The same answers sent again do nothing more. */
export async function sendAnswers(task: string, questions: QuestionView[]): Promise<void> {
  const before = chosenIn(task).get();
  const { answers, kept } = readyIn(before, questions);
  if (answers.length + kept === 0) return;
  await api.sendAnswers(task, { answers });
  sentFrom(task, before);
}

/** Over the message box, as long as an answer waits to be sent. */
export function SendAnswers({ task, questions, fresh }: { task: string; questions: QuestionView[]; fresh: boolean }) {
  const { t, plural } = useWords();
  const { run, disabled } = useDoing();
  const { answers, kept, left } = readyIn(useStore(chosenIn(task)), questions);
  const count = answers.length + kept;
  if (count === 0) return null;
  return (
    <section className="foot answers-bar">
      <p role="status">
        {plural(answers.length > 0 ? 'question.ready' : 'question.kept', count)}
        {left > 0 ? <span className="gl-small"> · {plural('question.left', left)}</span> : null}
      </p>
      <Button tone="primary" disabled={disabled || !fresh} onClick={() => void run(() => sendAnswers(task, questions), t('question.sent'))}>
        <Icon name="arrow-up" size={18} /> {plural('question.send', count)}
      </Button>
    </section>
  );
}
