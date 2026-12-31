// The notifications of this phone. The PC sends an empty message: what it says is written here, in
// the language of the page, where the service worker (`public/sw.js`) reads it.

import { api } from '../api/client';

const KEPT = 'hp-notice';
const NOTICE = '/notice.json';

/** `none`: this browser has no notifications here (an iPhone has them once the page is installed). */
export function pushSupport(): 'yes' | 'none' {
  return 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window ? 'yes' : 'none';
}

const registration = async () => (await navigator.serviceWorker.getRegistration()) ?? null;

const allowed = () => pushSupport() === 'yes' && Notification.permission === 'granted';

/** This phone still receives what the PC sends. */
export async function receives(): Promise<boolean> {
  if (!allowed()) return false;
  return Boolean(await (await registration())?.pushManager.getSubscription());
}

/** Keeps the words of a notification for the service worker, which knows no language. */
export async function keepNotice(strings: Record<string, string>): Promise<void> {
  if (!allowed() || !('caches' in window)) return;
  const words = { title: strings['notify.message_title'], body: strings['notify.message'] };
  const cache = await caches.open(KEPT);
  await cache.put(NOTICE, new Response(JSON.stringify(words), { headers: { 'Content-Type': 'application/json' } }));
}

/** From a tap: a phone only asks its question then. */
export async function turnOn(words: { title: string; body: string }): Promise<'on' | 'denied' | 'failed'> {
  if ((await Notification.requestPermission()) !== 'granted') return 'denied';
  const worker = await registration();
  if (!worker) return 'failed';
  await keepNotice({ 'notify.message_title': words.title, 'notify.message': words.body });
  const { key } = await api.pushKey();
  // One made with another key would be refused.
  await (await worker.pushManager.getSubscription())?.unsubscribe();
  let subscription: PushSubscription;
  try {
    subscription = await worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  } catch {
    return 'failed';
  }
  await api.pushOn(subscription.endpoint);
  return 'on';
}

/** Stops them on the phone itself. */
export async function unsubscribe(): Promise<void> {
  if (pushSupport() === 'none') return;
  await (await (await registration())?.pushManager.getSubscription())?.unsubscribe();
}

/** The page is in front: what called the person here has done its work. */
export async function clearNotices(): Promise<void> {
  if (!allowed() || document.visibilityState !== 'visible') return;
  for (const notice of (await (await registration())?.getNotifications()) ?? []) notice.close();
}
