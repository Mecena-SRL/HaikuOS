// Le web app fuori rete: la Cache API e i service worker, sopra gli archivi del sito.
(($) => {
"use strict";
const { give, emit, ons, Promise: P, DOMException, view } = ($.use(0), $);
const T = TypeError, EventTarget = $.face("EventTarget").constructor, { defineProperty } = Object;

// ── Cache ───────────────────────────────────────────────────────────────────────────────────────

const url = (r) => (r instanceof Request ? r.url : $.resolve(`${r}`)).split("#")[0];
const answer = (v) => (v ? $.answer(v[0], v[1], v[2], v[3], v[4]) : undefined);
class Cache {
  #n;
  constructor(n) {
    this.#n = n;
  }
  async put(r, a) {
    if (r instanceof Request && r.method !== "GET") throw new T("Failed to execute 'put' on 'Cache': Request method 'POST' is unsupported");
    if (!/^https?:/.test(url(r))) throw new T("Failed to execute 'put' on 'Cache': Request scheme is unsupported");
    if (a.status === 206) throw new T("Failed to execute 'put' on 'Cache': Partial response (status code 206) is unsupported");
    if (a.bodyUsed) throw new T("Failed to execute 'put' on 'Cache': Response body is already used");
    const { status, headers } = a;
    $.cachePut(this.#n, url(r), status, [...headers].flat(), await a.bytes());
  }
  async add(r) {
    return this.addAll([r]);
  }
  async addAll(list) {
    const v = await P.all([...list].map((r) => fetch(r)));
    if (!v.every((a) => a.ok)) throw new T("Failed to execute 'addAll' on 'Cache': Request failed");
    let i = 0;
    for (const r of list) await this.put(r, v[i++]);
  }
  async match(r, o) {
    if (r instanceof Request && r.method !== "GET" && !o?.ignoreMethod) return undefined;
    return answer($.cacheGet(this.#n, url(r), !!o?.ignoreSearch));
  }
  async matchAll(r, o) {
    if (r === undefined) return $.cacheKeys(this.#n).map((u) => answer($.cacheGet(this.#n, u, false)));
    const a = await this.match(r, o);
    return a ? [a] : [];
  }
  async delete(r, o) {
    if (!o?.ignoreSearch) return $.cacheDel(this.#n, url(r));
    const bare = (u) => u.split("?")[0];
    return $.cacheKeys(this.#n).filter((u) => bare(u) === bare(url(r))).map((u) => $.cacheDel(this.#n, u)).length > 0;
  }
  async keys(r) {
    return $.cacheKeys(this.#n).filter((u) => r === undefined || u === url(r)).map((u) => new Request(u));
  }
}
class CacheStorage {
  async open(n) {
    $.cacheOpen(`${n}`);
    return new Cache(`${n}`);
  }
  async has(n) {
    return $.cacheNames().includes(`${n}`);
  }
  async delete(n) {
    return $.cacheDrop(`${n}`);
  }
  async keys() {
    return $.cacheNames();
  }
  async match(r, o) {
    return answer($.cacheGet(o?.cacheName, url(r), !!o?.ignoreSearch));
  }
}

// ── Service worker ──────────────────────────────────────────────────────────────────────────────

class ServiceWorker extends EventTarget {
  constructor(scriptURL, state) {
    super();
    Object.assign(this, { scriptURL, state });
  }
  postMessage() {}
}
ons(ServiceWorker.prototype, "statechange error");
class ServiceWorkerRegistration extends EventTarget {
  installing = null;
  waiting = null;
  active = null;
  #scope;
  constructor(scope) {
    super();
    this.#scope = scope;
    this._look();
  }
  get scope() {
    return location.origin + this.#scope;
  }
  get updateViaCache() {
    return "imports";
  }
  /** Prende dallo stato vero: chi si sta installando, chi risponde. */
  _look() {
    const v = $.workers3().find((w) => w[0] === this.#scope);
    if (!v) return;
    const [, src, ready] = v, w = this.installing ?? this.active ?? new ServiceWorker(src, "installing");
    this.installing = ready ? null : w;
    this.active = ready ? w : null;
    if (ready && w.state !== "activated") {
      for (const s of ["installed", "activating", "activated"]) {
        w.state = s;
        emit(w, "Event", "statechange", null, 0);
      }
    }
  }
  async unregister() {
    return $.workerDel(this.#scope);
  }
  async update() {
    return this;
  }
  async showNotification() {
    throw new T("No notification permission has been granted for this origin.");
  }
  async getNotifications() {
    return [];
  }
}
ons(ServiceWorkerRegistration.prototype, "updatefound");
const known = new Map();
$.workers3 = () => {
  const v = $.workersNow(), r = [];
  for (let i = 0; i < v.length; i += 3) r.push([v[i], v[i + 1], v[i + 2]]);
  return r;
};
const of = (scope) => {
  if (!known.has(scope)) known.set(scope, new ServiceWorkerRegistration(scope));
  return known.get(scope);
};
/** Il worker che copre un indirizzo: quello con l'ambito più lungo. */
const cover = (path) => $.workers3().map((w) => w[0]).filter((s) => path.startsWith(s)).sort((a, b) => b.length - a.length)[0];
class ServiceWorkerContainer extends EventTarget {
  #ready = P.withResolvers();
  constructor() {
    super();
    this._look();
  }
  get controller() {
    const s = cover(location.pathname);
    return s !== undefined && $.controlled() ? of(s).active : null;
  }
  get ready() {
    return this.#ready.promise;
  }
  async register(src, o) {
    const u = $.resolve(`${src}`);
    if ($.originOf(u) !== location.origin) throw new DOMException(`Failed to register a ServiceWorker: The origin of the provided scriptURL ('${$.originOf(u)}') does not match the current origin ('${location.origin}').`, "SecurityError");
    const r = await fetch(u, { headers: { "x-hk-bypass": "1" } });
    if (!r.ok) throw new T(`Failed to register a ServiceWorker for scope ('${o?.scope ?? "./"}') with script ('${u}'): A bad HTTP response code (${r.status}) was received when fetching the script.`);
    if (!/javascript|ecmascript/.test(r.headers.get("content-type") ?? "")) throw new DOMException(`Failed to register a ServiceWorker: The script has an unsupported MIME type ('${r.headers.get("content-type")}').`, "SecurityError");
    return of($.workerAdd(u, o?.scope === undefined ? undefined : `${o.scope}`, await r.text()));
  }
  async getRegistration(u = "") {
    const s = cover(new URL(u, document.baseURI).pathname);
    return s === undefined ? undefined : of(s);
  }
  async getRegistrations() {
    return $.workers3().map((w) => of(w[0]));
  }
  startMessages() {}
  /** Il Browser ha finito di installare qualcosa. */
  _look() {
    for (const r of known.values()) r._look();
    const s = cover(location.pathname);
    if (s !== undefined && of(s).active) this.#ready.resolve(of(s));
  }
}
ons(ServiceWorkerContainer.prototype, "controllerchange message messageerror");
const caches = new CacheStorage();
give({ Cache, CacheStorage, ServiceWorker, ServiceWorkerRegistration, ServiceWorkerContainer, caches });
if ($.window) $.workers = new ServiceWorkerContainer();

return { installed: () => $.workers?._look() };
})
