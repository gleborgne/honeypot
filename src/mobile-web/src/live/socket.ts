// The WebSocket of "something changed, read again". Nothing is replayed: after a cut the screen
// is read again. A connection silent for a minute is dead.

import type { LiveMessage } from '../api/types/LiveMessage';

export interface SocketLike {
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
  close(): void;
}

export interface LiveHandlers {
  changed(): void;
  revoked(): void;
  down(): void;
}

export const SILENCE_MS = 60_000;
export const BACKOFF_MS = [1000, 2000, 4000, 8000, 16_000, 30_000];

export class Live {
  private socket: SocketLike | null = null;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private silence: ReturnType<typeof setTimeout> | undefined;
  private failures = 0;
  private running = false;

  constructor(
    private readonly open: () => SocketLike,
    private readonly handlers: LiveHandlers,
  ) {}

  start(): void {
    if (this.running) return;
    this.running = true;
    this.connect();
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
    this.failures = 0;
    this.connect();
  }

  private drop(): void {
    clearTimeout(this.silence);
    const socket = this.socket;
    this.socket = null;
    if (!socket) return;
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
  }

  private connect(): void {
    let revision = 0;
    const socket = this.open();
    this.socket = socket;
    this.watch();
    socket.onopen = () => {
      this.failures = 0;
      this.watch();
      // What changed while there was no connection is not replayed. The first connection too: the
      // screen may have been read while the PC slept.
      this.handlers.changed();
    };
    socket.onmessage = (event) => {
      this.watch();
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

  private watch(): void {
    clearTimeout(this.silence);
    this.silence = setTimeout(() => this.lost(), SILENCE_MS);
  }

  private lost(): void {
    this.drop();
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
