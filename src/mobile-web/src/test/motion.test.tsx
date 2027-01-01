// Which way the pages move, where a screen is read again, and what comes in once.

import { act, cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { go, href, useRoute } from '../state/router';
import { tell } from '../state/told';
import { IconLink } from '../ui/controls';
import { Screen } from '../ui/layout';
import { Sheet } from '../ui/sheet';
import { draw } from './gateway';

function Pages() {
  const route = useRoute();
  const key = route.name === 'task' ? `task/${route.id}/${route.tab}` : route.name;
  return (
    <main data-scroll key={key}>
      <p>{key}</p>
      <IconLink icon="chevron-left" label="back" to="#/" />
    </main>
  );
}

const box = () => document.querySelector<HTMLElement>('[data-scroll]')!;

/** Follows a link or the history, and waits for the screen. */
async function to(move: () => void, shown: string) {
  await act(async () => move());
  await waitFor(() => screen.getByText(shown));
}

let motions: (string | undefined)[];
let skipped: number;

/** A browser with view transitions, which draws the new page a moment later. */
function withTransitions() {
  motions = [];
  skipped = 0;
  Object.assign(document, {
    startViewTransition: (update: () => void) => {
      motions.push(document.documentElement.dataset['motion']);
      const done = Promise.resolve().then(update);
      return { ready: done, finished: done, updateCallbackDone: done, skipTransition: () => (skipped += 1) };
    },
  });
}

beforeEach(() => {
  // jsdom lays nothing out: every box is tall.
  vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockReturnValue(2000);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(500);
});

afterEach(() => {
  cleanup();
  tell(null);
  Reflect.deleteProperty(document, 'startViewTransition');
  vi.restoreAllMocks();
});

describe('scroll', () => {
  it('is put back on the way back, not on a new visit', async () => {
    render(<Pages />);
    box().scrollTop = 300;
    await to(() => go(href('tasks', 't1')), 'task/t1/summary');
    expect(box().scrollTop).toBe(0);
    await to(() => history.back(), 'board');
    expect(box().scrollTop).toBe(300);
    await to(() => go(href('settings')), 'settings');
    await to(() => go('#/'), 'board');
    expect(box().scrollTop).toBe(0);
  });

  it('is put back by a back link, which goes back in the history', async () => {
    render(<Pages />);
    box().scrollTop = 120;
    await to(() => go(href('tasks', 't1')), 'task/t1/summary');
    await to(() => go(href('tasks', 't1', 'thread')), 'task/t1/thread');
    const steps = history.length;
    await to(() => screen.getByRole('link', { name: 'back' }).click(), 'board');
    expect(history.length).toBe(steps);
    expect(box().scrollTop).toBe(120);
  });

  it('waits for the content, and gives up once the person scrolls', async () => {
    const height = vi.spyOn(Element.prototype, 'scrollHeight', 'get');
    render(<Pages />);
    height.mockReturnValue(2000);
    box().scrollTop = 300;
    await to(() => go(href('settings')), 'settings');
    height.mockReturnValue(500);
    await to(() => history.back(), 'board');
    expect(box().scrollTop).toBe(0);
    height.mockReturnValue(2000);
    await act(async () => void box().append('more'));
    expect(box().scrollTop).toBe(300);

    await to(() => go(href('settings')), 'settings');
    height.mockReturnValue(500);
    await to(() => history.back(), 'board');
    window.dispatchEvent(new Event('touchstart'));
    height.mockReturnValue(2000);
    await act(async () => void box().append('more'));
    expect(box().scrollTop).toBe(0);
  });
});

describe('page transitions', () => {
  it('says which way the page goes', async () => {
    withTransitions();
    render(<Pages />);
    await to(() => go(href('tasks', 't1')), 'task/t1/summary');
    await to(() => go(href('tasks', 't1', 'thread')), 'task/t1/thread');
    await to(() => history.back(), 'task/t1/summary');
    await to(() => history.forward(), 'task/t1/thread');
    await to(() => screen.getByRole('link', { name: 'back' }).click(), 'board');
    expect(motions).toEqual(['forward', 'next', 'previous', 'next', 'back']);
    await waitFor(() => expect(document.documentElement.dataset['motion']).toBeUndefined());
  });

  it('slides the tabs of a project and of the bar towards the one pressed', async () => {
    withTransitions();
    render(<Pages />);
    await to(() => go(href('projects')), 'projects');
    await to(() => go('#/'), 'board');
    await to(() => go(href('projects', 'p1')), 'project');
    await act(async () => go(href('projects', 'p1', 'planned')));
    await act(async () => go(href('projects', 'p1', 'chats')));
    await act(async () => go(href('projects', 'p1', 'planned', 'new')));
    expect(motions).toEqual(['next', 'previous', 'forward', 'next', 'previous', 'forward']);
  });

  it('fades a screen that takes the place of another, and goes on in the pass', async () => {
    withTransitions();
    render(<Pages />);
    await to(() => go(href('settings'), true), 'settings');
    await to(() => go(href('requests', 'r1'), true), 'request');
    await to(() => go(href('requests', 'r2'), true), 'request');
    await to(() => go(href('requests', 'r2', 'review', '1'), true), 'review-point');
    await to(() => go(href('requests', 'r2'), true), 'request');
    expect(motions).toEqual(['swap', 'swap', 'forward', 'forward', 'back']);
  });

  it('never hands a tap made during a transition to a button', async () => {
    const pressed = vi.fn();
    Object.assign(document, {
      startViewTransition: (update: () => void) => {
        update();
        return { ready: Promise.resolve(), finished: new Promise(() => {}), skipTransition: () => (skipped += 1) };
      },
    });
    skipped = 0;
    render(
      <>
        <Pages />
        <button type="button" onClick={pressed}>
          Allow
        </button>
      </>,
    );
    await to(() => go(href('settings')), 'settings');
    Object.assign(document, { elementFromPoint: () => screen.getByRole('button', { name: 'Allow' }) });
    act(() => document.documentElement.click());
    expect(skipped).toBe(1);
    expect(pressed).not.toHaveBeenCalled();
    Reflect.deleteProperty(document, 'elementFromPoint');
  });

  it('draws the latest address when a second one comes during a transition', async () => {
    withTransitions();
    render(<Pages />);
    await act(async () => {
      go(href('settings'));
      go(href('accounts'));
    });
    await waitFor(() => screen.getByText('accounts'));
  });

  it('hands a tap made during a transition to what is under the finger', async () => {
    withTransitions();
    Object.assign(document, { startViewTransition: (update: () => void) => {
      update();
      return { ready: Promise.resolve(), finished: new Promise(() => {}), skipTransition: () => (skipped += 1) };
    } });
    render(<Pages />);
    await to(() => go(href('tasks', 't1')), 'task/t1/summary');
    const link = screen.getByRole('link', { name: 'back' });
    Object.assign(document, { elementFromPoint: () => link });
    await to(() => document.documentElement.click(), 'board');
    expect(skipped).toBeGreaterThan(0);
    Reflect.deleteProperty(document, 'elementFromPoint');
  });

  it('starts none with reduced motion', async () => {
    withTransitions();
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('reduce') }));
    render(<Pages />);
    await to(() => go(href('settings')), 'settings');
    expect(motions).toEqual([]);
  });

  it('starts none when the browser already showed the change', async () => {
    withTransitions();
    render(<Pages />);
    await to(() => go(href('settings')), 'settings');
    motions = [];
    const swiped = new PopStateEvent('popstate', { state: { hp: 0 } });
    Object.defineProperty(swiped, 'hasUAVisualTransition', { value: true });
    await to(() => {
      history.replaceState({ hp: 0 }, '', '#/');
      window.dispatchEvent(swiped);
    }, 'board');
    expect(motions).toEqual([]);
  });

  it('changes the page as before without support', async () => {
    render(<Pages />);
    await to(() => go(href('settings')), 'settings');
    expect(document.documentElement.dataset['motion']).toBeUndefined();
  });
});

describe('what comes in', () => {
  const line = () => screen.getByRole('status');

  it('animates a message once, not on another screen', () => {
    tell({ text: 'Done.' });
    const first = draw(<Screen>one</Screen>);
    expect(line().className).toBe('told-enter');
    first.unmount();
    draw(<Screen>two</Screen>);
    expect(line().className).toBe('');
    act(() => tell({ text: 'Again.' }));
    expect(line().className).toBe('told-enter');
  });

  it('does not bring in again a sheet that takes the place of another', () => {
    const sheet = (name: string) => (
      <Sheet key={name} labelledBy="x" onClose={() => {}}>
        {name}
      </Sheet>
    );
    const view = render(sheet('menu'));
    const dialog = () => document.querySelector('dialog')!;
    expect(dialog().classList.contains('sheet-again')).toBe(false);
    view.rerender(sheet('choice'));
    expect(dialog().classList.contains('sheet-again')).toBe(true);
  });
});
