// Keeps the shell of the page, so that the installed app opens while the PC is away.
// What the API answers is never stored: the data of the PC stays in the memory of the page.
// The two placeholders are filled by the build (vite.config.ts).
const CACHE = 'hp-shell-__VERSION__';
const FILES = [/*__FILES__*/];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => cache.addAll(FILES))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((name) => name !== CACHE).map((name) => caches.delete(name))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== 'GET' || url.origin !== self.location.origin) return;
  if (url.pathname === '/api' || url.pathname.startsWith('/api/')) return;
  const key = request.mode === 'navigate' ? '/' : url.pathname;
  if (!FILES.includes(key)) return;
  const cached = () => caches.match(key);
  event.respondWith(
    // Hashed files never change; the others come from the PC when it answers.
    key.startsWith('/assets/')
      ? cached().then((hit) => hit ?? fetch(request))
      : fetch(request)
          .then((response) => (response.ok ? response : cached().then((hit) => hit ?? response)))
          .catch(() => cached().then((hit) => hit ?? Response.error())),
  );
});
