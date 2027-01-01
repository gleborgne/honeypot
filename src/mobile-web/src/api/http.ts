// The one place that calls `fetch`. It tells apart the PC that refuses (`ApiError`), the one that
// is slow (`Busy`) and the one that does not answer (`Unreachable`), and tells the rest of the page.

import type { ErrorBody } from './types/ErrorBody';

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly body: ErrorBody,
  ) {
    super(body.message);
    this.name = 'ApiError';
  }

  get code(): string {
    return this.body.code;
  }
}

export class Unreachable extends Error {
  constructor() {
    super('unreachable');
    this.name = 'Unreachable';
  }
}

/** The PC is there, but what was asked did not come. */
export class Busy extends Error {
  constructor() {
    super('busy');
    this.name = 'Busy';
  }
}

/** No news, or "not confirmed": what was sent may have been done all the same. */
export function mayHaveArrived(error: unknown): boolean {
  return error instanceof Unreachable || (error instanceof ApiError && error.code === 'not_confirmed');
}

export interface HttpEvents {
  reached(): void;
  unreachable(): void;
  /** Something was sent, and nobody knows whether it was done. */
  doubt(): void;
  /** The PC no longer knows this phone. */
  unpaired(): void;
}

let events: HttpEvents = { reached() {}, unreachable() {}, doubt() {}, unpaired() {} };
let language = 'en';

export function onHttp(next: HttpEvents): void {
  events = next;
}

export function setRequestLanguage(lang: string): void {
  language = lang;
}

/** In milliseconds. The tests have less of it. */
export const patience = {
  read: 20_000,
  /** What the PC asks another site for. */
  site: 120_000,
  probe: 5000,
  /** Before each new try of a read the network lost. */
  retries: [300, 1200],
  /** Before each new try of a message whose answer was lost. */
  resend: [500, 2000],
  /** Before a screen that could not be read asks again by itself. */
  again: 4000,
};

/**
 * The half of the credential the cookie is not: cookies are shared between the ports of a host,
 * this is bound to the origin of the page.
 */
const KEY = 'hp.key';

export function deviceKey(): string | null {
  return localStorage.getItem(KEY);
}

export function setDeviceKey(key: string | null): void {
  if (key === null) localStorage.removeItem(KEY);
  else localStorage.setItem(KEY, key);
}

/** Tells one pairing from another, without being its secret (FNV-1a of the key). */
export function pairingId(): string {
  let hash = 0x811c9dc5;
  for (const char of deviceKey() ?? '') hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193);
  return (hash >>> 0).toString(16);
}

function authorised(headers: Record<string, string> = {}): Record<string, string> {
  const key = deviceKey();
  return key === null ? headers : { ...headers, 'X-HP-Key': key };
}

function withLang(path: string): string {
  return `${path}${path.includes('?') ? '&' : '?'}lang=${encodeURIComponent(language)}`;
}

/** No answer to one request: the network cut it, or what came back is not from HoneyPot. */
class Lost extends Error {
  constructor(readonly tooLong: boolean) {
    super('lost');
  }
}

// Only retain the last few versioned GETs, in memory and scoped to the paired key.
const views = new Map<string, { key: string | null; tag: string; data: unknown }>();
export function forgetViews(): void {
  views.clear();
}

export interface ReadTiming {
  start: number;
  headers?: number;
  decoded?: number;
  bytes?: number;
  gateway?: string | null;
}

async function exchange(path: string, init: RequestInit, timing?: ReadTiming): Promise<unknown> {
  // The credential this request goes out with: a refusal is about that one.
  const used = deviceKey();
  const url = withLang(path);
  const known = init.method ? undefined : views.get(url);
  if (known && known.key === used) {
    const headers = new Headers(init.headers);
    headers.set('If-None-Match', known.tag);
    init = { ...init, headers };
  }
  const lost = () => new Lost(init.signal?.aborted ?? false);
  let response: Response;
  try {
    response = await fetch(url, { credentials: 'same-origin', cache: 'no-store', ...init });
  } catch {
    throw lost();
  }
  if (timing) {
    timing.headers = performance.now();
    timing.gateway = response.headers.get('Server-Timing');
    if (response.status === 304) timing.bytes = 0;
    else if (response.headers.has('Content-Length')) timing.bytes = Number(response.headers.get('Content-Length'));
  }
  if (response.status === 304 && known && known.key === used && deviceKey() === used) {
    reached();
    return known.data;
  }
  if (response.status === 204) {
    reached();
    return undefined;
  }
  let json: unknown;
  try {
    json = await response.json();
    if (timing) timing.decoded = performance.now();
  } catch {
    json = undefined;
  }
  if (response.ok && json !== undefined) {
    const tag = response.headers.get('ETag');
    if (!init.method && tag && deviceKey() === used) {
      views.delete(url);
      if (views.size >= 6) views.delete(views.keys().next().value!);
      views.set(url, { key: used, tag, data: json });
    }
    reached();
    return json;
  }
  const body = (json as { error?: ErrorBody } | undefined)?.error;
  // An error without our body, from the server side, is a proxy that cannot reach the PC.
  if (body?.code === 'service_down' || (!body && response.status >= 500) || response.ok) throw lost();
  reached();
  const error = new ApiError(response.status, body ?? { code: 'unknown', message: '', answered: null });
  // Not about a pairing made since: a late refusal of the old key leaves the new one alone.
  if (error.code === 'not_paired' && deviceKey() === used) events.unpaired();
  throw error;
}

