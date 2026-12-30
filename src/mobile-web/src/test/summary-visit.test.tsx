import { act, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { api } from '../api/client';
import { Changes } from '../screens/standing';
import { draw } from './gateway';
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
