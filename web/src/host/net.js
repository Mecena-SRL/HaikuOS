// La rete per gli script: indirizzi con parametri, intestazioni, richieste e risposte, moduli, file, codifiche.
(($) => {
"use strict";
const { give, encode, kind, Promise: P, DOMException, setTimeout, clearTimeout } = $;
const { defineProperty, keys } = Object, iter = Symbol.iterator, T = TypeError, EventTarget = $.face("EventTarget").constructor;
const BUBBLES = 1;

// ── Byte ────────────────────────────────────────────────────────────────────────────────────────

const isBuf = (v) => ["ArrayBuffer", "TypedArray", "DataView"].includes(kind(v));
/** I byte di un buffer, senza copiarli. */
const view = (v) => (v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength));
const concat = (v) => {
  if (v.length === 1) return v[0].slice();
  const r = new Uint8Array(v.reduce((n, b) => n + b.length, 0));
  let at = 0;
  for (const b of v) {
    r.set(b, at);
    at += b.length;
  }
  return r;
};
$.concat = concat;
$.view = (v) => (isBuf(v) ? view(v) : encode(`${v}`));

// ── Elenchi di nomi e valori ────────────────────────────────────────────────────────────────────

/** Le funzioni comuni a chi tiene coppie: `list(o)` dà quelle di adesso. */
const pairs = (C, list) => {
  const walk = (name, f) => function* () {
    for (let i = 0; i < list(this).length; i++) yield f(list(this)[i]);
  };
  const p = C.prototype, m = { entries: walk("entries", (e) => [e[0], e[1]]), keys: walk("keys", (e) => e[0]), values: walk("values", (e) => e[1]) };
  m.forEach = function (f, t) {
    for (let i = 0; i < list(this).length; i++) f.call(t, list(this)[i][1], list(this)[i][0], this);
  };
  for (const k of keys(m)) defineProperty(p, k, { value: m[k], writable: true, configurable: true, enumerable: true });
  defineProperty(p, iter, { value: m.entries, writable: true, configurable: true });
};
const byName = (a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
const readForm = (s) => {
  const v = $.readForm(s), r = [];
  for (let i = 0; i < v.length; i += 2) r.push([v[i], v[i + 1]]);
  return r;
};

let params, refill;
class URLSearchParams {
  #v = [];
  #url = null;
  static {
    params = (url) => {
      const p = new URLSearchParams(url.search);
      p.#url = url;
      return p;
    };
    refill = (p, q) => {
      p.#v = readForm(q);
    };
    pairs(this, (o) => o.#v);
  }
  constructor(init = "") {
    if (init === null || typeof init !== "object") this.#v = readForm(`${init}`.replace(/^\?/, ""));
    else if (init[iter]) {
      for (const p of init) {
        const q = [...p];
        if (q.length !== 2) throw new T("Failed to construct 'URLSearchParams': Sequence initializer must only contain pair elements");
        this.#v.push([`${q[0]}`, `${q[1]}`]);
      }
    } else for (const k of keys(init)) this.#v.push([k, `${init[k]}`]);
  }
  #save() {
    if (this.#url) $.setQuery(this.#url, this.toString());
  }
  get size() {
    return this.#v.length;
  }
  append(k, v) {
    this.#v.push([`${k}`, `${v}`]);
    this.#save();
  }
  delete(k, v) {
    k = `${k}`;
    if (v !== undefined) v = `${v}`;
    this.#v = this.#v.filter((e) => e[0] !== k || (v !== undefined && e[1] !== v));
    this.#save();
  }
  get(k) {
    k = `${k}`;
    return this.#v.find((e) => e[0] === k)?.[1] ?? null;
  }
  getAll(k) {
    k = `${k}`;
    return this.#v.filter((e) => e[0] === k).map((e) => e[1]);
  }
  has(k, v) {
    k = `${k}`;
    if (v !== undefined) v = `${v}`;
    return this.#v.some((e) => e[0] === k && (v === undefined || e[1] === v));
  }
  set(k, v) {
    put(this.#v, `${k}`, `${v}`);
    this.#save();
  }
  sort() {
    this.#v.sort(byName);
    this.#save();
  }
  toString() {
    return $.writeForm(this.#v.flat());
  }
}
/** Un valore solo per quel nome, al posto del primo. */
const put = (v, k, x) => {
  const i = v.findIndex((e) => e[0] === k);
  if (i < 0) return v.push([k, x]);
  v[i][1] = x;
  for (let j = v.length - 1; j > i; j--) if (v[j][0] === k) v.splice(j, 1);
};

const headName = (k) => {
  if (!/^[!#$%&'*+\-.^_`|~\w]+$/.test(k)) throw new T(`Failed to execute 'append' on 'Headers': Invalid name`);
  return `${k}`.toLowerCase();
};
const headValue = (v) => {
  v = `${v}`.replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, "");
  if (/[\0\r\n]/.test(v)) throw new T(`Failed to execute 'append' on 'Headers': Invalid value`);
  return v;
};
class Headers {
  #v = [];
  static {
    pairs(this, (h) => h.#all());
  }
  constructor(init) {
    if (init === undefined || init === null) return;
    if (init[iter]) for (const [k, v] of init) this.append(k, v);
    else for (const k of keys(init)) this.append(k, init[k]);
  }
  /** Nomi in ordine; chi compare più volte ha i valori uniti, tranne `set-cookie`. */
  #all() {
    const r = [];
    for (const [k, v] of this.#v) {
      const old = k === "set-cookie" ? null : r.find((e) => e[0] === k);
      if (old) old[1] += `, ${v}`;
      else r.push([k, v]);
    }
    return r.sort(byName);
  }
  append(k, v) {
    this.#v.push([headName(k), headValue(v)]);
  }
  delete(k) {
    k = headName(k);
    this.#v = this.#v.filter((e) => e[0] !== k);
  }
  get(k) {
    k = headName(k);
    const v = this.#v.filter((e) => e[0] === k);
    return v.length ? v.map((e) => e[1]).join(", ") : null;
  }
  getSetCookie() {
    return this.#v.filter((e) => e[0] === "set-cookie").map((e) => e[1]);
  }
  has(k) {
    k = headName(k);
    return this.#v.some((e) => e[0] === k);
  }
  set(k, v) {
    put(this.#v, headName(k), headValue(v));
  }
}
const flat = (h) => [...h].flat();

// ── File ────────────────────────────────────────────────────────────────────────────────────────

let raw;
class Blob {
  #b;
  #type;
  static {
    raw = (b) => b.#b;
  }
  constructor(parts = [], o = {}) {
    if (parts === null || typeof parts !== "object" || !parts[iter]) throw new T("Failed to construct 'Blob': The provided value cannot be converted to a sequence.");
    this.#b = concat([...parts].map((p) => (p instanceof Blob ? p.#b : isBuf(p) ? view(p) : encode(`${p}`))));
    const t = `${o?.type ?? ""}`;
    this.#type = /[^ -~]/.test(t) ? "" : t.toLowerCase();
  }
  get size() {
    return this.#b.length;
  }
  get type() {
    return this.#type;
  }
  slice(a = 0, b = this.size, type = "") {
    return new Blob([this.#b.subarray(a, b)], { type });
  }
  async arrayBuffer() {
    return this.#b.slice().buffer;
  }
  async bytes() {
    return this.#b.slice();
  }
  async text() {
    return $.decode(this.#b);
  }
  stream() {
    $.use(4);
    return $.streamOf(this.#b);
  }
}
class File extends Blob {
  #name;
  #time;
  constructor(parts, name, o = {}) {
    if (arguments.length < 2) throw new T(`Failed to construct 'File': 2 arguments required, but only ${arguments.length} present.`);
    super(parts, o);
    this.#name = `${name}`;
    this.#time = o?.lastModified ?? Date.now();
  }
  get name() {
    return this.#name;
  }
  get lastModified() {
    return this.#time;
  }
  get webkitRelativePath() {
    return "";
  }
}
class FileList {
  item(i) {
    return this[i] ?? null;
  }
}
defineProperty(FileList.prototype, iter, { value: Array.prototype[iter], writable: true, configurable: true });
$.fileList = (v) => {
  const r = new FileList();
  v.forEach((f, i) => defineProperty(r, i, { value: f, enumerable: true, configurable: true }));
  defineProperty(r, "length", { value: v.length, configurable: true });
  return r;
};
const seen = new WeakMap();
/** I file scelti in un campo: lo stesso elenco finché non cambiano. */
const filesOf = (el) => {
  const id = $.chosen(el, true).join("/"), old = seen.get(el);
  if (old?.id === id) return old.list;
  const v = $.chosen(el), r = [];
  for (let i = 0; i < v.length; i += 3) r.push(new File([v[i + 2]], v[i], { type: v[i + 1] }));
  const list = $.fileList(r);
  seen.set(el, { id, list });
  return list;
};

class FileReader extends EventTarget {
  static EMPTY = 0;
  static LOADING = 1;
  static DONE = 2;
  readyState = 0;
  result = null;
  error = null;
  #job = 0;
  #read(b, f) {
    if (!(b instanceof Blob)) throw new T("Failed to execute 'readAsText' on 'FileReader': parameter 1 is not of type 'Blob'.");
    if (this.readyState === 1) throw new DOMException("The object is already busy reading Blobs.", "InvalidStateError");
    this.readyState = 1;
    this.result = null;
    this.#job = setTimeout(() => {
      const n = b.size, tell = (t, loaded = n) => $.emit(this, "ProgressEvent", t, { lengthComputable: true, loaded, total: n }, 0);
      tell("loadstart", 0);
      tell("progress");
      this.readyState = 2;
      this.result = f(raw(b));
      tell("load");
      tell("loadend");
    }, 0);
  }
  readAsText(b, set = "utf-8") {
    this.#read(b, (v) => $.decode(v, `${set}`));
  }
  readAsArrayBuffer(b) {
    this.#read(b, (v) => v.slice().buffer);
  }
  readAsDataURL(b) {
    this.#read(b, (v) => `data:${b.type || "application/octet-stream"};base64,${v.toBase64()}`);
  }
  readAsBinaryString(b) {
    this.#read(b, (v) => $.decode(v, "x-user-defined-bytes"));
  }
  abort() {
    if (this.readyState !== 1) return;
    clearTimeout(this.#job);
    this.readyState = 2;
    this.result = null;
    $.emit(this, "ProgressEvent", "abort", null, 0);
    $.emit(this, "ProgressEvent", "loadend", null, 0);
  }
}
$.ons(FileReader.prototype, "loadstart progress load abort error loadend");

// ── Campi di un modulo ──────────────────────────────────────────────────────────────────────────

const item = (v, name) => (v instanceof Blob ? (v instanceof File && name === undefined ? v : new File([v], name ?? v.name ?? "blob", { type: v.type })) : `${v}`);
class FormData {
  #v = [];
  static {
    pairs(this, (o) => o.#v);
  }
  constructor(form, by) {
    if (form === undefined || form === null) return;
    const v = $.entries(form, by ?? null);
    for (let i = 0; i < v.length; i += 3) {
      const files = v[i + 2] && [...filesOf(v[i + 2])];
      if (!files) this.#v.push([v[i], v[i + 1]]);
      else if (!files.length) this.#v.push([v[i], new File([], "", { type: "application/octet-stream" })]);
      else for (const f of files) this.#v.push([v[i], f]);
    }
    $.emit(form, "FormDataEvent", "formdata", { formData: this }, BUBBLES);
  }
  append(k, v, name) {
    this.#v.push([`${k}`, item(v, name)]);
  }
  delete(k) {
    k = `${k}`;
    this.#v = this.#v.filter((e) => e[0] !== k);
  }
  get(k) {
    k = `${k}`;
    return this.#v.find((e) => e[0] === k)?.[1] ?? null;
  }
  getAll(k) {
    k = `${k}`;
    return this.#v.filter((e) => e[0] === k).map((e) => e[1]);
  }
  has(k) {
    k = `${k}`;
    return this.#v.some((e) => e[0] === k);
  }
  set(k, v, name) {
    put(this.#v, `${k}`, item(v, name));
  }
}
const multipart = (form) => {
  const line = `----HaikuOSconfine${$.uuid().slice(0, 8)}`, out = [], esc = (s) => s.replace(/\r?\n|\r/g, "%0D%0A").replaceAll('"', "%22");
  for (const [k, v] of form) {
    const file = v instanceof Blob;
    out.push(encode(`--${line}\r\nContent-Disposition: form-data; name="${esc(k)}"${file ? `; filename="${esc(v.name)}"\r\nContent-Type: ${v.type || "application/octet-stream"}` : ""}\r\n\r\n`));
    out.push(file ? raw(v) : encode(v.replace(/\r?\n|\r/g, "\r\n")), encode("\r\n"));
  }
  out.push(encode(`--${line}--\r\n`));
  return [concat(out), `multipart/form-data; boundary=${line}`];
};
/** Un corpo a pezzi (`multipart/form-data`) torna un `FormData`; si lavora su un testo dove ogni carattere è un byte. */
const readMultipart = (b, type) => {
  const line = /boundary="?([^";]+)/.exec(type)?.[1], f = new FormData();
  const s = $.decode(b, "x-user-defined-bytes"), bytes = (t) => Uint8Array.from(t, (c) => c.charCodeAt(0));
  for (const p of s.split(`--${line}`).slice(1, -1)) {
    const i = p.indexOf("\r\n\r\n"), head = $.decode(bytes(p.slice(0, i))), body = bytes(p.slice(i + 4, -2));
    const name = /name="([^"]*)"/.exec(head)?.[1], file = /filename="([^"]*)"/.exec(head)?.[1];
    if (name === undefined) continue;
    f.append(name, file === undefined ? $.decode(body) : new File([body], file, { type: /content-type:\s*([^\r\n]+)/i.exec(head)?.[1] ?? "" }));
  }
  return f;
};

// ── Richieste e risposte ────────────────────────────────────────────────────────────────────────

/** Un corpo come byte (o flusso) e tipo. */
const pack = (b) => {
  if (b === null || b === undefined) return [null, null];
  if (b instanceof URLSearchParams) return [encode(`${b}`), "application/x-www-form-urlencoded;charset=UTF-8"];
  if (b instanceof Blob) return [raw(b), b.type || null];
  if (b instanceof FormData) return multipart(b);
  if (isBuf(b)) return [view(b).slice(), null];
  if ($.ReadableStream && b instanceof $.ReadableStream) return [b, null];
  if (kind(b) === "Node") return [encode($.html(b)), "text/html;charset=UTF-8"];
  return [encode(`${b}`), "text/plain;charset=UTF-8"];
};
class Body {
  #b;
  #stream = null;
  #used = false;
  constructor(b) {
    if (b instanceof Uint8Array || b === null) this.#b = b;
    else this.#stream = b;
  }
  get body() {
    if (this.#b === null) return null;
    $.use(4);
    return (this.#stream ??= $.streamOf(this.#b));
  }
  get bodyUsed() {
    return this.#used || $.disturbed?.(this.#stream) === true;
  }
  /** I byte, una volta sola. */
  async #take() {
    if (this.bodyUsed || this.#stream?.locked) throw new T("body stream already read");
    if (this.#b === null) return new Uint8Array(0);
    this.#used = true;
    return this.#stream && this.#b === undefined ? $.drain(this.#stream) : this.#b;
  }
  /** Il corpo per una copia (`clone`). */
  _twin() {
    if (this.bodyUsed) throw new T("Response body is already used");
    if (this.#b !== undefined) return this.#b;
    const [a, b] = this.#stream.tee();
    this.#stream = a;
    return b;
  }
  async arrayBuffer() {
    return (await this.#take()).slice().buffer;
  }
  async bytes() {
    return (await this.#take()).slice();
  }
  async text() {
    return $.decode(await this.#take());
  }
  async json() {
    return JSON.parse($.decode(await this.#take()));
  }
  async blob() {
    return new Blob([await this.#take()], { type: this.headers.get("content-type") ?? "" });
  }
  async formData() {
    const t = this.headers.get("content-type") ?? "", b = await this.#take();
    if (t.startsWith("multipart/")) return readMultipart(b, t);
    if (!t.startsWith("application/x-www-form-urlencoded")) throw new T("Failed to fetch");
    const f = new FormData();
    for (const [k, v] of readForm($.decode(b))) f.append(k, v);
    return f;
  }
}
class Request extends Body {
  #r;
  #signal;
  constructor(input, o = {}) {
    o ??= {};
    const old = input instanceof Request ? input : null, url = old ? old.url : $.resolve(`${input}`);
    if (url === undefined) throw new T(`Failed to execute 'fetch' on 'Window': Failed to parse URL from ${input}`);
    let m = `${o.method ?? old?.method ?? "GET"}`;
    if (/^(get|head|post|put|delete|options)$/i.test(m)) m = m.toUpperCase();
    const headers = new Headers(o.headers ?? old?.headers), none = m === "GET" || m === "HEAD";
    if (none && o.body !== undefined && o.body !== null) throw new T("Failed to construct 'Request': Request with GET/HEAD method cannot have body.");
    const [b, type] = o.body !== undefined ? pack(o.body) : [none || !old ? null : old._twin(), null];
    if (type && !headers.has("content-type")) headers.set("content-type", type);
    super(b);
    this.#r = { url, method: m, headers, mode: o.mode ?? old?.mode ?? "cors", credentials: o.credentials ?? old?.credentials ?? "same-origin", cache: o.cache ?? old?.cache ?? "default", redirect: o.redirect ?? old?.redirect ?? "follow", referrer: o.referrer ?? old?.referrer ?? "about:client", referrerPolicy: o.referrerPolicy ?? "", integrity: o.integrity ?? "", keepalive: !!o.keepalive, destination: "", ...o._net };
    this.#signal = o.signal !== undefined ? o.signal : old?.signal;
  }
  static {
    for (const k of ["url", "method", "headers", "mode", "credentials", "cache", "redirect", "referrer", "referrerPolicy", "integrity", "keepalive", "destination"]) {
      defineProperty(this.prototype, k, { get() { return this.#r[k]; }, enumerable: true, configurable: true });
    }
  }
  get signal() {
    return (this.#signal ??= new AbortController().signal);
  }
  clone() {
    return new Request(this);
  }
}
let real;
class Response extends Body {
  #r;
  constructor(body = null, o = {}) {
    const [b, type] = pack(body), headers = new Headers(o?.headers), status = o?.status ?? 200;
    if (!(status >= 200 && status <= 599) && !o?._net) throw new RangeError(`Failed to construct 'Response': The status provided (${status}) is outside the range [200, 599].`);
    if (type && !headers.has("content-type")) headers.set("content-type", type);
    super(b);
    this.#r = { status: +status, statusText: `${o?.statusText ?? ""}`, headers, url: "", type: "default", redirected: false, ...o?._net };
  }
  static {
    real = (r) => r.#r.real;
    for (const k of ["status", "statusText", "headers", "url", "type", "redirected"]) {
      defineProperty(this.prototype, k, { get() { return this.#r[k]; }, enumerable: true, configurable: true });
    }
  }
  get ok() {
    return this.#r.status >= 200 && this.#r.status < 300;
  }
  clone() {
    const { status, statusText, headers, url, type, redirected, real } = this.#r;
    return new Response(this._twin(), { status: 200, statusText, headers, _net: { status, url, type, redirected, real } });
  }
  static error() {
    return new Response(null, { _net: { status: 0, type: "error" } });
  }
  static json(v, o = {}) {
    const headers = new Headers(o.headers);
    if (!headers.has("content-type")) headers.set("content-type", "application/json");
    return new Response(JSON.stringify(v), { ...o, headers });
  }
  static redirect(url, status = 302) {
    return new Response(null, { status, headers: { location: $.resolve(`${url}`) } });
  }
}
/** Una risposta arrivata dalla rete o da un archivio. */
$.answer = (status, statusText, url, h, b, more = {}) => {
  const headers = new Headers();
  for (let i = 0; i < h.length; i += 2) headers.append(h[i], h[i + 1].replace(/[\0\r\n]/g, " "));
  return new Response(b, { statusText, headers, _net: { status, url, type: "basic", ...more } });
};
/** Una risposta di un altro sito che non ha dato il permesso: la pagina può mostrarla o salvarla, non leggerla. */
$.sealed = (v) => new Response(null, { _net: { status: 0, type: "opaque", real: v } });
/** Codice, motivo, indirizzo, intestazioni, byte veri, rimandi e tipo, per chi la salva o la passa. */
$.whole = async (r) => [...(real(r) ?? [r.status, r.statusText, r.url, flat(r.headers), await r.bytes()]), r.redirected, r.type === "default" ? "" : r.type];

const fetch = async (input, init) => {
  const r = new Request(input, init), signal = init?.signal ?? (input instanceof Request ? input.signal : null);
  if (signal?.aborted) throw signal.reason;
  const body = r.method === "GET" || r.method === "HEAD" ? null : await r.bytes(), cors = r.mode !== "no-cors", other = $.originOf(r.url) !== location.origin;
  if (other && r.mode === "same-origin") throw new T("Failed to fetch");
  const h = flat(r.headers);
  if (/^(no-store|no-cache|reload)$/.test(r.cache)) h.push("x-hk-fresh", r.cache);
  return new P((ok, no) => {
    const stop = () => {
      $.abort(id);
      no(signal.reason);
    };
    const id = $.send(r.method, r.url, h, body, cors, r.credentials === "include", (why, status, text, url, headers, bytes, moved, kind) => {
      signal?.removeEventListener("abort", stop);
      if (why !== null) return no(new T("Failed to fetch"));
      if (kind ? kind === "opaque" : other && !cors) return ok($.sealed([status, text, url, headers, bytes]));
      if (moved && r.redirect === "error") return no(new T("Failed to fetch"));
      if (moved && r.redirect === "manual") return ok(new Response(null, { _net: { status: 0, type: "opaqueredirect", url: r.url } }));
      ok($.answer(status, text, url, headers, [101, 204, 205, 304].includes(status) ? null : bytes, { type: kind || (other ? "cors" : "basic"), redirected: moved }));
    }, r.keepalive);
    signal?.addEventListener("abort", stop);
  });
};

class XMLHttpRequestEventTarget extends EventTarget {}
$.ons(XMLHttpRequestEventTarget.prototype, "loadstart progress abort error load timeout loadend");
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  #q = null;
  #r = null;
  #id = 0;
  #state = 0;
  #sent = false;
  #type = "";
  #mime = null;
  #made;
  #late = 0;
  timeout = 0;
  withCredentials = false;
  upload = new XMLHttpRequestUpload();
  static {
    ["UNSENT", "OPENED", "HEADERS_RECEIVED", "LOADING", "DONE"].forEach((k, value) => {
      defineProperty(this, k, { value, enumerable: true });
      defineProperty(this.prototype, k, { value, enumerable: true });
    });
  }
  get readyState() {
    return this.#state;
  }
  get status() {
    return this.#r?.status ?? 0;
  }
  get statusText() {
    return this.#r?.text ?? "";
  }
  get responseURL() {
    return this.#r?.url.split("#")[0] ?? "";
  }
  get responseType() {
    return this.#type;
  }
  set responseType(t) {
    this.#type = `${t}`;
  }
  get #text() {
    const set = /charset=["']?([^;"' ]+)/i.exec(this.#mime ?? this.getResponseHeader("content-type") ?? "")?.[1];
    return $.decode(this.#r.body, set ?? "utf-8");
  }
  get responseText() {
    if (this.#type !== "" && this.#type !== "text") throw new DOMException(`Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text' (was '${this.#type}').`, "InvalidStateError");
    return this.#r ? (this.#made ??= this.#text) : "";
  }
  get response() {
    if (this.#type === "" || this.#type === "text") return this.responseText;
    if (this.#state !== 4 || !this.#r) return null;
    if (this.#made !== undefined) return this.#made;
    let r = null;
    if (this.#type === "arraybuffer") r = this.#r.body.slice().buffer;
    else if (this.#type === "blob") r = new Blob([this.#r.body], { type: this.#mime ?? this.getResponseHeader("content-type") ?? "" });
    else if (this.#type === "document") r = $.parse(this.#text);
    else {
      try {
        r = JSON.parse(this.#text);
      } catch {}
    }
    return (this.#made = r);
  }
  get responseXML() {
    return this.#type === "document" ? this.response : this.#state === 4 && this.#r && /xml|html/.test(this.getResponseHeader("content-type")) ? $.parse(this.#text) : null;
  }
  #to(n) {
    this.#state = n;
    $.emit(this, "Event", "readystatechange", null, 0);
  }
  open(method, url, wait = true) {
    const u = $.resolve(`${url}`);
    if (u === undefined) throw new DOMException("Failed to execute 'open' on 'XMLHttpRequest': Invalid URL", "SyntaxError");
    if (this.#id) $.abort(this.#id);
    this.#q = { method: `${method}`.toUpperCase(), url: u, h: new Headers(), wait };
    this.#r = null;
    this.#made = undefined;
    this.#sent = false;
    if (this.#state !== 1) this.#to(1);
  }
  setRequestHeader(k, v) {
    if (this.#state !== 1 || this.#sent) throw new DOMException("Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED.", "InvalidStateError");
    this.#q.h.append(k, v);
  }
  overrideMimeType(m) {
    this.#mime = `${m}`;
  }
  getResponseHeader(k) {
    const v = this.#r?.h.filter((_, i, h) => i % 2 && h[i - 1].toLowerCase() === `${k}`.toLowerCase());
    return v?.length ? v.join(", ") : null;
  }
  getAllResponseHeaders() {
    let s = "";
    for (let i = 0; i < (this.#r?.h.length ?? 0); i += 2) s += `${this.#r.h[i].toLowerCase()}: ${this.#r.h[i + 1]}\r\n`;
    return s;
  }
  send(b = null) {
    if (this.#state !== 1 || this.#sent) throw new DOMException("Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.", "InvalidStateError");
    const q = this.#q;
    if (!q.wait) throw new DOMException(`Failed to execute 'send' on 'XMLHttpRequest': Failed to load '${q.url}'.`, "NetworkError");
    const [body, type] = q.method === "GET" || q.method === "HEAD" ? [null, null] : pack(b);
    if (type && !q.h.has("content-type")) q.h.set("content-type", type);
    this.#sent = true;
    const up = body?.length ?? 0;
    this.#tell("loadstart", 0, 0);
    if (up) this.#tell("loadstart", 0, up, this.upload);
    this.#id = $.send(q.method, q.url, flat(q.h), body, true, this.withCredentials, (why, status, text, url, h, bytes) => {
      if (why !== null) return this.#fail("error");
      if (up) for (const t of ["progress", "load", "loadend"]) this.#tell(t, up, up, this.upload);
      this.#id = 0;
      clearTimeout(this.#late);
      this.#r = { status, text, url, h, body: bytes };
      this.#to(2);
      this.#to(3);
      this.#tell("progress", bytes.length, bytes.length);
      this.#to(4);
      this.#tell("load", bytes.length, bytes.length);
      this.#tell("loadend", bytes.length, bytes.length);
    });
    if (this.timeout > 0) this.#late = setTimeout(() => this.#fail("timeout"), this.timeout);
  }
  #tell(type, loaded, total, to = this) {
    $.emit(to, "ProgressEvent", type, { lengthComputable: total > 0, loaded, total }, 0);
  }
  #fail(type) {
    if (this.#id) $.abort(this.#id);
    clearTimeout(this.#late);
    this.#id = 0;
    this.#r = null;
    this.#sent = false;
    this.#to(4);
    this.#tell(type, 0, 0, this.upload);
    this.#tell(type, 0, 0);
    this.#tell("loadend", 0, 0);
  }
  abort() {
    if (this.#sent && this.#state < 4) this.#fail("abort");
    this.#state = 0;
  }
}
$.ons(XMLHttpRequest.prototype, "readystatechange");

// ── Testo e byte ────────────────────────────────────────────────────────────────────────────────

class TextEncoder {
  get encoding() {
    return "utf-8";
  }
  encode(s = "") {
    return encode(`${s}`);
  }
  encodeInto(s, to) {
    let read = 0, written = 0;
    for (const c of `${s}`) {
      const b = encode(c);
      if (written + b.length > to.length) break;
      to.set(b, written);
      written += b.length;
      read += c.length;
    }
    return { read, written };
  }
}
class TextDecoder {
  #left = null;
  constructor(label = "utf-8", o = {}) {
    const encoding = $.charset(`${label}`);
    if (!encoding) throw new RangeError(`Failed to construct 'TextDecoder': The encoding label provided ('${label}') is invalid.`);
    for (const [k, value] of [["encoding", encoding], ["fatal", !!o?.fatal], ["ignoreBOM", !!o?.ignoreBOM]]) defineProperty(this, k, { value, enumerable: true });
  }
  decode(b, o) {
    let v = b === undefined ? new Uint8Array(0) : view(b);
    if (this.#left) v = concat([this.#left, v]);
    this.#left = null;
    if (o?.stream) {
      // un carattere a metà aspetta il pezzo che lo finisce
      let i = v.length - 1;
      while (i > v.length - 4 && (v[i] & 0xc0) === 0x80) i--;
      const size = v[i] >= 0xf0 ? 4 : v[i] >= 0xe0 ? 3 : v[i] >= 0xc0 ? 2 : 1;
      if (i >= 0 && v.length - i < size) {
        this.#left = v.slice(i);
        v = v.subarray(0, i);
      }
    }
    const bom = v[0] === 0xef && v[1] === 0xbb && v[2] === 0xbf, s = $.decode(bom ? v.subarray(3) : v, this.encoding);
    if (this.fatal && this.encoding === "utf-8" && s.includes("\ufffd") && encode(s).length !== v.length - (bom ? 3 : 0)) throw new T("Failed to execute 'decode' on 'TextDecoder': The encoded data was not valid.");
    return bom && this.ignoreBOM ? `\ufeff${s}` : s;
  }
}

// ── Collegamenti sempre aperti: per ora la connessione cade subito ──────────────────────────────

const later = (o, f) => setTimeout(f, 0, o);
class WebSocket extends EventTarget {
  readyState = 0;
  bufferedAmount = 0;
  extensions = "";
  protocol = "";
  binaryType = "blob";
  constructor(url) {
    super();
    const u = $.resolve(`${url}`);
    if (!/^(ws|http)s?:/.test(u ?? "")) throw new DOMException(`Failed to construct 'WebSocket': The URL '${url}' is invalid.`, "SyntaxError");
    this.url = u.replace(/^http/, "ws");
    later(this, () => {
      this.readyState = 3;
      $.emit(this, "Event", "error", null, 0);
      $.emit(this, "CloseEvent", "close", { code: 1006, reason: "", wasClean: false }, 0);
    });
  }
  send() {
    if (this.readyState === 0) throw new DOMException("Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.", "InvalidStateError");
  }
  close() {
    if (this.readyState < 2) this.readyState = 2;
  }
}
class EventSource extends EventTarget {
  readyState = 0;
  constructor(url, o) {
    super();
    this.url = $.resolve(`${url}`);
    this.withCredentials = !!o?.withCredentials;
    later(this, () => {
      this.readyState = 2;
      $.emit(this, "Event", "error", null, 0);
    });
  }
  close() {
    this.readyState = 2;
  }
}
for (const [C, names, on] of [[WebSocket, "CONNECTING OPEN CLOSING CLOSED", "open message error close"], [EventSource, "CONNECTING OPEN CLOSED", "open message error"]]) {
  names.split(" ").forEach((k, value) => {
    defineProperty(C, k, { value, enumerable: true });
    defineProperty(C.prototype, k, { value, enumerable: true });
  });
  $.ons(C.prototype, on);
}

give({ URLSearchParams, Headers, Request, Response, FormData, Blob, File, FileList, FileReader, XMLHttpRequest, XMLHttpRequestUpload, XMLHttpRequestEventTarget, TextEncoder, TextDecoder, WebSocket, EventSource });

return {
  fetch,
  refill: function (q) {
    refill(this, q);
  },
  params: function () {
    return params(this);
  },
  files: function () {
    return filesOf(this);
  },
  // com'è fatto un file, per chi lo copia (`js/clone.rs`)
  "<Blob": (b) => [raw(b), b.type],
  ">Blob": (b, type) => new Blob([b], { type }),
  "<File": (f) => [raw(f), f.name, f.type, f.lastModified],
  ">File": (b, name, type, lastModified) => new File([b], name, { type, lastModified }),
  "<FileList": (v) => [...v],
  ">FileList": (...v) => $.fileList(v),
  blobUrl(b) {
    if (!(b instanceof Blob)) throw new T("Failed to execute 'createObjectURL' on 'URL': Overload resolution failed.");
    return $.blobPut(b.type, raw(b));
  },
};
})
