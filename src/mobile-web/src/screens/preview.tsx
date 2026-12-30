// A read-only snapshot. Only the live board may name the request to open.
import { createContext, useContext, useEffect, useId, useRef, useState } from 'react';
import { api } from '../api/client';
import type { BoardView } from '../api/types/BoardView';
import type { TaskRow } from '../api/types/TaskRow';
import type { SourceView } from '../api/types/SourceView';
import { useWords } from '../i18n/strings';
import { documentHref, href, requestHref } from '../state/router';
import { IconButton } from '../ui/controls';
import { Markdown } from '../ui/markdown';
import { Sheet } from '../ui/sheet';
import { Signals } from './signals';

export const PreviewContext = createContext<(row: TaskRow) => void>(() => {});

export function PreviewButton({ row, compact }: { row: TaskRow; compact?: boolean }) {
  const show = useContext(PreviewContext);
  const { t } = useWords();
  const label = t('board.preview_task');
  return compact ? <IconButton icon="eye" label={label + ' · ' + row.title} onClick={() => show(row)} /> :
    <button type="button" className="gl-link peek-button" onClick={() => show(row)}>{label}</button>;
}

function sourceKey(row: TaskRow, source: SourceView) {
  return JSON.stringify([row.id, source.name, source.version]);
}

export function Preview({ snapshot, board, close, refresh }: {
  snapshot: TaskRow; board: BoardView; close: () => void; refresh: (row: TaskRow) => void;
}) {
  const { t } = useWords();
  const title = useId();
  const article = useRef<HTMLDivElement>(null);
  const [missing, setMissing] = useState(false);
  const backButton = useRef<HTMLButtonElement>(null);
  const [source, select] = useState<SourceView | null>(null);
  const [body, setBody] = useState<string | null>();
  const cache = useRef(new Map<string, string>());
  const content = useRef<HTMLDivElement>(null);
  const offset = useRef(0);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const live = board.groups.flatMap(group => group.rows).find(row => row.id === snapshot.id);
  const request = live && board.requests.find(card => card.id === live.request && card.task === live.id);
  const changed = live && (live.sentence !== snapshot.sentence || live.request !== snapshot.request ||
    live.recap_when !== snapshot.recap_when || JSON.stringify(live.recap) !== JSON.stringify(snapshot.recap) ||
    JSON.stringify(live.sources) !== JSON.stringify(snapshot.sources));
  const back = () => {
    if (!source) return close();
    select(null);
    requestAnimationFrame(() => {
      const dialog = content.current?.closest('dialog');
      if (dialog) dialog.scrollTop = offset.current;
      trigger.current?.focus({ preventScroll: true });
    });
  };

  useEffect(() => {
    if (!source) return;
    backButton.current?.focus({ preventScroll: true });
    let active = true;
    const key = sourceKey(snapshot, source);
    const cached = cache.current.get(key);
    if (cached !== undefined) setBody(cached);
    else api.document(snapshot.id, source.name, source.version).then(doc => {
      if (!active) return;
      if (source.version !== null && doc.version !== source.version) return setBody(null);
      if (source.version !== null) cache.current.set(key, doc.text);
      setBody(doc.text);
    }, () => { if (active) setBody(null); });
    return () => { active = false; };
  }, [source, snapshot]);

  useEffect(() => {
    if (!source?.item || !body) return;
    const id = source.item.toLowerCase();
    const headings = article.current?.querySelectorAll('h1,h2,h3,h4,h5,h6') ?? [];
    const heading = Array.from(headings).find(node => {
      const title = node.textContent.trim().toLowerCase();
      return title.startsWith(id) && !/^[\p{L}\p{N}_-]/u.test(title.slice(id.length));
    });
    if (heading) heading.scrollIntoView?.({ block: 'start' });
    else setMissing(true);
  }, [body, source]);

  return (
    <Sheet labelledBy={title} onClose={back}>
      <div className="peek-top">
        <div className="writing-head">
          <h2 id={title}>{source?.title ?? snapshot.title}{source?.version != null && ' · v' + source.version}</h2>
          <IconButton icon="x" label={t('common.close')} onClick={close} />
        </div>
        {source && <div className="peek-nav">
          <button ref={backButton} className="gl-link peek-button" onClick={back}>{t('board.back_summary')}</button>
          <a className="gl-link peek-button" href={documentHref(snapshot.id, source.name, body === null ? null : source.version)}>{t('board.open_source')}</a>
        </div>}
        {live && <Signals row={live} />}
        {changed && <button className="gl-link peek-button" onClick={() => { select(null); refresh(live); }}>{t('board.refresh_summary')}</button>}
        {request && <a className="btn btn-primary" href={requestHref(request)}>{t('board.see_request')}</a>}
      </div>
      <div hidden={!!source} ref={content}>
        <p className="gl-small">{[snapshot.project, snapshot.location, snapshot.when].filter(Boolean).join(' · ')}</p>
        <p className="strong">{snapshot.sentence}</p>
        {snapshot.chips.filter(chip => chip.text !== snapshot.warning).map(chip =>
          <p key={chip.kind + chip.text} className="gl-small">{chip.text}</p>)}
        {snapshot.measure && <p>{snapshot.measure.words}</p>}
        {!!snapshot.recap?.length && <section className="peek-source">
          <h3>{t('board.latest_recap')} · {snapshot.recap_when}</h3>
          {snapshot.recap.map(([label, text]) => <p key={label + text}><strong>{label}</strong> {text}</p>)}
        </section>}
        {snapshot.sources?.map(item => (
          <section className="peek-source" key={item.id}>
            <button type="button" className="gl-link peek-button"
              onClick={event => {
                const dialog = event.currentTarget.closest('dialog');
                trigger.current = event.currentTarget;
                offset.current = dialog?.scrollTop ?? 0;
                if (dialog) dialog.scrollTop = 0;
                setMissing(false);
                setBody(undefined);
                select(item);
              }}>{item.title}{item.version && ' · v' + item.version}{item.item && ' · ' + item.item}</button>
            {item.markdown && item.markdown !== snapshot.sentence && <Markdown text={item.markdown.startsWith(snapshot.sentence) ? item.markdown.slice(snapshot.sentence.length).trim() : item.markdown} />}
          </section>
        ))}
        <a className="btn btn-secondary" href={href('tasks', snapshot.id)}>{t('board.open_task')}</a>
      </div>
      {source && <>
        {missing && <p role="status">{t('board.missing_source')}</p>}
        <div ref={article} className="peek-article">{body == null ? <p role="status">{t(body === null ? 'board.missing_source' : 'common.loading')}</p> : <Markdown text={body} />}</div>
      </>}
    </Sheet>
  );
}
