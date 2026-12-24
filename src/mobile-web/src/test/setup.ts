import { cleanup } from '@testing-library/react';
import { afterEach, vi } from 'vitest';
import { forgetDrafts } from '../state/draft';
import { connection, pairing } from '../state/connection';
import { forgetData } from '../state/resource';

// jsdom has the element, not its modal behaviour.
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
};

afterEach(() => {
  cleanup();
  forgetData();
  forgetDrafts();
  connection.set({ online: true, lastSeen: null });
  pairing.set('unknown');
  localStorage.clear();
  location.hash = '';
  vi.unstubAllGlobals();
  vi.useRealTimers();
});
