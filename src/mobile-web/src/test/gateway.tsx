// A gateway for tests: the real catalogs, and `fetch` answered from a table of routes.

import { render } from '@testing-library/react';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { ReactNode } from 'react';
import { vi } from 'vitest';
import { parse } from 'yaml';
import { words, WordsProvider, type Lang, type Strings } from '../i18n/strings';

function flatten(node: unknown, prefix: string, into: Strings): Strings {
  if (typeof node === 'string') into[prefix] = node;
  else
    for (const [key, child] of Object.entries(node as Record<string, unknown>)) {
      flatten(child, prefix ? `${prefix}.${key}` : key, into);
    }
  return into;
}

export function catalog(lang: Lang): Strings {
  const file = resolve(process.cwd(), `../crates/honeypot-i18n/locales/${lang}.yml`);
  const all = parse(readFileSync(file, 'utf8')) as { mobile: unknown };
  return flatten(all.mobile, '', {});
}

export const strings = { en: catalog('en'), fr: catalog('fr') };

export interface Sent {
  method: string;
  path: string;
  body: unknown;
  readonly headers?: Record<string, string>;
}

/** A route answers with data (or a function of the body that gives it), `[status, body]` for a refusal, or `'offline'`. */
export type Route = unknown;

export function gateway(routes: Record<string, Route>): Sent[] {
  const sent: Sent[] = [];
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    const path = url.split('?')[0] ?? url;
    const method = init.method ?? 'GET';
    const call: Sent = { method, path, body: init.body ? JSON.parse(String(init.body)) : undefined };
    // Not enumerable: only the tests about the key look at the headers.
    Object.defineProperty(call, 'headers', { value: init.headers ?? {} });
    sent.push(call);
    const found = routes[`${method} ${path}`];
    const answer = typeof found === 'function' ? (found as (body: unknown) => unknown)(call.body) : found;
    if (answer === 'offline') throw new TypeError('network');
    if (answer === undefined) {
      return method === 'POST'
        ? new Response(null, { status: 204 })
        : Response.json({ error: { code: 'not_found', message: 'Not found', answered: null } }, { status: 404 });
    }
    if (answer instanceof Response) return answer.clone();
    if (answer instanceof Promise) return answer as Promise<Response>;
    if (Array.isArray(answer) && typeof answer[0] === 'number') return Response.json(answer[1], { status: answer[0] });
    return Response.json(answer);
  });
  return sent;
}

export function draw(node: ReactNode, lang: Lang = 'en') {
  return render(<WordsProvider value={words(lang, strings[lang])}>{node}</WordsProvider>);
}
