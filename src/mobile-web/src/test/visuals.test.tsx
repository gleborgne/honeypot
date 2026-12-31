// The pictures and the diagrams of a text written by an agent.

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { Markdown } from '../ui/markdown';

beforeEach(() => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
});

it('draws a diagram in place of its code, and shows it large when tapped', async () => {
  const { container } = render(<Markdown text={'```mermaid\nflowchart TD\n  A --> B\n```'} />);
  await waitFor(() => expect(container.querySelector('.diagram img')).not.toBeNull(), { timeout: 10_000 });
  expect(container.querySelector('.diagram pre')).toBeNull();
  fireEvent.click(container.querySelector('.diagram img')!);
  const zoom = screen.getByRole('dialog').querySelector('.picture-zoom')!;
  fireEvent.click(zoom);
  expect(zoom.getAttribute('aria-pressed')).toBe('true');
}, 15_000);

it('keeps the code of a diagram that cannot be drawn, and says so', async () => {
  const { container } = render(<Markdown text={'```mermaid\nflowchart LR\n  A[oops -->\n```'} />);
  await waitFor(() => expect(container.querySelector('.diagram .meta')).not.toBeNull(), { timeout: 10_000 });
  expect(container.querySelector('.diagram pre')?.textContent).toContain('A[oops');
}, 15_000);
