// Bottom sheets, on the native modal dialog (focus kept inside, Escape and back close it).

import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { Disc } from './controls';
import { fadeIn } from '../state/appear';

/** The dangerous button ignores taps for this long, so that a double tap cannot go through. */
export const ARM_MS = 600;

/** The sheet that closed in the drawing under way: what opens now takes its place. */
let closed: HTMLDialogElement | null = null;

export function Sheet({ labelledBy, onClose, children }: { labelledBy: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || dialog.open) return;
    const before = document.activeElement as HTMLElement | null;
    // The same element twice is React checking its effects, not another sheet.
    dialog.classList.toggle('sheet-again', closed !== null && closed !== dialog);
    dialog.showModal();
    // The panel and its backdrop stay still: only what it now says comes in.
    if (dialog.classList.contains('sheet-again')) Array.from(dialog.children).forEach(fadeIn);
    dialog.querySelector<HTMLElement>('[data-first]')?.focus();
    // With large text the sheet scrolls: the warning is read from its start.
    dialog.scrollTop = 0;
    return () => {
      closed = dialog;
      queueMicrotask(() => (closed = null));
      dialog.close();
      before?.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className="sheet"
      aria-labelledby={labelledBy}
      onCancel={(event) => {
        event.preventDefault();
        // A sheet opened over another closes alone.
        event.stopPropagation();
        onClose();
      }}
    >
      {children}
    </dialog>
  );
}

export interface ConfirmSpec {
  title: string;
  text: string;
  /** The exact command, or what is acted on. */
  command?: string | null;
  safe: string;
  button: string;
}

function ConfirmSheet({ spec, blocked, done }: { spec: ConfirmSpec; blocked: boolean; done: (yes: boolean) => void }) {
  const id = useId();
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setArmed(true), ARM_MS);
    return () => clearTimeout(timer);
  }, []);
  return (
    <Sheet labelledBy={id} onClose={() => done(false)}>
      <Disc icon="triangle-alert" tone="danger" />
      <h2 id={id} className="sheet-title">
        {spec.title}
      </h2>
      <p className="strong">{spec.text}</p>
      {spec.command ? <code className="command">{spec.command}</code> : null}
      <div className="sheet-buttons">
        <button type="button" className="btn btn-secondary" data-first onClick={() => done(false)}>
          {spec.safe}
        </button>
        <button type="button" className="btn btn-danger" aria-disabled={!armed || blocked} onClick={() => armed && !blocked && done(true)}>
          {spec.button}
        </button>
      </div>
    </Sheet>
  );
}

/**
 * `ask` opens the sheet and resolves with what the human chose; leaving the screen says no, and so
 * does `dismiss`. While `blocked`, yes cannot be said.
 */
export function useConfirm(blocked = false): { sheet: ReactNode; ask: (spec: ConfirmSpec) => Promise<boolean>; dismiss: () => void } {
  const [open, setOpen] = useState<{ spec: ConfirmSpec; resolve: (yes: boolean) => void } | null>(null);
  const pending = useRef<((yes: boolean) => void) | null>(null);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      pending.current?.(false);
    };
  }, []);
  const ask = useCallback(
    (spec: ConfirmSpec) =>
      new Promise<boolean>((resolve) => {
        if (gone.current) return resolve(false);
        pending.current?.(false);
        pending.current = resolve;
        setOpen({ spec, resolve });
      }),
    [],
  );
  const dismiss = useCallback(() => {
    pending.current?.(false);
    pending.current = null;
    setOpen(null);
  }, []);
  const sheet = open ? (
    <ConfirmSheet
      spec={open.spec}
      blocked={blocked}
      done={(yes) => {
        pending.current = null;
        setOpen(null);
        open.resolve(yes);
      }}
    />
  ) : null;
  return { sheet, ask, dismiss };
}
