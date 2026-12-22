// Le web app fuori rete: la Cache API e i service worker, sopra gli archivi del sito.
(($) => {
"use strict";
const { give, emit, ons, read, letter, unseal, task, Promise: P, DOMException } = ($.use(0), $.use(1), $);
const T = TypeError, EventTarget = $.face("EventTarget").constructor;

// ── Cache ───────────────────────────────────────────────────────────────────────────────────────

const url = (r) => (r instanceof Request ? r.url : $.resolve(`${r}`)).split("#")[0];
const SEALED = "x-hk-sealed", answer = (v) => (v ? (v[3].includes(SEALED) ? $.sealed(v) : $.answer(...v)) : undefined);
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
    const { type } = a, v = await $.whole(a);
    $.cachePut(this.#n, url(r), v[0], type === "opaque" ? [...v[3], SEALED, "1"] : v[3], v[4]);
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

/** I worker del sito adesso; stato: 0 da installare, 1 risponde alle pagine, 2 pronto ma aspetta. */
const now = () => {
  const v = $.workersNow(), r = [];
  for (let i = 0; i < v.length; i += 5) r.push({ id: v[i], scope: v[i + 1], url: v[i + 2], state: v[i + 3], module: v[i + 4] });
  return r;
};
const STEPS = ["installing", "installed", "activating", "activated"], made = new Map(), known = new Map();
class ServiceWorker extends EventTarget {
  state = "parsed";
  constructor(id, scriptURL) {
    super();
    made.set(id, this);
    read(this, { scriptURL });
  }
  postMessage(data, o) {
    const to = [...made].find((m) => m[1] === this)[0], mail = (text) => $.mail(to, text);
    mail(letter(data, o, mail));
  }
}
ons(ServiceWorker.prototype, "statechange error");
class ServiceWorkerRegistration extends EventTarget {
  installing = null;
  waiting = null;
  active = null;
  navigationPreload = { enable: async () => {}, disable: async () => {}, setHeaderValue: async () => {}, getState: async () => ({ enabled: false, headerValue: "true" }) };
  #scope;
  constructor(scope, quiet) {
    super();
    this.#scope = scope;
    known.set(scope, this);
    this._look(quiet);
  }
  get scope() {
    return location.origin + this.#scope;
  }
  get updateViaCache() {
    return "imports";
  }
  #step(w, state, quiet) {
    for (const k of ["installing", "waiting", "active"]) if (this[k] === w) this[k] = null;
    const place = { installing: "installing", installed: "waiting", activating: "active", activated: "active" }[state];
    if (place) this[place] = w;
    w.state = state;
    if (!quiet) emit(w, "Event", "statechange", null, 0);
  }
  /** Passa allo stato vero, un gradino alla volta; `quiet` = era già così quando si è guardato. */
  _look(quiet) {
    const mine = now().filter((w) => w.scope === this.#scope);
    for (const w of [this.installing, this.waiting, this.active]) if (w && !mine.some((m) => made.get(m.id) === w)) this.#step(w, "redundant");
    for (const m of mine) {
      let w = made.get(m.id);
      const fresh = !w;
      if (fresh) this.#step((w = new ServiceWorker(m.id, m.url)), "installing", true);
      if (fresh && !quiet) task(emit, this, "Event", "updatefound", null, 0);
      for (let i = STEPS.indexOf(w.state) + 1; i <= [0, 3, 1][m.state]; i++) this.#step(w, STEPS[i], quiet);
    }
  }
  async unregister() {
    const r = $.workerDel(this.#scope);
    this._look();
    return r;
  }
  /** Rilegge lo script: se è cambiato, il nuovo si installa accanto a quello che risponde adesso. */
  async update() {
    const w = now().find((w) => w.scope === this.#scope);
    if (w) await add(w.url, this.#scope, w.module);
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
const of = (scope, quiet) => known.get(scope) ?? new ServiceWorkerRegistration(scope, quiet);
/** Il worker che copre un indirizzo: quello con l'ambito più lungo. */
const cover = (path) => now().map((w) => w.scope).filter((s) => path.startsWith(s)).sort((a, b) => b.length - a.length)[0];
const add = async (u, scope, module) => {
  const r = await fetch(u, { cache: "no-cache", headers: { "x-hk-bypass": "1", "service-worker": "script" } });
  if (!r.ok) throw new T(`Failed to register a ServiceWorker for scope ('${scope ?? "./"}') with script ('${u}'): A bad HTTP response code (${r.status}) was received when fetching the script.`);
  if (!/javascript|ecmascript/.test(r.headers.get("content-type") ?? "")) throw new DOMException(`Failed to register a ServiceWorker: The script has an unsupported MIME type ('${r.headers.get("content-type")}').`, "SecurityError");
  const reg = of($.workerAdd(u, scope, await r.text(), module));
  reg._look();
  return reg;
};
class ServiceWorkerContainer extends EventTarget {
  #ready = P.withResolvers();
  #was = null;
  constructor() {
    super();
    for (const w of now()) of(w.scope, true);
    this.#was = this.controller;
    this.#told();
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
    return add(u, o?.scope === undefined ? undefined : `${o.scope}`, o?.type === "module");
  }
  async getRegistration(u = "") {
    const s = cover(new URL(u, document.baseURI).pathname);
    return s === undefined ? undefined : of(s);
  }
  async getRegistrations() {
    return [...new Set(now().map((w) => w.scope))].map(of);
  }
  startMessages() {}
  #told() {
    const s = cover(location.pathname);
    if (s !== undefined && of(s).active) this.#ready.resolve(of(s));
  }
  /** Una lettera: `s` = qualche worker ha cambiato stato, `c` = uno ha preso le pagine, se no viene da lui. */
  _mail(text) {
    for (const s of new Set([...known.keys(), ...now().map((w) => w.scope)])) of(s)._look();
    this.#told();
    if (this.controller !== this.#was) {
      this.#was = this.controller;
      emit(this, "Event", "controllerchange", null, 0);
    }
    if (text.length < 2) return;
    const { g } = JSON.parse(text);
    if (g) return void (location.href = g);
    const m = unseal(text, (t) => $.mail(now().find((w) => w.state === 1)?.id ?? 0, t));
    if (m) emit(this, "MessageEvent", "message", { ...m, origin: location.origin, source: this.controller, lastEventId: "" }, 0);
  }
}
ons(ServiceWorkerContainer.prototype, "controllerchange message messageerror");
const caches = new CacheStorage(), me = $.me();
give({ Cache, CacheStorage, ServiceWorker, ServiceWorkerRegistration, ServiceWorkerContainer, caches });
if (!me) $.workers = new ServiceWorkerContainer();
$.mine = () => of(now().find((w) => w.id === me)?.scope ?? "/", true);

return { mail: (text) => $.workers?._mail(text) };
})
