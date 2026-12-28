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
    const to = [...made].find((m) => m[1] === this)[0], mail = (b) => $.mail(to, b);
    mail(letter(data, o, mail, "ServiceWorker"));
  }
}
ons(ServiceWorker.prototype, "statechange error");
/** Il worker che risponde alla pagina è cambiato, o ce n'è uno. */
let told;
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
  /** Un gradino: il posto di chi non serve più resta suo finché l'ha saputo. */
  #step(w, state, quiet) {
    if (w.state === "redundant" || (state !== "redundant" && STEPS.indexOf(state) !== STEPS.indexOf(w.state) + 1)) return;
    const leave = () => {
      for (const k of ["installing", "waiting", "active"]) if (this[k] === w) this[k] = null;
    };
    if (state !== "redundant") leave();
    const place = { installing: "installing", installed: "waiting", activating: "active", activated: "active" }[state];
    if (place) this[place] = w;
    w.state = state;
    if (quiet) return;
    emit(w, "Event", "statechange", null, 0);
    if (place === "active") told();
    else if (!place) leave();
  }
  /** Passa allo stato vero, un gradino per giro; `quiet` = era già così quando si è guardato. */
  _look(quiet) {
    const mine = now().filter((w) => w.scope === this.#scope), go = quiet ? (f) => f() : task;
    for (const w of [this.installing, this.waiting, this.active]) if (w && !mine.some((m) => made.get(m.id) === w)) go(() => this.#step(w, "redundant"));
    for (const m of mine) {
      let w = made.get(m.id);
      const fresh = !w;
      if (fresh) this.#step((w = new ServiceWorker(m.id, m.url)), "installing", true);
      if (fresh && !quiet) task(emit, this, "Event", "updatefound", null, 0);
      for (let i = 1; i <= [0, 3, 1][m.state]; i++) go(() => this.#step(w, STEPS[i], quiet));
    }
  }
  async unregister() {
    const r = $.workerDel(this.#scope);
    this._look();
    return r;
  }
  /** Rilegge gli script: se sono cambiati, il nuovo si installa accanto a quello che risponde adesso. */
  async update() {
    const w = now().findLast((w) => w.scope === this.#scope), v = $.workerParts(w?.id ?? 0);
    if (!w) throw new T("Failed to update a ServiceWorker: the registration was removed.");
    let old = false;
    for (let i = 0; i < v.length && !old; i += 2) old = await script(v[i]).then((r) => r.ok && r.text()).then((t) => t !== false && t !== v[i + 1]);
    return add(w.url, this.scope, w.module, old);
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
const script = (u) => fetch(u, { cache: "no-cache", headers: { "x-hk-bypass": "1", "service-worker": "script" } });
const add = async (u, scope, module, force) => {
  const r = await script(u);
  if (!r.ok) throw new T(`Failed to register a ServiceWorker for scope ('${scope}') with script ('${u}'): A bad HTTP response code (${r.status}) was received when fetching the script.`);
  if (!/javascript|ecmascript/.test(r.headers.get("content-type") ?? "")) throw new DOMException(`Failed to register a ServiceWorker: The script has an unsupported MIME type ('${r.headers.get("content-type")}').`, "SecurityError");
  const reg = of($.workerAdd(u, scope, await r.text(), module, r.headers.get("service-worker-allowed") ?? ".", force));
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
    task(() => this.#told());
  }
  static {
    told = () => $.workers.#told();
  }
  get controller() {
    const s = cover(location.pathname);
    return s !== undefined && $.controlled() ? of(s).active : null;
  }
  get ready() {
    return this.#ready.promise;
  }
  async register(src, o) {
    const u = $.resolve(`${src}`), scope = o?.scope === undefined ? new URL(".", u).href : $.resolve(`${o.scope}`), module = o?.type === "module";
    if ($.originOf(u) !== location.origin) throw new DOMException(`Failed to register a ServiceWorker: The origin of the provided scriptURL ('${$.originOf(u)}') does not match the current origin ('${location.origin}').`, "SecurityError");
    // già registrato: se è cambiato lo si scopre aprendo le pagine
    const w = now().findLast((w) => w.scope === new URL(scope).pathname);
    return w?.url === u && w.module === module ? of(w.scope) : add(u, scope, module);
  }
  async getRegistration(u = "") {
    await new P((r) => task(r));
    const s = cover(new URL(u, document.baseURI).pathname);
    return s === undefined ? undefined : of(s);
  }
  async getRegistrations() {
    await new P((r) => task(r));
    return [...new Set(now().map((w) => w.scope))].map((s) => of(s));
  }
  startMessages() {}
  #told() {
    const s = cover(location.pathname);
    if (s !== undefined && of(s).active) this.#ready.resolve(of(s));
    if (this.controller === this.#was) return;
    this.#was = this.controller;
    emit(this, "Event", "controllerchange", null, 0);
  }
  /** Una lettera del worker `id`: `s` = ha cambiato stato, `c` = ha preso le pagine. */
  _mail(id, b) {
    for (const s of new Set([...known.keys(), ...now().map((w) => w.scope)])) of(s)._look();
    task(() => {
      told();
      if (b.length < 2) return;
      const v = $.unpack(b, []);
      // un testo solo = l'indirizzo dove andare
      if (typeof v === "string") return void (location.href = v);
      const m = unseal(v, (t) => $.mail(id, t));
      if (m) emit(this, "MessageEvent", "message", { ...m, origin: location.origin, source: made.get(id) ?? null, lastEventId: "" }, 0);
    });
  }
}
ons(ServiceWorkerContainer.prototype, "controllerchange message messageerror");
const caches = new CacheStorage(), me = $.me();
give({ Cache, CacheStorage, ServiceWorker, ServiceWorkerRegistration, ServiceWorkerContainer, caches });
if (!me) $.workers = new ServiceWorkerContainer();
$.mine = () => of(now().find((w) => w.id === me)?.scope ?? "/", true);
/** Il worker che gira qui serve questo indirizzo? */
$.covers = (u) => now().find((w) => w.id === me)?.scope === cover(new URL(u).pathname);

return {
  mail: (id, b) => $.workers?._mail(id, b),
  /** La pagina è pronta: chi la serve controlla se è cambiato. */
  renew: () => setTimeout(() => of(cover(location.pathname) ?? "/", true).update().catch(() => {}), 1000),
};
})
