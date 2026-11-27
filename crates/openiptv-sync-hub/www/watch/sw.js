// Keeps Watch's own files, so the installed app opens at once and can say when the hub is away.
// Lists, streams, and posters always come from the hub and are never kept here.
const CACHE = 'openiptv-watch-12';
const SHELL = ['./', 'watch.js', 'watch.css', 'mark.svg', 'live.svg', 'movies.svg', 'series.svg', 'icon-180.png', 'icon-192.png', 'playlist.svg', 'catchup.svg', 'favourites.svg'];

self.addEventListener('install', (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((key) => key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  const scope = new URL(self.registration.scope);
  if (event.request.method !== 'GET' || url.origin !== scope.origin || !url.pathname.startsWith(scope.pathname)) return;
  const inside = url.pathname.slice(scope.pathname.length);
  if (inside.startsWith('s/') || inside.startsWith('img/')) return;
  // The hub first, so a new version shows straight away; the kept copy only when it is away.
  event.respondWith(
    fetch(event.request)
      .then((answer) => {
        if (answer.ok) {
          const copy = answer.clone();
          caches.open(CACHE).then((cache) => cache.put(event.request, copy));
        }
        return answer;
      })
      .catch(() => caches.match(event.request, { ignoreSearch: true }).then((kept) => kept || Response.error())),
  );
});
