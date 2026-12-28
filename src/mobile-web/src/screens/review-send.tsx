// The two answers of a guided review: the sheet of the corrections, the choices over the
// points still open, what the PC refuses and the ways out of it.

import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { api } from '../api/client';
import { newKey } from '../api/key';
import type { Confirm } from '../api/types/Confirm';
import type { GuidedAnswer } from '../api/types/GuidedAnswer';
import type { GuidedChoice } from '../api/types/GuidedChoice';
import type { GuidedDone } from '../api/types/GuidedDone';
import type { GuidedLeavingKind } from '../api/types/GuidedLeavingKind';
import type { GuidedOpen } from '../api/types/GuidedOpen';
import type { GuidedRefused } from '../api/types/GuidedRefused';
import type { GuidedView } from '../api/types/GuidedView';
import type { GuidedWay } from '../api/types/GuidedWay';
import { useWords } from '../i18n/strings';
import { flush, keepMine, message, sent, takeOther, write, type Message } from '../state/review-message';
import { reviewChanged, showCode, shownOf } from '../state/request-memory';
import { refresh } from '../state/resource';
import { go, href } from '../state/router';
import { useStore } from '../state/store';
import { Button, IconButton, Notice } from '../ui/controls';
import { Icon, type IconName } from '../ui/icons';
import { useOnline } from '../ui/layout';
import { ARM_MS, Sheet, useConfirm, type ConfirmSpec } from '../ui/sheet';
import { failure } from './failure';
import { CodeMoved } from './review-shared';

/** What was asked, so that "send anyway" and "retry" ask the same again. */
type Asked = { what: 'corrections' } | { what: 'approve'; open: GuidedChoice | null };

const LEAVING: Record<GuidedLeavingKind, IconName> = { redo: 'undo-2', comments: 'message-circle', passages: 'file-code', points: 'circle' };

const CHOICES: Record<GuidedChoice, IconName> = { send_back: 'undo-2', new_task: 'external-link', accept: 'check', mark_done: 'check' };

function Conflict({ text, take, keep, other, theirs, mine, busy }: {
  text: string;
  take: string;
  keep: string;
  other: string;
  theirs: () => void;
  mine: () => void;
  busy: boolean;
}) {
  return (
    <div className="rv-conflict">
      <Notice tone="danger" icon="triangle-alert">
        {text}
      </Notice>
      <blockquote className="writing-about">{other}</blockquote>
      <div className="buttons">
        <Button disabled={busy} onClick={theirs}>
          {take}
        </Button>
        <Button disabled={busy} onClick={mine}>
          {keep}
        </Button>
      </div>
    </div>
  );
}

function ChoicesSheet({ open, off, pick, onClose }: { open: GuidedOpen; off: boolean; pick: (choice: GuidedChoice) => void; onClose: () => void }) {
  const id = useId();
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <div className="writing-head">
        <h2 id={id}>{open.title}</h2>
        <IconButton icon="x" label={open.back} onClick={onClose} data-first />
      </div>
      {open.note ? <p className="meta">{open.note}</p> : null}
      <div className="rv-choices">
        {open.choices.map((line) => (
          <button type="button" key={line.choice} disabled={off} onClick={() => pick(line.choice)}>
            <Icon name={CHOICES[line.choice]} size={18} />
            <span>
              <strong>{line.label}</strong>
              <span className="meta">{line.detail}</span>
            </span>
          </button>
        ))}
      </div>
    </Sheet>
  );
}

