// Only exists for the page to be installed on the home screen. Nothing is kept:
// without the computer there is nobody to talk to.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));
