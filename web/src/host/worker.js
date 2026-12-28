// L'ambito di un service worker: i suoi eventi, le pagine che serve, gli script che importa.
(($) => {
"use strict";
for (const i of [0, 1, 3]) $.use(i);
const { give, ons, read, letter, unseal, Promise: P, DOMException } = $, W = globalThis;

let left, reply;
class ExtendableEvent extends Event {
  #wait = [];
  static {
    /** Aspetta tutto, anche quello che si aggiunge intanto. */
    left = async (e) => {
      for (let i = 0; i < e.#wait.length; i++) await e.#wait[i];
    };
  }
  waitUntil(p) {
    this.#wait.push(P.resolve(p));
  }
}
class FetchEvent extends ExtendableEvent {
  #r = null;
  static {
    reply = (e) => e.#r;
  }
  constructor(type, { request, clientId = "", resultingClientId = "", ...o }) {
    super(type, o);
    read(this, { request, clientId, resultingClientId, preloadResponse: P.resolve(), handled: P.resolve() });
  }
  respondWith(r) {
    if (this.#r) throw new DOMException("Failed to execute 'respondWith' on 'FetchEvent': The event has already been responded to.", "InvalidStateError");
    this.#r = P.resolve(r);
    this.stopImmediatePropagation();
  }
}
class ExtendableMessageEvent extends ExtendableEvent {
  constructor(type, { data = null, origin = "", lastEventId = "", source = null, ports = [], ...o } = {}) {
    super(type, o);
    read(this, { data, origin, lastEventId, source, ports });
  }
}

// ── Le pagine ───────────────────────────────────────────────────────────────────────────────────

class Client {
  constructor(id, url) {
    read(this, { id: `${id}`, url, type: "window", frameType: "top-level" });
  }
  postMessage(data, o) {
    const mail = (b) => $.mail(+this.id, b);
    mail(letter(data, o, mail, "Client"));
  }
}
class WindowClient extends Client {
  constructor(id, url, shown) {
    super(id, url);
    read(this, { focused: shown, visibilityState: shown ? "visible" : "hidden" });
  }
  async focus() {
    return this;
  }
  async navigate(url) {
    $.mail(+this.id, $.pack($.resolve(`${url}`), [], [], ""));
    return this;
  }
}
/** Le pagine aperte; `all` = anche quelle che nessuno serve. */
const open = (all) => {
  const v = $.pages(), r = [];
  for (let i = 0; i < v.length; i += 4) if (all || (v[i + 2] && $.covers(v[i + 1]))) r.push(new WindowClient(v[i], v[i + 1], v[i + 3]));
  return r;
};
const client = (id) => open(true).find((c) => c.id === `${id}`);
class Clients {
  async get(id) {
    return client(id);
  }
  async matchAll(o) {
    return /^(window|all)$/.test(o?.type ?? "window") ? open(o?.includeUncontrolled) : [];
  }
  async openWindow() {
    return null;
  }
  async claim() {
    $.mail(0, "c");
  }
}

// ── L'ambito ────────────────────────────────────────────────────────────────────────────────────

class WorkerGlobalScope extends EventTarget {}
class ServiceWorkerGlobalScope extends WorkerGlobalScope {}
ons(ServiceWorkerGlobalScope.prototype, "install activate fetch message messageerror push pushsubscriptionchange notificationclick notificationclose sync periodicsync");
Object.setPrototypeOf(W, ServiceWorkerGlobalScope.prototype);
delete Object.getPrototypeOf(navigator).serviceWorker;
give({ ExtendableEvent, FetchEvent, ExtendableMessageEvent, Client, WindowClient, Clients, WorkerGlobalScope, ServiceWorkerGlobalScope });
read(W, { clients: new Clients(), registration: $.mine() });
Object.assign(W, {
  async skipWaiting() {
    $.skip();
  },
  importScripts(...v) {
    // quelli che mancano si chiedono tutti insieme
    for (const [u, t] of v.map((u) => $.resolve(`${u}`)).map((u) => [u, $.imported(u)])) {
      if (t === undefined) throw new DOMException(`Failed to execute 'importScripts' on 'WorkerGlobalScope': The script at '${u}' failed to load.`, "NetworkError");
      $.runText(t, u);
    }
  },
});

const run = (e) => (dispatchEvent(e), left(e));
return {
  swInstall: () => run(new ExtendableEvent("install")),
  swActivate: () => run(new ExtendableEvent("activate")),
  async swLetter(from, b) {
    const m = unseal($.unpack(b, []), (t) => $.mail(from, t));
    if (m) await run(new ExtendableMessageEvent("message", { ...m, source: client(from), origin: location.origin }));
  },
  async swFetch(from, method, url, h, body, mode, destination, credentials) {
    const headers = new Headers();
    for (let i = 0; i < h.length; i += 2) headers.append(h[i], h[i + 1]);
    const cache = headers.get("x-hk-fresh") ?? "default", referrer = (mode !== "navigate" && client(from)?.url) || "about:client";
    headers.delete("x-hk-fresh");
    const e = new FetchEvent("fetch", { request: new Request(url, { method, headers, body, credentials, cache, referrer, _net: { mode, destination } }), clientId: mode === "navigate" ? "" : `${from}`, resultingClientId: mode === "navigate" ? `${from}` : "", cancelable: true });
    dispatchEvent(e);
    left(e).catch(() => {});
    const r = await reply(e);
    // `false` = la richiesta fallisce: senza rete, o una risposta sigillata a chi vuole leggerla
    return r === null ? null : r instanceof Response && r.type !== "error" && (r.type !== "opaque" || mode === "no-cors") && !r.bodyUsed && $.whole(r);
  },
};
})