/** How many times the PC answered something. */
let answers = 0;

function reached(): void {
  answers += 1;
  events.reached();
}

let asking: Promise<boolean> | null = null;

/** Asks the PC the one thing it always knows at once. All that failed together share the question. */
export function pcAnswers(): Promise<boolean> {
  asking ??= fetch(withLang('/api/session'), {
    credentials: 'same-origin',
    cache: 'no-store',
    headers: authorised(),
    signal: AbortSignal.timeout(patience.probe),
  })
    .then(
      (response) => {
        const there = response.status < 500;
        if (there) reached();
        return there;
      },
      () => false,
    )
    .finally(() => {
      asking = null;
    });
  return asking;
}

/**
 * Reads. One read that fails says nothing of the PC: a phone that wakes up, or changes network,
 * loses some. It is tried again, then the PC is asked whether it is there.
 */
export function get<T>(path: string, timing?: ReadTiming): Promise<T> {
  return read(path, () => ({ headers: authorised() }), timing);
}

/** Reads what needs a body to be asked: nothing is done on the PC, so it is tried again like any read. */
export function ask<T>(path: string, body: unknown, limit = patience.read): Promise<T> {
  return read(path, () => ({
    method: 'POST',
    headers: authorised({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
  }), undefined, limit);
}

async function read<T>(path: string, init: () => RequestInit, timing?: ReadTiming, limit = patience.read): Promise<T> {
  const before = answers;
  for (let tries = 0; ; tries += 1) {
    try {
      return (await exchange(path, { ...init(), signal: AbortSignal.timeout(limit) }, timing)) as T;
    } catch (error) {
      if (!(error instanceof Lost)) throw error;
      if (document.visibilityState === 'hidden') throw new Busy();
      const wait = patience.retries[tries];
      // What took too long already is not asked twice in a row.
      if (!error.tooLong && wait !== undefined) {
        if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
        if (document.hidden) throw new Busy();
        continue;
      }
    }
    if (answers !== before || (await pcAnswers())) throw new Busy();
    events.unreachable();
    throw new Unreachable();
  }
}

function write(path: string, body: unknown): Promise<unknown> {
  return exchange(path, {
    method: 'POST',
    headers: authorised({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
  });
}

/** Writes have no time limit: the PC may take minutes to take a message, and is not asked twice. */
export function post<T = void>(path: string, body: unknown = {}): Promise<T> {
  return confirmed(() => write(path, body));
}

/**
 * Writes what the PC does once for each key, even after it restarted: a lost answer is asked for
 * again, without a word, before anybody is told.
 */
export function postOnce<T = void>(path: string, body: { key: string }): Promise<T> {
  return confirmed(async () => {
    for (const wait of patience.resend) {
      try {
        return await write(path, body);
      } catch (error) {
        const lost = error instanceof Lost || (error instanceof ApiError && error.code === 'not_confirmed');
        if (!lost) throw error;
      }
      await new Promise((resolve) => setTimeout(resolve, wait));
    }
    return write(path, body);
  });
}

async function confirmed<T>(send: () => Promise<unknown>): Promise<T> {
  try {
    return (await send()) as T;
  } catch (error) {
    if (!(error instanceof Lost)) throw error;
    // It may be done: what is on screen is read again, which tells whether the PC is still there.
    events.doubt();
    throw new Unreachable();
  }
}

/** Tells the PC something it can do without: nothing is said, on screen or later, when it does not go. */
export function tell(path: string): void {
  exchange(path, { method: 'POST', headers: authorised({ 'Content-Type': 'application/json' }), body: '{}', keepalive: true }).catch(() => {});
}

/** Bytes that need the key: a picture. */
export async function getBlob(path: string): Promise<Blob> {
  const response = await fetch(path, { credentials: 'same-origin', headers: authorised(), signal: AbortSignal.timeout(patience.read) });
  if (!response.ok) throw new Error(`picture: ${response.status}`);
  return response.blob();
}
