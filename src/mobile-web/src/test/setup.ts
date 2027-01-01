import { cleanup } from '@testing-library/react';
import { afterEach, vi } from 'vitest';
import { patience } from '../api/http';
import { forgetAnswers } from '../state/answers';
import { forgetDrafts } from '../state/draft';
import { connection, pairing } from '../state/connection';
import { lastChoice } from '../state/last-choice';
import { forgetPass } from '../state/pass';
import { forgetRequests } from '../state/request-memory';
import { forgetData } from '../state/resource';

// jsdom has the element, not its modal behaviour.
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
};

patience.retries = [0, 0];
patience.resend = [0, 0];

// jsdom has no `blob:` addresses, and Node's cannot take its blobs.
URL.createObjectURL = () => 'blob:test';
URL.revokeObjectURL = () => {};

afterEach(() => {
  cleanup();
  forgetData();
  forgetAnswers();
  forgetDrafts();
  forgetRequests();
  forgetPass();
  lastChoice.set({ project: null, runners: {} });
  connection.set({ online: true, lastSeen: null });
  pairing.set('unknown');
  localStorage.clear();
  location.hash = '';
  vi.unstubAllGlobals();
  vi.useRealTimers();
});
