// Text written by agents is not trusted: no raw HTML, pictures from the gateway only, links to the
// web or to a screen of this page. markdown-it does the parsing: a safe parser is not our job.

import MarkdownIt from 'markdown-it';
import { useEffect, useMemo, useRef } from 'react';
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
  return isOwnImage(src) ? `<img data-private="${escape(src)}" alt="${escape(alt)}">` : escape(alt);
};
markdown.renderer.rules['link_open'] = (tokens, index, options, _env, self) => {
  const token = tokens[index];
  if (token && !String(token.attrGet('href')).startsWith('#/')) {
    token.attrSet('rel', 'noopener noreferrer');
    token.attrSet('target', '_blank');
  }
  return self.renderToken(tokens, index, options);
};

export function renderMarkdown(text: string): string {
  return markdown.render(text);
}

export function Markdown({ text, className = '' }: { text: string; className?: string }) {
  // The same object as long as the text is: the pictures put in would be lost otherwise.
  const html = useMemo(() => ({ __html: renderMarkdown(text) }), [text]);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const pictures = box.current?.querySelectorAll<HTMLImageElement>('img[data-private]') ?? [];
    const undo = Array.from(pictures, (picture) => loadPrivate(picture.dataset.private ?? '', (local) => (picture.src = local)));
    return () => undo.forEach((stop) => stop());
  }, [html]);
  return <div ref={box} className={`md ${className}`} dangerouslySetInnerHTML={html} />;
}