function CorrectionsSheet({ view, written, edit, off, busy, above, send, onClose }: {
  view: GuidedView;
  written: Message;
  edit: (text: string) => void;
  off: boolean;
  busy: boolean;
  /** What was refused, or has to be chosen first. */
  above: ReactNode;
  send: () => void;
  onClose: () => void;
}) {
  const { t } = useWords();
  const online = useOnline();
  const id = useId();
  const sheet = view.corrections;
  const why = written.text.trim() === '' ? sheet.why_without_message : null;
  const ready = !off && !why;
  return (
    <Sheet labelledBy={id} onClose={onClose}>
      <form
        className="writing"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) send();
        }}
      >
        <div className="writing-head">
          <h2 id={id}>{sheet.title}</h2>
          <IconButton icon="x" label={t('common.close')} onClick={onClose} />
        </div>
        <textarea
          className="field writing-field"
          rows={3}
          data-first
          aria-label={sheet.title}
          placeholder={sheet.placeholder}
          value={written.text}
          readOnly={busy}
          onChange={(event) => edit(event.target.value)}
        />
        {sheet.leaving.length > 0 ? (
          <>
            <h3 className="meta">{sheet.also}</h3>
            <ul className="rv-leaving">
              {sheet.leaving.map((line, index) => (
                <li key={index}>
                  <Icon name={LEAVING[line.kind]} size={16} />
                  <span>
                    {line.text}
                    {line.note ? <span className="meta">{line.note}</span> : null}
                  </span>
                </li>
              ))}
            </ul>
          </>
        ) : null}
        {sheet.edits ? (
          <Notice tone="danger" icon="triangle-alert">
            <strong>{sheet.edits.title}</strong>
            {sheet.edits.sentences.map((sentence) => (
              <span key={sentence} className="rv-line">
                {sentence}
              </span>
            ))}
          </Notice>
        ) : null}
        {sheet.stays ? <p className="meta">{sheet.stays}</p> : null}
        {above}
        {online ? null : (
          <Notice tone="muted" icon="cloud-off">
            {t('offline.no_answer')}
          </Notice>
        )}
        {why ? <p className="meta">{why}</p> : null}
        <div className="rv-send">
          <Button tone="primary" type="submit" disabled={!ready}>
            {busy ? <Icon name="loader-circle" size={18} /> : null}
            {sheet.send}
          </Button>
          <Button onClick={onClose}>{sheet.cancel}</Button>
        </div>
      </form>
    </Sheet>
  );
}

/**
 * `changed`: the code is no longer the one that was shown. `blocking`: what the reviewer wants
 * changed, the first words of the message when there are none.
 */
