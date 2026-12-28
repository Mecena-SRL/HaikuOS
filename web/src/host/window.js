// La finestra per gli script: navigator, cronologia, segnali, canali, elementi con una classe loro, osservatori,
// fogli di stile come oggetti, caratteri.
(($) => {
"use strict";
const { give, encode, isCtor, task, emit, ons, Promise: P, DOMException, setTimeout, clearTimeout, structuredClone } = $;
const { defineProperty, defineProperties, keys, assign, freeze, setPrototypeOf, getOwnPropertyDescriptor } = Object, iter = Symbol.iterator, T = TypeError, W = globalThis, EventTarget = $.face("EventTarget").constructor;
const deny = (name, msg) => P.reject(new DOMException(msg, name));
/** Proprietà che si leggono soltanto: il valore, o la funzione che lo dà. */
const read = (o, all) => {
  for (const k of keys(all)) defineProperty(o, k, { get: typeof all[k] === "function" ? all[k] : () => all[k], enumerable: true, configurable: true });
  return o;
};
$.read = read;

// ── Fermarsi a metà ─────────────────────────────────────────────────────────────────────────────

let halt;
class AbortSignal extends EventTarget {
  #on = false;
  #why;
  static {
    halt = (s, why) => {
      if (s.#on) return;
      s.#on = true;
      s.#why = why === undefined ? new DOMException("signal is aborted without reason", "AbortError") : why;
      emit(s, "Event", "abort", null, 0);
    };
  }
  get aborted() {
    return this.#on;
  }
  get reason() {
    return this.#why;
  }
  throwIfAborted() {
    if (this.#on) throw this.#why;
  }
  static abort(why) {
    const s = new AbortSignal();
    halt(s, why);
    return s;
  }
  static timeout(ms) {
    const s = new AbortSignal();
    setTimeout(() => halt(s, new DOMException("signal timed out", "TimeoutError")), ms);
    return s;
  }
  static any(list) {
    const s = new AbortSignal();
    for (const x of list) {
      if (x.aborted) {
        halt(s, x.reason);
        break;
      }
      x.addEventListener("abort", () => halt(s, x.reason), { once: true });
    }
    return s;
  }
}
ons(AbortSignal.prototype, "abort");
class AbortController {
  #signal = new AbortSignal();
  get signal() {
    return this.#signal;
  }
  abort(why) {
    halt(this.#signal, why);
  }
}

// ── Domande sulla finestra ──────────────────────────────────────────────────────────────────────

const queries = new Set();
class MediaQueryList extends EventTarget {
  #was;
  constructor(media) {
    super();
    read(this, { media });
    this.#was = this.matches;
  }
  get matches() {
    return $.media(this.media);
  }
  addListener(f) {
    this.addEventListener("change", f);
  }
  removeListener(f) {
    this.removeEventListener("change", f);
  }
  addEventListener(...a) {
    queries.add(this);
    super.addEventListener(...a);
  }
  _look() {
    const now = this.matches;
    if (now === this.#was) return;
    this.#was = now;
    emit(this, "MediaQueryListEvent", "change", { media: this.media, matches: now }, 0);
  }
}
/** Mettere `on…` fa anche altro (chi ascolta resta vivo, una porta parte). */
const onSet = (C, k, f) => {
  ons(C.prototype, k);
  const d = getOwnPropertyDescriptor(C.prototype, `on${k}`), { set } = d;
  d.set = function (v) {
    f(this);
    set.call(this, v);
  };
  defineProperty(C.prototype, `on${k}`, d);
};
onSet(MediaQueryList, "change", (q) => queries.add(q));

class VisualViewport extends EventTarget {}
read(VisualViewport.prototype, { width: () => $.size()[0], height: () => $.size()[1], offsetLeft: 0, offsetTop: 0, pageLeft: 0, pageTop: () => W.scrollY, scale: 1 });
ons(VisualViewport.prototype, "resize scroll scrollend");
const visualViewport = new VisualViewport();

class ScreenOrientation extends EventTarget {
  type = "landscape-primary";
  angle = 0;
  lock() {
    return deny("NotSupportedError", "screen.orientation.lock() is not available on this device.");
  }
  unlock() {}
}
ons(ScreenOrientation.prototype, "change");
class Screen extends EventTarget {}
const orientation = new ScreenOrientation();
read(Screen.prototype, { width: () => $.size()[0], height: () => $.size()[1], availWidth: () => $.size()[0], availHeight: () => $.size()[1], availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, isExtended: false, orientation });

// ── Chi siamo ───────────────────────────────────────────────────────────────────────────────────

const brands = [{ brand: "Chromium", version: "120" }, { brand: "Not A(Brand", version: "24" }];
class Clipboard extends EventTarget {
  async writeText(s) {
    $.copy(`${s}`);
  }
  async write(v) {
    for (const x of v) if (x.types.includes("text/plain")) $.copy(await (await x.getType("text/plain")).text());
  }
  readText() {
    return deny("NotAllowedError", "Read permission denied.");
  }
  read() {
    return deny("NotAllowedError", "Read permission denied.");
  }
}
class ClipboardItem {
  #v;
  constructor(v) {
    this.#v = v;
  }
  get types() {
    return keys(this.#v);
  }
  async getType(t) {
    const v = await this.#v[t];
    return typeof v === "string" ? new Blob([v], { type: t }) : v;
  }
  static supports(t) {
    return t === "text/plain";
  }
}
class PermissionStatus extends EventTarget {
  state = "prompt";
}
ons(PermissionStatus.prototype, "change");
/** Un nome alla volta: chi chiede aspetta che finisca chi lo tiene. */
class LockManager {
  #held = new Map();
  request(name, o, f = o) {
    const old = this.#held.get(name) ?? P.resolve();
    if (o?.ifAvailable && this.#held.has(name)) return P.resolve(f(null));
    const run = old.then(() => f({ name, mode: o?.mode ?? "exclusive" })), done = run.then(() => {}, () => {}).then(() => {
      if (this.#held.get(name) === done) this.#held.delete(name);
    });
    this.#held.set(name, done);
    return run;
  }
  async query() {
    return { held: [...this.#held.keys()].map((name) => ({ name, mode: "exclusive" })), pending: [] };
  }
}

const b64 = (b) => new Uint8Array(b).toBase64({ alphabet: "base64url", omitPadding: true });
class PublicKeyCredential {
  type = "public-key";
  authenticatorAttachment = "platform";
  static async isUserVerifyingPlatformAuthenticatorAvailable() {
    return true;
  }
  static async isConditionalMediationAvailable() {
    return false;
  }
  getClientExtensionResults() {
    return {};
  }
  toJSON() {
    const r = {};
    for (const k of keys(this.response)) if (this.response[k]) r[k] = b64(this.response[k]);
    return { id: this.id, rawId: this.id, type: this.type, authenticatorAttachment: "platform", clientExtensionResults: {}, response: r };
  }
}
class AuthenticatorAttestationResponse {
  getTransports() {
    return ["internal"];
  }
}
class AuthenticatorAssertionResponse {}
class CredentialsContainer {
  async #ask(create, o) {
    const r = $.credential(create, o ?? {}), c = new PublicKeyCredential(), of = (b) => b.slice().buffer;
    c.rawId = of(r.id);
    c.id = b64(c.rawId);
    c.response = create
      ? assign(new AuthenticatorAttestationResponse(), { clientDataJSON: of(r.clientDataJSON), attestationObject: of(r.attestationObject) })
      : assign(new AuthenticatorAssertionResponse(), { clientDataJSON: of(r.clientDataJSON), authenticatorData: of(r.authenticatorData), signature: of(r.signature), userHandle: r.userHandle.length ? of(r.userHandle) : null });
    return c;
  }
  create(o) {
    return this.#ask(true, o);
  }
  get(o) {
    return this.#ask(false, o);
  }
  async store() {}
  async preventSilentAccess() {}
}

const empty = (o) => assign(new EventTarget(), o), info = { architecture: "x86", bitness: "64", model: "", platformVersion: "", uaFullVersion: "120.0.0.0", fullVersionList: brands, wow64: false };
class Navigator {
  javaEnabled() {
    return false;
  }
  sendBeacon(url, body = null) {
    fetch(url, { method: "POST", body, mode: "no-cors", credentials: "include", keepalive: true }).catch(() => {});
    return true;
  }
  vibrate() {
    return false;
  }
  getGamepads() {
    return [];
  }
  registerProtocolHandler() {}
}
read(Navigator.prototype, {
  userAgent: "Mozilla/5.0 (X11; HaikuOS) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36", appName: "Netscape", appVersion: "5.0", appCodeName: "Mozilla", product: "Gecko", productSub: "20030107", vendor: "Google Inc.", platform: "Linux x86_64",
  language: "it-IT", languages: freeze(["it-IT", "it", "en-US", "en"]), cookieEnabled: true, doNotTrack: "1", globalPrivacyControl: true, hardwareConcurrency: 2, maxTouchPoints: 0, deviceMemory: 4, webdriver: false, pdfViewerEnabled: false, plugins: freeze([]), mimeTypes: freeze([]),
  onLine: () => $.online(), clipboard: new Clipboard(), locks: new LockManager(), userActivation: { hasBeenActive: true, isActive: false }, connection: empty({ effectiveType: "4g", rtt: 50, downlink: 10, saveData: false }), credentials: new CredentialsContainer(),
  permissions: { query: async ({ name }) => assign(new PermissionStatus(), { name }) },
  storage: { estimate: async () => { const [usage, quota] = $.usage(); return { usage, quota }; }, persist: async () => $.usage()[2], persisted: async () => $.usage()[2] },
  mediaDevices: empty({ enumerateDevices: async () => [], getUserMedia: () => deny("NotFoundError", "Requested device not found"), getSupportedConstraints: () => ({}) }),
  geolocation: { getCurrentPosition: (_, no) => no && task(no, { code: 1, message: "User denied Geolocation", PERMISSION_DENIED: 1 }), watchPosition: (_, no) => (no && task(no, { code: 1, message: "User denied Geolocation", PERMISSION_DENIED: 1 }), 1), clearWatch() {} },
  userAgentData: { brands, mobile: false, platform: "Linux", getHighEntropyValues: async (v) => assign({ brands, mobile: false, platform: "Linux" }, ...v.map((k) => ({ [k]: info[k] }))), toJSON: () => ({ brands, mobile: false, platform: "Linux" }) },
});
if ($.secure()) {
  read(Navigator.prototype, {
    serviceWorker() {
      $.use(3);
      return $.workers;
    },
  });
}

class History {
  get length() {
    return $.depth();
  }
  get state() {
    return $.state();
  }
  get scrollRestoration() {
    return $.ownScroll() ? "manual" : "auto";
  }
  set scrollRestoration(v) {
    if (v === "manual" || v === "auto") $.ownScroll(v === "manual");
  }
  pushState(s, _, url) {
    $.visit(structuredClone(s), url, false);
  }
  replaceState(s, _, url) {
    $.visit(structuredClone(s), url, true);
  }
  go(n = 0) {
    task($.step, +n);
  }
  back() {
    this.go(-1);
  }
  forward() {
    this.go(1);
  }
}

class Crypto {
  get subtle() {
    return subtle;
  }
  getRandomValues(v) {
    if (v.byteLength > 65536) throw new DOMException(`Failed to execute 'getRandomValues' on 'Crypto': The ArrayBufferView's byte length (${v.byteLength}) exceeds the number of bytes of entropy available via this API (65536).`, "QuotaExceededError");
    new Uint8Array(v.buffer, v.byteOffset, v.byteLength).set($.random(v.byteLength));
    return v;
  }
  randomUUID() {
    return $.uuid();
  }
}
const subtle = {
  async digest(a, data) {
    const r = $.digest(`${a?.name ?? a}`.toUpperCase(), $.view(data));
    if (!r) throw new DOMException("Algorithm: Unrecognized name", "NotSupportedError");
    return r.buffer;
  },
};
for (const k of ["encrypt", "decrypt", "sign", "verify", "generateKey", "deriveKey", "deriveBits", "importKey", "exportKey", "wrapKey", "unwrapKey"]) subtle[k] = () => deny("NotSupportedError", "The algorithm is not supported");

// ── Messaggi ────────────────────────────────────────────────────────────────────────────────────

const message = (to, data, more) => emit(to, "MessageEvent", "message", { data, origin: "", lastEventId: "", source: null, ports: [], ...more }, 0);
/** Chi viene passato (`[porta]`, `{ transfer: [porta] }`) e quello che si copia. */
const send = (data, o) => {
  const t = Array.isArray(o) ? o : o?.transfer ?? [], ports = t.filter((x) => x instanceof MessagePort);
  // una porta passa così com'è: nella copia prende il posto di un segno
  return { data: ports.length ? swap(data, ports) : structuredClone(data, { transfer: t }), ports: freeze(ports) };
};
const swap = (v, ports) => {
  if (ports.includes(v)) return v;
  if (v === null || typeof v !== "object" || ![Object.prototype, Array.prototype, null].includes(Object.getPrototypeOf(v))) return structuredClone(v);
  const r = Array.isArray(v) ? [] : {};
  for (const k of keys(v)) r[k] = swap(v[k], ports);
  return r;
};
let join;
class MessagePort extends EventTarget {
  #to = null;
  #wait = [];
  static {
    join = (a, b) => {
      a.#to = b;
      b.#to = a;
    };
  }
  #take(m) {
    if (this.#wait) this.#wait.push(m);
    else task(message, this, m.data, { ports: m.ports });
  }
  postMessage(data, o) {
    this.#to?.#take(send(data, o));
  }
  start() {
    const v = this.#wait ?? [];
    this.#wait = null;
    for (const m of v) this.#take(m);
  }
  close() {
    this.#to = null;
  }
}
onSet(MessagePort, "message", (p) => p.start());
ons(MessagePort.prototype, "messageerror close");
class MessageChannel {
  port1 = new MessagePort();
  port2 = new MessagePort();
  constructor() {
    join(this.port1, this.port2);
  }
}
/** Posta verso un altro interprete: un testo. Le porte che passano restano qui, legate per numero a quelle di là. */
const far = new Map(), bind = (id, port, mail) => {
  far.set(id, port);
  port.onmessage = (e) => mail(JSON.stringify({ i: id, d: e.data }));
  return id;
};
$.letter = (data, o, mail) => JSON.stringify({ d: data, p: (Array.isArray(o) ? o : o?.transfer ?? []).filter((x) => x instanceof MessagePort).map((p) => bind($.uuid(), p, mail)) });
/** Apre una lettera: dati e porte; niente = era per una porta, e l'ha già avuta. */
$.unseal = (text, mail) => {
  const m = JSON.parse(text);
  if (m.i) return far.get(m.i)?.postMessage(m.d);
  const ports = m.p.map((id) => {
    const c = new MessageChannel();
    bind(id, c.port1, mail);
    return c.port2;
  });
  return { data: m.d, ports };
};
const rooms = new Map();
class BroadcastChannel extends EventTarget {
  constructor(name) {
    super();
    read(this, { name: `${name}` });
    if (!rooms.has(this.name)) rooms.set(this.name, new Set());
    rooms.get(this.name).add(this);
  }
  postMessage(data) {
    for (const c of rooms.get(this.name)) if (c !== this) task(message, c, structuredClone(data), { origin: location.origin });
  }
  close() {
    rooms.get(this.name).delete(this);
  }
}
ons(BroadcastChannel.prototype, "message messageerror");
// senza un altro filo, un worker non parte: la pagina riceve l'errore e fa da sola
class Worker extends EventTarget {
  constructor() {
    super();
    task(emit, this, "ErrorEvent", "error", { message: "Worker non disponibili" }, 2);
  }
  postMessage() {}
  terminate() {}
}
ons(Worker.prototype, "message messageerror error");
class SharedWorker extends EventTarget {
  port = new MessageChannel().port1;
  constructor() {
    super();
    task(emit, this, "Event", "error", null, 2);
  }
}
ons(SharedWorker.prototype, "error");
class Notification extends EventTarget {
  static permission = "denied";
  static maxActions = 0;
  static async requestPermission(f) {
    f?.("denied");
    return "denied";
  }
  constructor(title, o) {
    super();
    assign(this, { title, body: "", tag: "", data: null }, o);
    task(emit, this, "Event", "error", null, 0);
  }
  close() {}
}
ons(Notification.prototype, "click show error close");

class DataTransfer {
  dropEffect = "none";
  effectAllowed = "all";
  #v = [];
  #files = [];
  setData(t, v) {
    this.clearData(t);
    this.#v.push([norm(t), `${v}`]);
  }
  getData(t) {
    return this.#v.find((e) => e[0] === norm(t))?.[1] ?? "";
  }
  clearData(t) {
    this.#v = t === undefined ? [] : this.#v.filter((e) => e[0] !== norm(t));
  }
  setDragImage() {}
  get types() {
    return freeze([...this.#v.map((e) => e[0]), ...(this.#files.length ? ["Files"] : [])]);
  }
  get files() {
    $.use(0);
    return $.fileList(this.#files);
  }
  get items() {
    const v = [...this.#v.map(([type, s]) => ({ kind: "string", type, getAsString: (f) => task(f, s), getAsFile: () => null })), ...this.#files.map((f) => ({ kind: "file", type: f.type, getAsFile: () => f, getAsString() {} }))];
    v.add = (a, t) => (typeof a === "string" ? this.setData(t, a) : this.#files.push(a));
    v.clear = () => {
      this.#v = [];
      this.#files = [];
    };
    return v;
  }
}
const norm = (t) => ({ text: "text/plain", url: "text/uri-list" })[`${t}`.toLowerCase()] ?? `${t}`.toLowerCase();

// ── Elementi con una classe della pagina ────────────────────────────────────────────────────────

const names = new Map(), waiting = new Map();
class CustomElementRegistry {
  define(name, C, o) {
    name = `${name}`;
    if (!isCtor(C)) throw new T("Failed to execute 'define' on 'CustomElementRegistry': parameter 2 is not of type 'Function'.");
    if (!/^[a-z][^A-Z\s/>\0]*-[^A-Z\s/>\0]*$/.test(name) || /^(annotation-xml|color-profile|font-face(-src|-uri|-format|-name)?|missing-glyph)$/.test(name)) throw new DOMException(`Failed to execute 'define' on 'CustomElementRegistry': "${name}" is not a valid custom element name`, "SyntaxError");
    if ($.defined(name)) throw new DOMException(`Failed to execute 'define' on 'CustomElementRegistry': the name "${name}" has already been used with this registry`, "NotSupportedError");
    if (names.has(C)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': this constructor has already been used with this registry", "NotSupportedError");
    const p = C.prototype;
    if (p === null || typeof p !== "object") throw new T("Failed to execute 'define' on 'CustomElementRegistry': The prototype is not an object");
    const calls = ["connectedCallback", "disconnectedCallback", "attributeChangedCallback"].map((k) => {
      const f = p[k];
      if (f !== undefined && typeof f !== "function") throw new T(`Failed to execute 'define' on 'CustomElementRegistry': "${k}" is not a function`);
      return f;
    });
    const seen = calls[2] ? C.observedAttributes : undefined;
    names.set(C, name);
    $.define(name, C, calls, seen === undefined || seen === null ? [] : [...seen].map((k) => `${k}`), `${o?.extends ?? name}`);
    waiting.get(name)?.resolve(C);
    waiting.delete(name);
  }
  get(name) {
    return $.defined(`${name}`);
  }
  getName(C) {
    return names.get(C) ?? null;
  }
  async whenDefined(name) {
    const C = $.defined(`${name}`);
    if (C) return C;
    if (!waiting.has(name)) waiting.set(name, P.withResolvers());
    return waiting.get(name).promise;
  }
  upgrade(root) {
    $.upgrade(root);
  }
}
class ElementInternals {
  states = new Set();
  validity = { valid: true };
  validationMessage = "";
  willValidate = true;
  #el;
  constructor(el) {
    this.#el = el;
  }
  get form() {
    return this.#el.closest("form");
  }
  get labels() {
    return [];
  }
  get shadowRoot() {
    return this.#el.shadowRoot;
  }
  setFormValue() {}
  setValidity(v = {}, msg = "") {
    this.validity = { ...v, valid: !keys(v).some((k) => v[k]) };
    this.validationMessage = msg;
  }
  checkValidity() {
    return this.validity.valid || (emit(this.#el, "Event", "invalid", null, 2), false);
  }
  reportValidity() {
    return this.checkValidity();
  }
}

// ── Contenuti di cui la pagina si fida ──────────────────────────────────────────────────────────

const trusted = {};
for (const k of ["HTML", "Script", "ScriptURL"]) {
  trusted[k] = class {
    #s;
    constructor(s) {
      this.#s = `${s}`;
    }
    toString() {
      return this.#s;
    }
    toJSON() {
      return this.#s;
    }
  };
  defineProperty(trusted[k], "name", { value: `Trusted${k}` });
}
const trustedTypes = {
  defaultPolicy: null,
  emptyHTML: new trusted.HTML(""),
  emptyScript: new trusted.Script(""),
  createPolicy(name, rules = {}) {
    const p = { name };
    for (const k of keys(trusted)) p[`create${k}`] = (s, ...a) => new trusted[k](rules[`create${k}`](s, ...a));
    if (name === "default") this.defaultPolicy = p;
    return p;
  },
  isHTML: (v) => v instanceof trusted.HTML,
  isScript: (v) => v instanceof trusted.Script,
  isScriptURL: (v) => v instanceof trusted.ScriptURL,
  getAttributeType: () => null,
  getPropertyType: () => null,
};

// ── Osservatori ─────────────────────────────────────────────────────────────────────────────────

class PerformanceObserver {
  static supportedEntryTypes = freeze(["mark", "measure"]);
  observe() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
}
class ReportingObserver extends PerformanceObserver {}
/** Tratti di tempo di un filmato: qui al più uno. */
class TimeRanges {
  #v;
  constructor(...v) {
    this.#v = v;
  }
  get length() {
    return this.#v.length / 2;
  }
  start(i) {
    return this.#at(i, 0);
  }
  end(i) {
    return this.#at(i, 1);
  }
  #at(i, k) {
    if (!(i < this.length)) throw new DOMException(`Failed to execute '${k ? "end" : "start"}' on 'TimeRanges': The index provided (${i}) is greater than or equal to the maximum bound (${this.length}).`, "IndexSizeError");
    return this.#v[i * 2 + k];
  }
}
class TextTrackList extends EventTarget {
  length = 0;
}
class IntersectionObserverEntry {}
class ResizeObserverEntry {}
const eyes = new Set(), rulers = new Set();
const rect = (x, y, w, h) => ($.use(2), $.rect(x, y, w, h));
class IntersectionObserver {
  #f;
  #v = new Map();
  #out = [];
  #m;
  constructor(f, o = {}) {
    if (typeof f !== "function") throw new T("Failed to construct 'IntersectionObserver': parameter 1 is not of type 'Function'.");
    this.#f = f;
    const m = `${o?.rootMargin ?? "0px"}`.trim().split(/\s+/);
    if (!m.every((x) => /^[-+]?[\d.]+(px|%)$|^0$/.test(x))) throw new DOMException("Failed to construct 'IntersectionObserver': rootMargin must be specified in pixels or percent.", "SyntaxError");
    this.#m = [m[0], m[1] ?? m[0], m[2] ?? m[0], m[3] ?? m[1] ?? m[0]].map((x) => (x.endsWith("%") ? [0, parseFloat(x)] : [parseFloat(x), 0])).flat();
    const t = [o?.threshold ?? 0].flat().map(Number).sort((a, b) => a - b);
    if (t.some((x) => !(x >= 0 && x <= 1))) throw new RangeError("Failed to construct 'IntersectionObserver': Threshold values must be numbers between 0 and 1.");
    read(this, { root: o?.root ?? null, rootMargin: m.join(" "), thresholds: freeze(t.length ? t : [0]) });
  }
  observe(el) {
    if (!this.#v.has(el)) this.#v.set(el, -1);
    eyes.add(this);
    $.wake();
  }
  unobserve(el) {
    this.#v.delete(el);
  }
  disconnect() {
    this.#v.clear();
    this.#out = [];
    eyes.delete(this);
  }
  takeRecords() {
    return this.#out.splice(0);
  }
  /** Guarda dove sono gli elementi: racconta quelli che hanno passato una soglia. */
  _look() {
    for (const [el, old] of this.#v) {
      const [on, x, y, w, h, a, b, c, d, ...r] = $.meet(el, this.root, this.#m), all = w * h, isIntersecting = on === 1, ratio = isIntersecting ? (all ? (c * d) / all : 1) : 0;
      // il numero di soglie passate, più uno se si tocca appena
      const now = isIntersecting ? Math.max(1, this.thresholds.filter((t) => ratio >= t).length) : 0;
      if (now === old) continue;
      this.#v.set(el, now);
      this.#out.push(read(new IntersectionObserverEntry(), { target: el, time: performance.now(), isIntersecting: isIntersecting && ratio >= this.thresholds[0], isVisible: false, intersectionRatio: ratio, boundingClientRect: rect(x, y, w, h), intersectionRect: rect(a, b, c, d), rootBounds: rect(...r) }));
    }
    if (!this.#out.length) return false;
    const f = this.#f;
    f.call(this, this.takeRecords(), this);
    return true;
  }
}
class ResizeObserver {
  #f;
  #v = new Map();
  constructor(f) {
    if (typeof f !== "function") throw new T("Failed to construct 'ResizeObserver': parameter 1 is not of type 'Function'.");
    this.#f = f;
  }
  observe(el, o) {
    this.#v.set(el, [o?.box === "border-box" ? 2 : 0, -1, -1]);
    rulers.add(this);
    $.wake();
  }
  unobserve(el) {
    this.#v.delete(el);
  }
  disconnect() {
    this.#v.clear();
    rulers.delete(this);
  }
  _look() {
    const out = [];
    for (const [el, old] of this.#v) {
      const s = $.measure(el), k = old[0];
      if (s[k] === old[1] && s[k + 1] === old[2]) continue;
      if (old[1] < 0 && !s[k] && !s[k + 1] && !el.isConnected) continue;
      this.#v.set(el, [k, s[k], s[k + 1]]);
      const size = (w, h) => freeze([{ inlineSize: w, blockSize: h }]);
      out.push(read(new ResizeObserverEntry(), { target: el, contentRect: rect(s[4], s[5], s[0], s[1]), contentBoxSize: size(s[0], s[1]), borderBoxSize: size(s[2], s[3]), devicePixelContentBoxSize: size(s[0], s[1]) }));
    }
    if (out.length) this.#f.call(this, out, this);
    return out.length > 0;
  }
}

// ── Fogli di stile come oggetti ─────────────────────────────────────────────────────────────────

const LIST = setPrototypeOf({
  item(i) {
    return this[i] ?? null;
  },
}, Array.prototype);
const list = (v) => setPrototypeOf(v, LIST);
class CSSRule {
  parentRule = null;
  static {
    "STYLE CHARSET IMPORT MEDIA FONT_FACE PAGE KEYFRAMES KEYFRAME".split(" ").forEach((k, i) => {
      defineProperty(this, `${k}_RULE`, { value: i + 1, enumerable: true });
      defineProperty(this.prototype, `${k}_RULE`, { value: i + 1, enumerable: true });
    });
  }
  constructor(sheet, head, body, parent = null) {
    defineProperties(this, { _s: { value: sheet }, _h: { value: head, writable: true }, _b: { value: body, writable: true } });
    this.parentRule = parent;
  }
  get parentStyleSheet() {
    return this._s;
  }
  get type() {
    return 0;
  }
  get cssText() {
    return this._b === null ? `${this._h};` : `${this._h} { ${this._b} }`;
  }
}
/** Le dichiarazioni di una regola: stanno su un elemento che nessuno vede, e tornano nel foglio quando cambiano. */
class CSSDeclRule extends CSSRule {
  #el = null;
  get style() {
    if (!this.#el) {
      const el = (this.#el = document.createElement("i"));
      el.setAttribute("style", this._b);
      this._s && $.watchStyle(el, () => {
        this._b = el.getAttribute("style") ?? "";
        this._s._changed();
      });
    }
    return this.#el.style;
  }
  get cssText() {
    return this._b ? `${this._h} { ${this.#el ? this._b : this.style.cssText} }` : `${this._h} { }`;
  }
}
class CSSStyleRule extends CSSDeclRule {
  get type() {
    return 1;
  }
  get selectorText() {
    return this._h;
  }
  set selectorText(v) {
    this._h = `${v}`;
    this._s._changed();
  }
}
class CSSFontFaceRule extends CSSDeclRule {
  get type() {
    return 5;
  }
}
class CSSKeyframeRule extends CSSDeclRule {
  constructor(sheet, head, ...rest) {
    super(sheet, head.replace(/\bfrom\b/g, "0%").replace(/\bto\b/g, "100%"), ...rest);
  }
  get type() {
    return 8;
  }
  get keyText() {
    return this._h;
  }
}
class CSSImportRule extends CSSRule {
  get type() {
    return 3;
  }
  get href() {
    return /["'(]([^"')]+)/.exec(this._h)?.[1] ?? "";
  }
}
class CSSGroupingRule extends CSSRule {
  #v = null;
  get cssRules() {
    return (this.#v ??= rulesOf(this._s, this._b, this));
  }
  get cssText() {
    return `${this._h} {\n${this.cssRules.map((r) => `  ${r.cssText}`).join("\n")}\n}`;
  }
  insertRule(text, i = 0) {
    this.cssRules.splice(i, 0, ...rulesOf(this._s, `${text}`, this));
    this._s._changed();
    return i;
  }
  deleteRule(i) {
    this.cssRules.splice(i, 1);
    this._s._changed();
  }
}
class CSSConditionRule extends CSSGroupingRule {
  get conditionText() {
    return this._h.replace(/^@[\w-]+\s*/, "");
  }
}
class CSSMediaRule extends CSSConditionRule {
  get type() {
    return 4;
  }
  get media() {
    return new MediaList(this.conditionText);
  }
}
class CSSSupportsRule extends CSSConditionRule {
  get type() {
    return 12;
  }
}
class CSSKeyframesRule extends CSSGroupingRule {
  get type() {
    return 7;
  }
  get name() {
    return this._h.replace(/^@[\w-]+\s*/, "");
  }
  appendRule(text) {
    this.insertRule(text, this.cssRules.length);
  }
  findRule(k) {
    return this.cssRules.find((r) => r.keyText === k) ?? null;
  }
}
const KINDS = { media: CSSMediaRule, supports: CSSSupportsRule, "font-face": CSSFontFaceRule, import: CSSImportRule, keyframes: CSSKeyframesRule, "-webkit-keyframes": CSSKeyframesRule, layer: CSSGroupingRule, container: CSSConditionRule, scope: CSSGroupingRule };
const rulesOf = (sheet, text, parent = null) => {
  const v = $.rules(text), r = [];
  for (let i = 0; i < v.length; i += 2) {
    const at = /^@([\w-]+)/.exec(v[i])?.[1], C = at ? (v[i + 1] === null && at !== "import" ? CSSRule : KINDS[at] ?? CSSRule) : parent instanceof CSSKeyframesRule ? CSSKeyframeRule : CSSStyleRule;
    r.push(new C(sheet, v[i], v[i + 1], parent));
  }
  return list(r);
};
class MediaList {
  constructor(text) {
    this.mediaText = text;
  }
  get length() {
    return this.mediaText.trim() ? this.mediaText.split(",").length : 0;
  }
  item(i) {
    return this.mediaText.split(",")[i]?.trim() ?? null;
  }
  toString() {
    return this.mediaText;
  }
}
const raw = (r) => (r._b === null ? `${r._h};` : r instanceof CSSGroupingRule ? r.cssText : `${r._h}{${r._b}}`);
const sheets = new WeakMap();
class CSSStyleSheet {
  #node;
  #src = "";
  #v = null;
  #off = false;
  constructor(o, node = null) {
    this.#node = node instanceof Element ? node : null;
    if (o?.disabled) this.#off = true;
  }
  static {
    read(this.prototype, { type: "text/css", ownerRule: null, parentStyleSheet: null, title() { return this.#node?.getAttribute("title") || null; }, ownerNode() { return this.#node; }, href() { return this.#node?.href ?? null; }, media() { return new MediaList(this.#node?.getAttribute("media") ?? ""); } });
  }
  get cssRules() {
    const t = this.#node ? $.sheetText(this.#node) ?? "" : this.#src;
    if (t !== this.#src || !this.#v) [this.#src, this.#v] = [t, rulesOf(this, t)];
    return this.#v;
  }
  get rules() {
    return this.cssRules;
  }
  get disabled() {
    return this.#node ? this.#node.disabled : this.#off;
  }
  set disabled(v) {
    if (this.#node) this.#node.disabled = v;
    else {
      this.#off = !!v;
      share();
    }
  }
  /** Il testo per il motore degli stili. */
  get _text() {
    return this.#off ? "" : this.#src;
  }
  #put(t) {
    this.#src = t;
    if (this.#node) $.sheetText(this.#node, t);
    else share();
  }
  /** Una regola è cambiata. */
  _changed() {
    this.#put(this.#v.map(raw).join("\n"));
  }
  // le librerie mettono e tolgono migliaia di regole una alla volta: il testo si ritocca, non si rifà
  insertRule(text, i = 0) {
    const v = this.cssRules, r = rulesOf(this, `${text}`), s = this.#src;
    i >>>= 0;
    if (i > v.length) throw new DOMException(`Failed to execute 'insertRule' on 'CSSStyleSheet': The index provided (${i}) is larger than the maximum index (${v.length}).`, "IndexSizeError");
    if (r.length !== 1) throw new DOMException(`Failed to execute 'insertRule' on 'CSSStyleSheet': Failed to parse the rule '${text}'.`, "SyntaxError");
    v.splice(i, 0, r[0]);
    this.#put(i === v.length - 1 ? `${s}\n${raw(r[0])}` : i ? $.ruled(s, i, raw(r[0])) : `${raw(r[0])}\n${s}`);
    return i;
  }
  deleteRule(i) {
    const v = this.cssRules;
    if (!(i < v.length)) throw new DOMException(`Failed to execute 'deleteRule' on 'CSSStyleSheet': The index provided (${i}) is larger than the maximum index (${v.length - 1}).`, "IndexSizeError");
    v.splice(i, 1);
    this.#put($.ruled(this.#src, +i));
  }
  addRule(sel, body = "", i = this.cssRules.length) {
    this.insertRule(`${sel}{${body}}`, i);
    return -1;
  }
  removeRule(i = 0) {
    this.deleteRule(i);
  }
  replaceSync(text) {
    this.#v = null;
    this.#put(`${text}`);
  }
  async replace(text) {
    this.replaceSync(text);
    return this;
  }
}
const sheetOf = (el) => {
  if ($.sheetText(el) === undefined || !el.isConnected) return null;
  if (!sheets.has(el)) sheets.set(el, new CSSStyleSheet({}, el));
  return sheets.get(el);
};
// i fogli dati al documento valgono dopo tutti gli altri; l'elenco si può anche ritoccare sul posto
const adopted = new Proxy([], {
  set(v, k, x) {
    v[k] = x;
    share();
    return true;
  },
});
const share = () => $.sheetText(null, adopted.map((s) => s._text).join("\n"));

class FontFace {
  status = "unloaded";
  #ready = P.withResolvers();
  constructor(family, src, o = {}) {
    if (typeof src !== "string") {
      src = `url("${$.blobPut("font/ttf", $.view(src))}")`;
      this.load();
    }
    assign(this, { family: `${family}`, style: "normal", weight: "normal", stretch: "normal", unicodeRange: "U+0-10FFFF", featureSettings: "normal", display: "auto" }, o);
    defineProperty(this, "_text", { value: () => `@font-face{font-family:"${this.family.replace(/["']/g, "")}";src:${src};font-style:${this.style};font-weight:${this.weight};font-stretch:${this.stretch};unicode-range:${this.unicodeRange}}` });
  }
  get loaded() {
    return this.#ready.promise;
  }
  load() {
    this.status = "loaded";
    this.#ready.resolve(this);
    return this.loaded;
  }
}
class FontFaceSet extends EventTarget {
  #v = new Set();
  status = "loaded";
  get size() {
    return this.#v.size;
  }
  get ready() {
    return new P((ok) => {
      const look = () => ($.fonting() ? setTimeout(look, 50) : ok(this));
      look();
    });
  }
  add(f) {
    if (!this.#v.has(f)) $.fontFace(f._text());
    this.#v.add(f);
    return this;
  }
  delete(f) {
    return this.#v.delete(f);
  }
  clear() {
    this.#v.clear();
  }
  has(f) {
    return this.#v.has(f);
  }
  check() {
    return true;
  }
  async load() {
    await this.ready;
    return [];
  }
  forEach(f, t) {
    this.#v.forEach(f, t);
  }
  values() {
    return this.#v.values();
  }
  [iter]() {
    return this.#v.values();
  }
}
ons(FontFaceSet.prototype, "loading loadingdone loadingerror");
const fonts = new FontFaceSet();

// ── Elementi fatti con `new` ────────────────────────────────────────────────────────────────────

function Image(w, h) {
  const i = document.createElement("img");
  if (w !== undefined) i.width = w;
  if (h !== undefined) i.height = h;
  return i;
}
function Option(text, value, def, on) {
  const o = document.createElement("option");
  if (text !== undefined) o.textContent = text;
  if (value !== undefined) o.value = value;
  if (def) o.setAttribute("selected", "");
  if (def || on) o.selected = !!on;
  return o;
}
function Audio(src) {
  const a = document.createElement("audio");
  a.preload = "auto";
  if (src !== undefined) a.src = src;
  return a;
}
for (const [F, C] of [[Image, "HTMLImageElement"], [Option, "HTMLOptionElement"], [Audio, "HTMLAudioElement"]]) $.ctor(F, $.face(C));

const CSS = {
  supports: (...a) => $.supports(...a),
  escape: (s) => `${s}`.replace(/\0/g, "\ufffd").replace(/^(-?)(\d)|[\x01-\x1f\x7f]|^-$|[^\w\-\x80-\uffff]/g, (c, dash, digit) => (digit !== undefined ? `${dash}\\${digit.charCodeAt(0).toString(16)} ` : /[\x01-\x1f\x7f]/.test(c) ? `\\${c.charCodeAt(0).toString(16)} ` : `\\${c}`)),
  registerProperty({ name, inherits, initialValue }) {
    $.fontFace(`@property ${name}{syntax:"*";inherits:${!!inherits};${initialValue === undefined ? "" : `initial-value:${initialValue}`}}`);
  },
  highlights: new Map(),
};
for (const u of ["px", "em", "rem", "percent", "vw", "vh", "deg", "s", "ms", "number", "fr"]) CSS[u] = (value) => ({ value, unit: u, toString: () => `${value}${{ percent: "%", number: "" }[u] ?? u}` });

give({
  AbortSignal, AbortController, MediaQueryList, VisualViewport, Screen, ScreenOrientation, Navigator, History, Crypto, Clipboard, ClipboardItem, PermissionStatus, LockManager, PublicKeyCredential, AuthenticatorAttestationResponse, AuthenticatorAssertionResponse, CredentialsContainer,
  MessagePort, MessageChannel, BroadcastChannel, Worker, SharedWorker, Notification, DataTransfer, CustomElementRegistry, ElementInternals, PerformanceObserver, ReportingObserver, IntersectionObserver, IntersectionObserverEntry, ResizeObserver, ResizeObserverEntry,
  CSSRule, CSSStyleRule, CSSFontFaceRule, CSSKeyframeRule, CSSKeyframesRule, CSSImportRule, CSSGroupingRule, CSSConditionRule, CSSMediaRule, CSSSupportsRule, CSSStyleSheet, MediaList, FontFace, FontFaceSet, Image, Option, Audio, TimeRanges, TextTrackList,
  visualViewport, trustedTypes, CSS, screen: new Screen(), navigator: new Navigator(), history: new History(), crypto: new Crypto(), customElements: new CustomElementRegistry(),
});

return {
  matchMedia: (q) => new MediaQueryList(`${q}`),
  ranges: (...v) => new TimeRanges(...v),
  tracks: () => new TextTrackList(),
  post(data, to, transfer) {
    const at = typeof to === "object" ? to?.targetOrigin ?? "/" : `${to ?? "/"}`;
    if (at !== "*" && at !== "/" && !URL.canParse(at)) throw new DOMException(`Failed to execute 'postMessage' on 'Window': Invalid target origin '${at}' in a call to 'postMessage'.`, "SyntaxError");
    if (at !== "*" && at !== "/" && new URL(at).origin !== location.origin) return;
    const m = send(data, transfer ?? (typeof to === "object" ? to : undefined));
    task(message, W, m.data, { origin: location.origin, source: W, ports: m.ports });
  },
  idle(f, o) {
    const from = performance.now();
    return setTimeout(() => f({ didTimeout: false, timeRemaining: () => Math.max(0, 50 - (performance.now() - from)) }), 1);
  },
  internals: function () {
    return new ElementInternals(this);
  },
  fonts: () => fonts,
  sheet: function () {
    return sheetOf(this);
  },
  sheets: () => list([...document.querySelectorAll('style, link[rel~="stylesheet" i]')].map(sheetOf).filter((s) => s)),
  adopted: () => adopted,
  adopt(v) {
    adopted.splice(0, adopted.length, ...v);
  },
  viewTransition(f) {
    const done = P.resolve().then(() => (typeof f === "function" ? f : f?.update)?.());
    return { updateCallbackDone: done, ready: done, finished: done, skipTransition() {}, types: new Set() };
  },
  transfer: () => new DataTransfer(),
  /** La finestra ha cambiato misura. */
  resized() {
    for (const q of [...queries]) q._look();
    emit(visualViewport, "Event", "resize", null, 0);
  },
  /** Dopo ogni impaginazione: vero se qualcuno ha avuto qualcosa da dire. */
  observe() {
    let said = false;
    for (const o of [...rulers]) said = o._look() || said;
    for (const o of [...eyes]) said = o._look() || said;
    return said;
  },
};
})
