// Text written by agents is not trusted: no raw HTML, pictures from the gateway only, links to the
// web or to a screen of this page. markdown-it does the parsing: a safe parser is not our job.

import MarkdownIt from 'markdown-it';
import { useEffect, useMemo, useRef, useState, type MouseEvent } from 'react';
import { useWords } from '../i18n/strings';
import { draw, onLook } from './diagram';
import { Enlarged } from './enlarged';
import { loadPrivate } from './private-image';

const SAFE_LINK = /^(https?:\/\/|#\/)/i;

/** A picture the gateway serves. Dot segments are resolved first: they could lead elsewhere. */
function isOwnImage(url: string): boolean {
  return url.startsWith('/api/images/') && new URL(url, 'http://page').pathname.startsWith('/api/images/');
}

const markdown = new MarkdownIt({ html: false, linkify: true });
markdown.validateLink = (url) => SAFE_LINK.test(url.trim()) || isOwnImage(url.trim());
// A picture from elsewhere is never loaded (it would tell its server): only its words remain.
markdown.renderer.rules['image'] = (tokens, index, options, env, self) => {
  const token = tokens[index];
  if (!token) return '';
  const src = String(token.attrGet('src'));
  const alt = self.renderInlineAsText(token.children ?? [], options, env);
  const escape = markdown.utils.escapeHtml;
  // No `src`: it is read with the key of the phone, once on screen.
  return isOwnImage(src) ? `<button type="button" class="picture-open"><img data-private="${escape(src)}" alt="${escape(alt)}"></button>` : escape(alt);
};
// One whose address is refused (a file beside the document, for example) is not read as a picture at
// all: without this its raw Markdown is shown. Its words, else the name of its file.
const REFUSED_PICTURE = /!\[([^\]\n]*)\]\(((?:[^()\n]|\([^()\n]*\))*)\)/y;
markdown.inline.ruler.after('image', 'refused_picture', (state, silent) => {
  if (state.src[state.pos] !== '!') return false;
  REFUSED_PICTURE.lastIndex = state.pos;
  const found = REFUSED_PICTURE.exec(state.src);
  if (!found || state.pos + found[0].length > state.posMax) return false;
  if (!silent) {
    const address = found[2]?.trim().split(/\s/)[0] ?? '';
    const file = /^data:/i.test(address) ? '' : (address.split(/[\\/]/).pop() ?? '');
    state.push('text', '', 0).content = found[1]?.trim() || file;
  }
  state.pos += found[0].length;
  return true;
});
markdown.renderer.rules['link_open'] = (tokens, index, options, _env, self) => {
  const token = tokens[index];
  if (token && !String(token.attrGet('href')).startsWith('#/')) {
    token.attrSet('rel', 'noopener noreferrer');
    token.attrSet('target', '_blank');
  }
  return self.renderToken(tokens, index, options);
};

// A wide table scrolls alone, not the page.
markdown.renderer.rules['table_open'] = () => '<div class="table-scroll" tabindex="0"><table>\n';
markdown.renderer.rules['table_close'] = () => '</table></div>\n';

const codeBlock = markdown.renderer.rules['fence'];
markdown.renderer.rules['fence'] = (tokens, index, options, env, self) => {
  const token = tokens[index];
  if (!token || !codeBlock) return '';
  const lang = token.info.trim().split(/\s/)[0]?.toLowerCase();
  if (lang === 'diff') return `<pre class="diff" tabindex="0"><code>${changes(token.content)}</code></pre>\n`;
  const code = codeBlock(tokens, index, options, env, self);
  // While an agent writes, half a diagram stays code.
  const [from, to] = token.map ?? [0, 0];
  const closed = token.content.endsWith('\n') && to - from === token.content.split('\n').length + 1;
  return lang === 'mermaid' && closed ? `<div class="diagram">${code}</div>\n` : code;
};

/** The lines of a `diff`, those added and removed marked. */
function changes(code: string): string {
  const kind = (line: string) =>
    /^(@@|diff |index |\+\+\+ |--- )/.test(line) ? 'hunk' : line.startsWith('+') ? 'added' : line.startsWith('-') ? 'removed' : 'context';
  const lines = code.replace(/\n$/, '').split('\n');
  return lines.map((line) => `<span class="line-${kind(line)}">${markdown.utils.escapeHtml(line)}\n</span>`).join('');
}

export function renderMarkdown(text: string): string {
  return markdown.render(text);
}

/** Draws the diagrams of `box` in place of their code; returns what undoes it. */
function drawAll(box: HTMLElement, name: string, notDrawn: string): () => void {
  const undo = Array.from(box.querySelectorAll<HTMLElement>('.diagram'), (place) => {
    const code = place.innerHTML;
    const source = place.textContent ?? '';
    let turn = 0;
    let url: string | null = null;
    const forget = () => {
      if (url !== null) URL.revokeObjectURL(url);
      url = null;
    };
    const start = () => {
      const mine = ++turn;
      draw(source, box.clientWidth).then(
        (drawing) => {
          if (mine !== turn) return URL.revokeObjectURL(drawing.url);
          forget();
          url = drawing.url;
          const button = Object.assign(document.createElement('button'), { type: 'button', className: 'picture-open' });
          button.append(Object.assign(document.createElement('img'), { src: url, alt: name, width: Math.round(drawing.width) }));
          place.replaceChildren(button);
        },
        () => {
          if (mine !== turn) return;
          // Its code says more than nothing.
          place.innerHTML = code;
          place.prepend(Object.assign(document.createElement('p'), { className: 'meta', textContent: notDrawn }));
        },
      );
    };
    start();
    const stop = onLook(start);
    return () => {
      turn += 1;
      stop();
      forget();
      place.innerHTML = code;
    };
  });
  return () => undo.forEach((one) => one());
}

export function Markdown({ text, className = '' }: { text: string; className?: string }) {
  const { t } = useWords();
  const [large, setLarge] = useState<{ src: string; name: string } | null>(null);
  // The same object as long as the text is: the pictures put in would be lost otherwise.
  const html = useMemo(() => ({ __html: renderMarkdown(text) }), [text]);
  const box = useRef<HTMLDivElement>(null);
  const [name, notDrawn] = [t('text.diagram'), t('text.not_drawn')];
  useEffect(() => {
    if (!box.current) return;
    const pictures = box.current.querySelectorAll<HTMLImageElement>('img[data-private]');
    const undo = Array.from(pictures, (picture) => loadPrivate(picture.dataset.private ?? '', (local) => (picture.src = local)));
    undo.push(drawAll(box.current, name, notDrawn));
    return () => undo.forEach((stop) => stop());
  }, [html, name, notDrawn]);
  const enlarge = (event: MouseEvent) => {
    const picture = (event.target as Element).closest('.picture-open')?.querySelector('img');
    if (picture?.src) setLarge({ src: picture.src, name: picture.alt });
  };
  return (
    <>
      <div ref={box} className={`md ${className}`} onClick={enlarge} dangerouslySetInnerHTML={html} />
      {large ? <Enlarged {...large} onClose={() => setLarge(null)} /> : null}
    </>
  );
}
