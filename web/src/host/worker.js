// L'ambito di un service worker: i suoi eventi, le pagine che serve, gli script che importa.
(($) => {
"use strict";
for (const i of [0, 1, 3]) $.use(i);
const { give, ons, read, letter, unseal, Promise: P, DOMException } = $, W = globalThis;
const mail = (text) => $.mail(0, text);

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

/** L'indirizzo della pagina che ci ha parlato per ultima: le altre dello stesso sito ricevono le stesse lettere. */
let page = "";
class Client {
  postMessage(data, o) {
    mail(letter(data, o, mail));
  }
}
read(Client.prototype, { id: "1", type: "window", frameType: "top-level", url: () => page });
class WindowClient extends Client {
  async focus() {
    return this;
  }
  async navigate(url) {
    mail(JSON.stringify({ g: $.resolve(`${url}`) }));
    return this;
  }
}
read(WindowClient.prototype, { focused: true, visibilityState: "visible" });
const client = new WindowClient();
class Clients {
  async get(id) {
    return id === client.id && page ? client : undefined;
  }
  async matchAll() {
    return page ? [client] : [];
  }
  async openWindow() {
    return null;
  }
  async claim() {
    mail("c");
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
    for (const u of v.map((u) => $.resolve(`${u}`))) {
      const t = $.imported(u);
      if (t === undefined) throw new DOMException(`Failed to execute 'importScripts' on 'WorkerGlobalScope': The script at '${u}' failed to load.`, "NetworkError");
      $.runText(t, u);
    }
  },
});

const run = (e) => (dispatchEvent(e), left(e));
return {
  swInstall: () => run(new ExtendableEvent("install")),
  swActivate: () => run(new ExtendableEvent("activate")),
  async swLetter(from, text) {
    page = from;
    const m = unseal(text, mail);
    if (m) await run(new ExtendableMessageEvent("message", { ...m, source: client, origin: location.origin }));
  },
  async swFetch(from, method, url, h, body, mode, destination, credentials) {
    page = from;
    const headers = new Headers();
    for (let i = 0; i < h.length; i += 2) headers.append(h[i], h[i + 1]);
    const e = new FetchEvent("fetch", { request: new Request(url, { method, headers, body, credentials, _net: { mode, destination } }), clientId: mode === "navigate" ? "" : client.id, resultingClientId: mode === "navigate" ? client.id : "", cancelable: true });
    dispatchEvent(e);
    left(e).catch(() => {});
    const r = await reply(e);
    if (r === null) return null;
    if (!(r instanceof Response) || r.type === "error") throw new TypeError("Failed to fetch");
    return $.whole(r);
  },
};
})
