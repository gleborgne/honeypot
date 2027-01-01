// The WebSocket of "something changed, read again". Nothing is replayed: after a cut the screen
// is read again. A connection silent for a minute is dead.

import type { LiveMessage } from '../api/types/LiveMessage';

export interface SocketLike {
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
  send(text: string): void;
  close(): void;
}

export interface LiveHandlers {
  changed(): void;
  revoked(): void;
  down(): void;
}

/** A first connection that takes longer may have missed something: the PC only looks back so far. */
export const FIRST_MS = 3000;
export const SILENCE_MS = 60_000;
export const BACKOFF_MS = [1000, 2000, 4000, 8000, 16_000, 30_000];

export class Live {
  private socket: SocketLike | null = null;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private silence: ReturnType<typeof setTimeout> | undefined;
  private failures = 0;
  private running = false;
  private opened = false;
  /** Since when the screens are read while this first connection opens; null: read again. */
  private since: number | null = null;
  private watched: string | undefined;

  constructor(
    private readonly open: (task?: string) => SocketLike,
    private readonly handlers: LiveHandlers,
  ) {}

  /** `reading`: the screens are being read right now, so the connection alone changes nothing. */
  start(reading = false): void {
    if (this.running) return;
    this.running = true;
    this.since = reading ? Date.now() : null;
    this.connect();
  }

  /** The task on screen, or none. The same connection goes on. */
  watch(task?: string): void {
    if (task === this.watched) return;
    this.watched = task;
    if (this.opened) this.tell();
  }

  private tell(): void {
    this.socket?.send(JSON.stringify({ watch: this.watched ?? null }));
  }

  stop(): void {
    this.running = false;
    clearTimeout(this.retry);
    this.drop();
  }

  /** The page is visible again: do not wait for the back-off, nor trust an old connection. */
  wake(): void {
    if (!this.running) return;
    clearTimeout(this.retry);
    this.drop();
    this.since = null;
    this.failures = 0;
    this.connect();
  }

  private drop(): void {
    clearTimeout(this.silence);
    this.opened = false;
    const socket = this.socket;
    this.socket = null;
    if (!socket) return;
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
  }

  private connect(): void {
    let revision = 0;
    const asked = this.watched;
    const socket = this.open(asked);
    this.socket = socket;
    this.heard();
    socket.onopen = () => {
      this.failures = 0;
      this.opened = true;
      this.heard();
      if (this.watched !== asked) this.tell();
      // What changed while there was no connection is not replayed. A first connection that opens
      // while the screens are read misses nothing: the PC says what changed just before it.
      const fresh = this.since !== null && Date.now() - this.since < FIRST_MS;
      this.since = null;
      if (!fresh) this.handlers.changed();
    };
    socket.onmessage = (event) => {
      this.heard();
      const message = parse(event.data);
      if (message?.type === 'revision' && message.revision > revision) {
        revision = message.revision;
        this.handlers.changed();
      }
      if (message?.type === 'changed') this.handlers.changed();
      if (message?.type === 'revoked') {
        this.stop();
        this.handlers.revoked();
      }
    };
    socket.onclose = () => this.lost();
  }

  private heard(): void {
    clearTimeout(this.silence);
    this.silence = setTimeout(() => this.lost(), SILENCE_MS);
  }

  private lost(): void {
    this.drop();
    this.since = null;
    if (!this.running) return;
    const wait = BACKOFF_MS[Math.min(this.failures, BACKOFF_MS.length - 1)];
    this.failures += 1;
    clearTimeout(this.retry);
    this.retry = setTimeout(() => this.connect(), wait);
    this.handlers.down();
  }
}

function parse(data: unknown): LiveMessage | null {
  if (typeof data !== 'string') return null;
  try {
    return JSON.parse(data) as LiveMessage;
  } catch {
    return null;
  }
}
