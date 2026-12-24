// The one place that calls `fetch`. It tells apart the PC that refuses (`ApiError`) from the PC
// that does not answer (`Unreachable`), and tells the rest of the page which one happened.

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

/** No news, or "not confirmed": what was sent may have been done all the same. */
export function mayHaveArrived(error: unknown): boolean {
  return error instanceof Unreachable || (error instanceof ApiError && error.code === 'not_confirmed');
}

export interface HttpEvents {
  reached(): void;
  unreachable(): void;
  /** The PC no longer knows this phone. */
  unpaired(): void;
}

let events: HttpEvents = { reached() {}, unreachable() {}, unpaired() {} };
let language = 'en';

export function onHttp(next: HttpEvents): void {
  events = next;
}

export function setRequestLanguage(lang: string): void {
  language = lang;
}

const READ_TIMEOUT_MS = 20_000;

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

async function call(path: string, init: RequestInit): Promise<unknown> {
  // The credential this request goes out with: a refusal is about that one.
  const used = deviceKey();
  let response: Response;
  try {
    response = await fetch(withLang(path), { credentials: 'same-origin', cache: 'no-store', ...init });
  } catch {
    events.unreachable();
    throw new Unreachable();
  }
  if (response.status === 204) {
    events.reached();
    return undefined;
  }
  let json: unknown;
  try {
    json = await response.json();
  } catch {
    json = undefined;
  }
  if (response.ok && json !== undefined) {
    events.reached();
    return json;
  }
  const body = (json as { error?: ErrorBody } | undefined)?.error;
  // An error without our body, from the server side, is a proxy that cannot reach the PC.
  if (body?.code === 'service_down' || (!body && response.status >= 500) || response.ok) {
    events.unreachable();
    throw new Unreachable();
  }
  events.reached();
  const error = new ApiError(response.status, body ?? { code: 'unknown', message: '', answered: null });
  // Not about a pairing made since: a late refusal of the old key leaves the new one alone.
  if (error.code === 'not_paired' && deviceKey() === used) events.unpaired();
  throw error;
}

export async function get<T>(path: string): Promise<T> {
  return (await call(path, { headers: authorised(), signal: AbortSignal.timeout(READ_TIMEOUT_MS) })) as T;
}

/** Writes have no time limit: the PC may take minutes to take a message, and is not asked twice. */
export async function post<T = void>(path: string, body: unknown = {}): Promise<T> {
  return (await call(path, {
    method: 'POST',
    headers: authorised({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
  })) as T;
}

/** Bytes that need the key: a picture. */
export async function getBlob(path: string): Promise<Blob> {
  const response = await fetch(path, { credentials: 'same-origin', headers: authorised(), signal: AbortSignal.timeout(READ_TIMEOUT_MS) });
  if (!response.ok) throw new Error(`picture: ${response.status}`);
  return response.blob();
}
