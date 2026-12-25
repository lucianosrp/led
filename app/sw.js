// Opens at once and works offline: the page comes from the phone, a newer one
// is fetched behind it. The API is never cached here.
const V = "led-VERSION";
const FILES = ["/", "/icon-192.png", "/icon-180.png"];
self.addEventListener("install", (e) =>
  e.waitUntil(
    caches
      .open(V)
      .then((c) => c.addAll(FILES.map((f) => new Request(f, { cache: "reload" }))))
      .then(() => self.skipWaiting()),
  ),
);
self.addEventListener("activate", (e) =>
  e.waitUntil(
    caches
      .keys()
      .then((ks) => Promise.all(ks.filter((k) => k !== V).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  ),
);
self.addEventListener("fetch", (e) => {
  const u = new URL(e.request.url);
  if (e.request.method !== "GET" || u.origin !== location.origin || u.pathname.startsWith("/api/") || u.pathname.endsWith(".webmanifest"))
    return;
  if (e.request.mode === "navigate") e.respondWith(caches.match("/").then((r) => r || fetch(e.request)));
  else e.respondWith(caches.match(e.request).then((r) => r || fetch(e.request)));
});
