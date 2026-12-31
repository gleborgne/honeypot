import { act, screen } from '@testing-library/react';
import { words, WordsProvider } from '../i18n/strings';
import { expect, it, vi } from 'vitest';
import { api } from '../api/client';
import { Changes, Standing } from '../screens/standing';
import { draw, gateway, strings } from './gateway';
import { task } from './samples';

it('acknowledges only a visible summary after two seconds, never a later revision', () => {
  vi.useFakeTimers();
  let intersect = (_visible: boolean) => {};
  vi.stubGlobal('IntersectionObserver', class {
    constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
      intersect = visible => callback([{ isIntersecting: visible }]);
    }
    observe() {}
    disconnect() {}
  });
  const seen = vi.spyOn(api, 'summarySeen').mockImplementation(() => {});
  const first = { ...task, summary_through: '2026-12-30T12:00:00Z', summary_changes: ['Test passed'] };
  try {
    const brief = draw(<Changes task={first} fresh />);
    expect(screen.getByText('Test passed')).toBeTruthy();
    intersect(true);
    act(() => vi.advanceTimersByTime(1000));
    intersect(false);
    act(() => vi.advanceTimersByTime(3000));
    expect(seen).not.toHaveBeenCalled();
    intersect(true);
    act(() => vi.advanceTimersByTime(2100));
    expect(seen).toHaveBeenCalledWith(first.id, first.summary_through);
    act(() => vi.advanceTimersByTime(3000));
    expect(seen).toHaveBeenCalledTimes(1);
    brief.unmount();
  } finally {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  }
});

it('says what is new once, however many times the task is read again', () => {
  gateway({});
  const standing = { title: 'The request', when: '10:24', running: true, waiting: false, lines: [], now_detail: null, stages: null, steps: [], history: null, earlier: [], team: [] };
  // The two blocks that follow the task are both on screen.
  const read = (when: string) => (
    <WordsProvider value={words('en', strings.en)}>
      <Standing task={{ ...task, summary_through: 'a', summary_changes: ['Test passed', 'Test passed'], request_standing: { ...standing, when } }} fresh write={null} />
    </WordsProvider>
  );
  const page = draw(read('10:24'));
  for (const when of ['10:25', '10:26', '10:27']) page.rerender(read(when));
  expect(screen.getAllByRole('heading', { name: 'Since you last looked' })).toHaveLength(1);
  expect(screen.getAllByRole('heading', { name: 'The request' })).toHaveLength(1);
});