export function useAnswer(id: string, view: GuidedView, fresh: boolean, changed: boolean, blocking: string | null): { foot: ReactNode; sheets: ReactNode; done: GuidedDone | null } {
  const words = useWords();
  const { t } = words;
  const online = useOnline();
  const written = useStore(message(id));
  const [sheet, setSheet] = useState<'corrections' | 'choices' | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<{ refused: GuidedRefused; asked: Asked } | null>(null);
  const [done, setDone] = useState<GuidedDone | null>(null);
  // The same key as long as the same thing is sent: a lost answer does not do it twice.
  const key = useRef({ of: '', key: '' });
  const confirm = useConfirm(!online || !fresh);
  const off = !online || !fresh || busy || view.held !== null;

  // What was typed while the PC did not answer goes to it once it does.
  const pending = written.known && written.text !== written.saved && !written.conflict;
  useEffect(() => {
    if (online && fresh && pending) void flush(id).catch(() => {});
  }, [id, online, fresh]);

  const fail = (error: unknown) => setProblem(failure(words, error as Error, true));

  const spec = (asked: Confirm, button: string): ConfirmSpec => ({
    title: asked.title,
    text: asked.text,
    safe: t('common.cancel'),
    button: asked.button || button,
  });

  const send = async (asked: Asked, shown: GuidedView = view) => {
    setProblem(null);
    setRefusal(null);
    const changes = asked.what === 'corrections' || asked.open === 'send_back';
    const ask = changes ? shown.confirm_changes : shown.confirm_approve;
    if (ask && !(await confirm.ask(spec(ask, changes ? shown.corrections.send : shown.foot.approve.label)))) return;
    setBusy(true);
    try {
      // The save still on its way goes first: else the PC refuses the answer because of it.
      if (!(await flush(id))) return;
      const { text, revision } = message(id).get();
      // What was shown, not what was read since: the PC says when the code moved, with the ways out.
      const body = { ...shownOf(id), revision, message: text, confirmed: ask !== null };
      const of = JSON.stringify([asked, body]);
      if (key.current.of !== of) key.current = { of, key: newKey() };
      const answer: GuidedAnswer =
        asked.what === 'corrections'
          ? await api.reviewCorrections(id, { key: key.current.key, ...body })
          : await api.reviewApprove(id, { key: key.current.key, ...body, open: asked.open });
      // Answered, one way or the other: what is sent next is new.
      key.current = { of: '', key: '' };
      if (answer.done) {
        sent(id);
        setSheet(null);
        setDone(answer.done);
      } else if (answer.refused) {
        const ways = answer.refused.ways.map((way) => way.way);
        if (ways.includes('choose')) setSheet('choices');
        else if (asked.what === 'approve') setSheet(null);
        setRefusal({ refused: answer.refused, asked });
      }
    } catch (error) {
      setSheet(asked.what === 'corrections' ? 'corrections' : null);
      fail(error);
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const prefilled = useRef<{ text: string; from: number } | null>(null);
  const correct = () => {
    const now = message(id).get();
    // Points to do again already say what to change: nothing is added to them.
    if (blocking && now.known && !now.conflict && now.text.trim() === '' && view.corrections.leaving.length === 0) {
      prefilled.current = { text: blocking, from: Date.now() + ARM_MS };
      write(id, blocking);
    }
    setSheet('corrections');
  };
  /** Words the person neither wrote nor changed do not stay as theirs. */
  const leave = () => {
    if (prefilled.current && message(id).get().text === prefilled.current.text) write(id, '');
    prefilled.current = null;
    setSheet(null);
    void flush(id).catch(() => {});
  };

  /** Reads the review again, then does what needs it. */
  const again = async (then: (fresh: GuidedView) => unknown) => {
    setBusy(true);
    try {
      await then(await api.review(id));
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const follow = (way: GuidedWay, asked: Asked) => {
    setRefusal(null);
    switch (way) {
      case 'choose':
        return setSheet('choices');
      case 'take_other':
        return void again((now) => takeOther(id, now.draft));
      case 'keep_mine':
        return void again((now) => keepMine(id, now.draft));
      case 'look':
        setSheet(null);
        // The same code: what changed is on this screen, which is read again.
        return void again((now) => {
          if (now.seen !== shownOf(id).seen) go(href('requests', id, 'diff'));
        });
      case 'whole_code':
        setSheet(null);
        return go(href('requests', id, 'diff'));
      case 'send_anyway':
        // Said yes to, without looking: the answer is about the code this screen knows of. What
        // moved since the last read is refused again, and asked again.
        showCode(id, view.seen);
        reviewChanged(id, view.seen, view.documents, fresh);
        return void send(asked);
      case 'retry':
        return void again((now) => send(asked, now));
      case 'write':
        return correct();
      case 'leave':
        return go('#/');
      case 'close':
        return setSheet(null);
    }
  };

  const conflict = written.conflict;
  const above = (
    <>
      {conflict ? (
        <Conflict
          text={conflict.text}
          take={conflict.take}
          keep={conflict.keep}
          other={conflict.message}
          busy={busy}
          theirs={() => takeOther(id, { message: conflict.message, revision: written.revision })}
          mine={() => void keepMine(id, { message: conflict.message, revision: written.revision }).catch(fail)}
        />
      ) : null}
      {refusal ? (
        <div className="rv-conflict">
          <Notice tone="danger" icon="triangle-alert">
            {refusal.refused.text}
          </Notice>
          <div className="buttons">
            {refusal.refused.ways.map((way) => (
              <Button key={way.way} disabled={busy || !online} onClick={() => follow(way.way, refusal.asked)}>
                {way.label}
              </Button>
            ))}
          </div>
        </div>
      ) : null}
      {problem ? (
        <Notice tone="danger" icon="triangle-alert">
          {problem}
        </Notice>
      ) : null}
    </>
  );

  const approve = () => {
    setProblem(null);
    setRefusal(null);
    if (view.open) return setSheet('choices');
    void send({ what: 'approve', open: null });
  };

  const { foot } = view;
  const open = refusal?.refused.open ?? view.open;
  return {
    done,
    foot: (
      <>
        {view.held ? (
          <Notice tone="danger" icon="clock">
            {view.held}
          </Notice>
        ) : null}
        {changed && !refusal && sheet !== 'corrections' ? <CodeMoved id={id} /> : null}
        {sheet === 'corrections' ? null : above}
        {foot.text ? <p className="meta">{foot.text}</p> : null}
        <div className="buttons rv-foot">
          <Button tone={foot.corrections.dark ? 'primary' : 'secondary'} disabled={!foot.corrections.enabled || view.held !== null} onClick={correct}>
            {foot.corrections.label}
          </Button>
          <Button tone={foot.approve.dark ? 'primary' : 'secondary'} disabled={off || !foot.approve.enabled || view.unreadable !== null} onClick={approve}>
            <Icon name="check" size={16} />
            {foot.approve.label}
          </Button>
        </div>
        {online ? null : <p className="note">{t('offline.no_answer')}</p>}
      </>
    ),
    sheets: (
      <>
        {sheet === 'corrections' ? (
          <CorrectionsSheet
            view={view}
            written={written}
            edit={(text) => {
              setProblem(null);
              write(id, text);
            }}
            off={off || !!conflict}
            busy={busy}
            above={above}
            send={() => {
              // The sheet opens ready to send: a double tap is not a yes.
              if (prefilled.current && Date.now() < prefilled.current.from) return;
              void send({ what: 'corrections' });
            }}
            onClose={leave}
          />
        ) : null}
        {sheet === 'choices' && open ? (
          <ChoicesSheet
            open={open}
            off={off}
            pick={(choice) => {
              setSheet(null);
              void send({ what: 'approve', open: choice });
            }}
            onClose={() => setSheet(null)}
          />
        ) : null}
        {confirm.sheet}
      </>
    ),
  };
}
