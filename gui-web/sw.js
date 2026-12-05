// App shell cache. Only explicit static files are cached, network first so
// security fixes reach existing clients. No push, no background sync.
var CACHE = "nomo-v2";
var SHELL = [
  "./",
  "./index.html",
  "./styles.css",
  "./app.js",
  "./fixtures.js",
  "./js/api.js",
  "./js/html.js",
  "./manifest.json",
  "./icon.svg",
  "./views/overview.js",
  "./views/chat.js",
  "./views/intercept.js",
  "./views/live.js",
  "./views/holds.js",
  "./views/ledger.js",
  "./views/registry.js",
  "./views/policy.js",
  "./views/providers.js",
  "./views/models.js",
  "./views/replay.js",
  "./views/sessions.js",
  "./views/connectors.js",
  "./views/facts.js",
  "./views/taint.js",
  "./views/audit.js",
  "./views/cli.js",
  "./views/github.js",
  "./views/settings.js",
  "./views/shortcuts.js",
  "./views/artifacts.js"
];
var SHELL_PATHS = SHELL.map(function (path) { return path.replace(/^\.\//, ""); });

function isShellUrl(url) {
  if (url.origin !== self.location.origin) return false;
  var scopePath = new URL(self.registration.scope).pathname;
  if (url.pathname === scopePath.replace(/\/$/, "")) return true;
  if (url.pathname.indexOf(scopePath) !== 0) return false;
  var rel = url.pathname.slice(scopePath.length);
  return rel === "" || SHELL_PATHS.indexOf(rel) >= 0;
}

function networkFirst(request, cacheResponse, fallbackToIndex) {
  return fetch(request).then(function (res) {
    if (cacheResponse && res && res.ok && res.type === "basic") {
      var copy = res.clone();
      caches.open(CACHE).then(function (c) { c.put(request, copy); });
    }
    return res;
  }).catch(function () {
    return caches.match(request).then(function (hit) {
      if (hit) return hit;
      if (fallbackToIndex) return caches.match("./index.html");
      throw new Error("offline and not cached");
    });
  });
}

self.addEventListener("install", function (e) {
  e.waitUntil(caches.open(CACHE).then(function (c) { return c.addAll(SHELL); }).then(function () { return self.skipWaiting(); }));
});

self.addEventListener("activate", function (e) {
  e.waitUntil(caches.keys().then(function (keys) {
    return Promise.all(keys.filter(function (k) { return k !== CACHE; }).map(function (k) { return caches.delete(k); }));
  }).then(function () { return self.clients.claim(); }));
});

self.addEventListener("fetch", function (e) {
  if (e.request.method !== "GET") return;
  var url = new URL(e.request.url);
  if (isShellUrl(url)) {
    e.respondWith(networkFirst(e.request, true, e.request.mode === "navigate"));
    return;
  }
  if (e.request.mode === "navigate") {
    e.respondWith(networkFirst(e.request, false, true));
  }
});
