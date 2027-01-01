// What a tap or an answer makes appear fades in once: not what was there, not again.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { words, WordsProvider } from '../i18n/strings';
import { newScreen } from '../state/appear';
import type { Resource } from '../state/resource';
import { Notice } from '../ui/controls';
import { Fold } from '../ui/fold';
import { Loaded } from '../ui/layout';
import { Sheet } from '../ui/sheet';
import { strings } from './gateway';

let faded: string[];

beforeEach(() => {
  newScreen();
  faded = [];
  Element.prototype.animate = function (this: Element) {
    faded.push(this.textContent ?? '');
    return {} as Animation;
  };
});

afterEach(() => {
  cleanup();
  Reflect.deleteProperty(Element.prototype, 'animate');
  vi.useRealTimers();
});

describe('what appears in a screen', () => {
  function Late() {
    const [sent, send] = useState(false);
    return (
      <>
        <Notice tone="muted" icon="clock">
          Held.
        </Notice>
        <button type="button" onClick={() => send(true)}>
          Send
        </button>
        {sent ? (
          <Notice tone="ok" icon="check">
            Sent.
          </Notice>
        ) : null}
      </>
    );
  }

  it('fades what a tap brings, once, not what was there', () => {
    const view = render(<Late />);
    expect(faded).toEqual([]);
    fireEvent.click(screen.getByRole('button'));
    view.rerender(<Late />);
    expect(faded).toEqual(['Sent.']);
  });

  it('plays nothing with reduced motion', () => {
    vi.stubGlobal('matchMedia', () => ({ matches: true }));
    render(<Late />);
    fireEvent.click(screen.getByRole('button'));
    expect(faded).toEqual([]);
    vi.unstubAllGlobals();
  });

  it('fades what a fold or an opened detail shows', async () => {
    render(
      <>
        <Fold kind="waiting" title="Later" count={1} open={false}>
          <span>row</span>
        </Fold>
        <details>
          <summary>More</summary>
          <p>inside</p>
        </details>
      </>,
    );
    fireEvent.click(screen.getByRole('button'));
    expect(faded).toEqual(['row']);
    const details = document.querySelector('details')!;
    await act(async () => {
      fireEvent.click(screen.getByText('More'));
      details.open = true;
      details.dispatchEvent(new Event('toggle'));
    });
    expect(faded).toContain('inside');
  });

  it('fades the content that takes the place of a loading icon that was seen', () => {
    vi.useFakeTimers({ toFake: ['performance'] });
    const resource = (data?: string) => ({ data, error: null, reload: () => {} }) as unknown as Resource<string>;
    const said = words('en', strings.en);
    const page = (data?: string) => (
      <WordsProvider value={said}>
        <main>
          <Loaded resource={resource(data)}>{(text) => <p>{text}</p>}</Loaded>
        </main>
      </WordsProvider>
    );
    const quick = render(page());
    quick.rerender(page('at once'));
    expect(faded).toEqual([]);
    quick.unmount();
    const slow = render(page());
    vi.advanceTimersByTime(400);
    slow.rerender(page('late'));
    expect(faded).toEqual(['late']);
    slow.rerender(page('refreshed'));
    expect(faded).toEqual(['late']);
  });

  it('fades only what a sheet says when it takes the place of another', () => {
    const sheet = (name: string) => (
      <Sheet key={name} labelledBy="x" onClose={() => {}}>
        <p>{name}</p>
      </Sheet>
    );
    const view = render(sheet('menu'));
    view.rerender(sheet('choice'));
    expect(faded).toEqual(['choice']);
  });
});
