// The notifications of this phone: asked for, refused, stopped, and what the service worker shows.

import { readFileSync } from 'node:fs';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { screenFor } from '../app';
import { parseRoute } from '../state/router';
import { draw, gateway, type Route } from './gateway';

const ENDPOINT = 'https://web.push.apple.com/abc';

/** A phone with notifications. `answer`: what the person says to its question. */
function phone(answer: NotificationPermission, subscribed = false) {
  const unsubscribe = vi.fn(async () => {
    current = null;
    return true;
  });
  const subscription = { endpoint: ENDPOINT, unsubscribe };
  let current: typeof subscription | null = subscribed ? subscription : null;
  const subscribe = vi.fn(async () => (current = subscription));
  const pushManager = { getSubscription: async () => current, subscribe };
  vi.stubGlobal('PushManager', class {});
  const Asked = { permission: subscribed ? 'granted' : 'default', requestPermission: async () => (Asked.permission = answer) };
  vi.stubGlobal('Notification', Asked);
  vi.stubGlobal('navigator', Object.create(navigator, { serviceWorker: { value: { getRegistration: async () => ({ pushManager }) } } }));
  return { subscribe, unsubscribe };
}

function open(secure: boolean, on: boolean) {
  let state = on;
  const routes: Record<string, Route> = {
    'GET /api/session': { device_name: 'iPhone', secure, version: '0.2.0' },
    'GET /api/push': () => ({ on: state }),
    'POST /api/push/key': { key: 'BKey' },
    'POST /api/push/on': () => {
      state = true;
      return null;
    },
    'POST /api/push/off': () => {
      state = false;
      return null;
    },
  };
  const sent = gateway(routes);
  location.hash = '#/settings';
  draw(screenFor(parseRoute('#/settings')));
  return () => sent.filter((call) => call.method === 'POST').map((call) => [call.path, call.body]);
}

describe('the notifications', () => {
  it('are turned on with the key of the PC, then off on both sides', async () => {
    const { subscribe, unsubscribe } = phone('granted');
    const posts = open(true, false);
    fireEvent.click(await screen.findByRole('button', { name: 'Turn on notifications' }));
    const off = await screen.findByRole<HTMLButtonElement>('button', { name: 'Turn off notifications' });
    expect(subscribe).toHaveBeenCalledWith({ userVisibleOnly: true, applicationServerKey: 'BKey' });
    expect(posts()).toContainEqual(['/api/push/on', { endpoint: ENDPOINT }]);
    await waitFor(() => expect(off.disabled).toBe(false));
    fireEvent.click(off);
    await screen.findByRole('button', { name: 'Turn on notifications' });
    await waitFor(() => expect(unsubscribe).toHaveBeenCalled());
  });

  it('ask nothing of the PC when the person says no', async () => {
    phone('denied');
    const posts = open(true, false);
    fireEvent.click(await screen.findByRole('button', { name: 'Turn on notifications' }));
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Turn on notifications' }).disabled).toBe(false));
    expect(posts()).toEqual([]);
  });

  it('are off when the phone lost them, whatever the PC believes', async () => {
    phone('granted');
    open(true, true);
    await screen.findByRole('button', { name: 'Turn on notifications' });
  });

  it('say what they need where they cannot be', async () => {
    open(false, false);
    await screen.findByText(/connect this phone through Tailscale/);
    expect(screen.queryByRole('button', { name: /notifications/ })).toBeNull();
  });

  it('say that an iPhone needs the page on its home screen', async () => {
    open(true, false);
    await screen.findByText(/first add this page to the home screen/);
  });
});

describe('the service worker', () => {
  function worker(kept: unknown, pages: { focus: () => void }[] = []) {
    const heard: Record<string, (event: unknown) => void> = {};
    const showNotification = vi.fn(async () => {});
    const openWindow = vi.fn();
    const self = {
      addEventListener: (name: string, on: (event: unknown) => void) => (heard[name] = on),
      registration: { showNotification },
      clients: { matchAll: async () => pages, openWindow },
    };
    const caches = { match: async () => (kept ? { json: async () => kept } : undefined) };
    new Function('self', 'caches', readFileSync('public/sw.js', 'utf8'))(self, caches);
    const fire = async (name: string, event: object = {}) => {
      let work: unknown;
      heard[name]!({ ...event, waitUntil: (it: unknown) => (work = it) });
      await work;
    };
    return { fire, showNotification, openWindow };
  }

  it('shows the words the page kept, and something even without them', async () => {
    const told = worker({ title: 'HoneyPot', body: 'An agent waits.' });
    await told.fire('push');
    expect(told.showNotification).toHaveBeenCalledWith('HoneyPot', expect.objectContaining({ body: 'An agent waits.' }));
    const bare = worker(null);
    await bare.fire('push');
    expect(bare.showNotification).toHaveBeenCalledTimes(1);
  });

  it('brings the page back, or opens it', async () => {
    const notification = { close: vi.fn() };
    const focus = vi.fn();
    const there = worker(null, [{ focus }]);
    await there.fire('notificationclick', { notification });
    expect(focus).toHaveBeenCalled();
    const gone = worker(null);
    await gone.fire('notificationclick', { notification });
    expect(gone.openWindow).toHaveBeenCalledWith('/');
  });
});
