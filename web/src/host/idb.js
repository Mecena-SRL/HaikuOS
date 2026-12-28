// IndexedDB: basi di dati a oggetti, con indici e transazioni. Qui le classi e l'ordine in cui le cose succedono; le chiavi,
// i dati e chi aspetta chi (anche fra due schede) sono in `idb.rs` e `common.rs`.
(($) => {
"use strict";
const { give, ons, task, DOMException } = ($.use(1), $);
const { defineProperty, freeze } = Object, T = TypeError, EventTarget = $.face("EventTarget").constructor;
const BUBBLES = 1, CANCEL = 2, NEW = {}, MORE = {}, CHANGE = "IDBVersionChangeEvent";
/** Nelle note di `common.rs`: quel numero non c'è più. */
const GONE = -2;
/** Le parti di un magazzino nell'archivio: le voci, e da qui in su gli indici. Quante voci per volta. */
const RECORDS = 1, INDEXES = 2, SLICE = 100;
/** Che cosa si legge di una voce. */
const KEY = 1, PRIMARY = 2, VALUE = 4, RAW = 8;

const fail = (name, text) => {
  throw new DOMException(text, name);
};
const at = (f, C) => `Failed to execute '${f}' on '${C}': `;
/** Le classi nascono solo da qui. */
const own = (k, C) => {
  if (k !== NEW) throw new T(`Failed to construct '${C.name}': Illegal constructor`);
};
/** Gli argomenti obbligatori. */
const need = (w, a, n) => {
  if (a.length < n) throw new T(`${w}${n} argument${n > 1 ? "s" : ""} required, but only ${a.length} present.`);
};

class DOMStringList {
  #v;
  constructor(k, v) {
    own(k, new.target);
    this.#v = [...v].sort();
    this.#v.forEach((s, i) => defineProperty(this, i, { value: s, enumerable: true, configurable: true }));
  }
  get length() {
    return this.#v.length;
  }
  item(i) {
    return this.#v[i] ?? null;
  }
  contains(s) {
    return this.#v.includes(`${s}`);
  }
}
defineProperty(DOMStringList.prototype, Symbol.iterator, { value: [].values, writable: true, configurable: true });
const names = (v) => new DOMStringList(NEW, v);

// ── Chiavi e intervalli ─────────────────────────────────────────────────────────────────────────

const key = (w, v) => $.idbKey(v) ?? fail("DataError", `${w}The parameter is not a valid key.`);
let bounds, span;
class IDBKeyRange {
  #lo;
  #hi;
  constructor(k, lo, hi, lowerOpen, upperOpen) {
    own(k, new.target);
    [this.#lo, this.#hi] = [lo, hi];
    const get = (k, v) => defineProperty(this, k, { value: v, configurable: true });
    get("lower", lo && $.idbVal(lo));
    get("upper", hi && $.idbVal(hi));
    get("lowerOpen", !!lowerOpen);
    get("upperOpen", !!upperOpen);
  }
  static {
    bounds = (r) => [r.#lo, r.#hi, r.lowerOpen, r.upperOpen];
    /** Una chiave o un intervallo; niente = tutto, se si può. */
    span = (w, q, must) => {
      if (q instanceof IDBKeyRange) return bounds(q);
      if (q === undefined || q === null) return must ? fail("DataError", `${w}No key or key range specified.`) : [];
      const k = key(w, q);
      return [k, k];
    };
  }
  includes(v) {
    const k = key(at("includes", "IDBKeyRange"), v), lo = this.#lo ? $.idbCmp(this.#lo, k) : -1, hi = this.#hi ? $.idbCmp(k, this.#hi) : -1;
    return (lo < 0 || (lo === 0 && !this.lowerOpen)) && (hi < 0 || (hi === 0 && !this.upperOpen));
  }
  static only(v) {
    const k = key(at("only", "IDBKeyRange"), v);
    return new IDBKeyRange(NEW, k, k);
  }
  static lowerBound(v, open) {
    return new IDBKeyRange(NEW, key(at("lowerBound", "IDBKeyRange"), v), undefined, open, true);
  }
  static upperBound(v, open) {
    return new IDBKeyRange(NEW, undefined, key(at("upperBound", "IDBKeyRange"), v), true, open);
  }
  static bound(a, b, aOpen, bOpen) {
    const w = at("bound", "IDBKeyRange"), lo = key(w, a), hi = key(w, b), c = $.idbCmp(lo, hi);
    if (c > 0) fail("DataError", `${w}The lower key is greater than the upper key.`);
    if (c === 0 && (aOpen || bOpen)) fail("DataError", `${w}The lower key and upper key are equal and one of the bounds is open.`);
    return new IDBKeyRange(NEW, lo, hi, aOpen, bOpen);
  }
}

const NAME = /^[\p{ID_Start}$_][\p{ID_Continue}$\u200c\u200d]*$/u;
const isPath = (p) => (Array.isArray(p) ? p.length > 0 && p.every((x) => typeof x === "string" && isPath(x)) : p === "" || p.split(".").every((n) => NAME.test(n)));
const toPath = (p) => (Array.isArray(p) ? p.map((x) => `${x}`) : `${p}`);
const isObj = (v) => typeof v === "object" && v !== null;
/** La chiave che nasce da sola si può scrivere dentro il valore? E la scrive. */
const fits = (v, path) => {
  const names = path.split(".");
  names.pop();
  for (const n of names) {
    if (!isObj(v)) return false;
    if (!$.own(v, n)) return true;
    v = v[n];
  }
  return isObj(v);
};
const inject = (v, path, k) => {
  const names = path.split("."), last = names.pop(), set = (n, value) => defineProperty(v, n, { value, writable: true, enumerable: true, configurable: true });
  for (const n of names) {
    if (!$.own(v, n)) set(n, {});
    v = v[n];
  }
  set(last, k);
};

// ── Una cosa alla volta ─────────────────────────────────────────────────────────────────────────

/** Le transazioni vive della pagina, per numero; quelle che possono lavorare, dalla più vecchia; gli eventi da consegnare; le
    transazioni nate in questo giro. */
const live = new Map(), can = [], mail = [];
let born = [], busy = false, due = false, ages = 0;
const enter = (x) => {
  if (x.in || !x.free || !x.queue.length) return;
  let a = 0, b = can.length;
  while (a < b) {
    const m = (a + b) >> 1;
    if (can[m].age > x.age) b = m;
    else a = m + 1;
  }
  can.splice(a, 0, x);
  x.in = true;
};
const quit = (x) => {
  if (x.in) can.splice(can.indexOf(x), 1);
  x.in = false;
};
const soon = () => {
  if (due || busy) return;
  due = true;
  task(() => {
    due = false;
    go();
  });
};
/** Consegna il prossimo evento, o esegue la prossima richiesta. */
const go = () => {
  for (let i = 0; i < 50 && !busy; i++) {
    const e = mail.shift() ?? next();
    if (!e) return;
    if (e === MORE) break;
    if (!$.hears(e.path, e.type)) {
      e.on?.();
      e.after?.(true, false);
      continue;
    }
    busy = true;
    $.later(e.path, e.class ?? "Event", e.type, e.init, e.flags ?? 0, e.on, (kept, threw) => {
      busy = false;
      e.after?.(kept, threw);
      go();
    });
  }
  soon();
};
/** La prossima richiesta, della prima transazione che può andare avanti. */
const next = () => {
  const x = can.find((x) => x.queue.length);
  if (!x) return;
  // chi ne fa tante di fila lascia passare le altre
  if (++x.turns % 100 === 0) {
    quit(x);
    x.age = ++ages;
    enter(x);
  }
  const { r, run } = x.queue[0];
  let v, wrong = null;
  try {
    v = run();
    if (v === MORE) return MORE;
  } catch (e) {
    // senza più posto, o senza una richiesta che lo venga a sapere, non vale niente
    if (!r || e.name === "QuotaExceededError" || e.name === "AbortError") return abort(x, e), MORE;
    wrong = e;
  }
  x.queue.shift();
  if (!r) return close(x), MORE;
  [r.done, r.result, r.error, x.now] = [true, v, wrong, r];
  return { path: [r.obj, x.obj, x.d.obj], type: wrong ? "error" : "success", flags: wrong ? BUBBLES | CANCEL : 0, on: () => (x.active = !x.last), after: (kept, threw) => heard(x, threw, wrong && kept ? wrong : null) };
};
/** Chi ascoltava ha finito: la transazione continua, si chiude o torna indietro. */
const heard = (x, threw, wrong) => {
  [x.active, x.now] = [false, null];
  if (threw) abort(x, new DOMException("Uncaught exception in event handler.", "AbortError"));
  else if (wrong) abort(x, wrong);
  else close(x);
};
const begin = (d, scope, mode, strict) => {
  const x = { d, scope, mode, strict, queue: [], turns: 0, age: ++ages, in: false, made: new Map(), active: true, error: null };
  x.id = $.idbBegin(d.id, scope.map((n) => d.meta.stores.get(n).id), mode !== "readonly");
  // una nata prima può tenerle il posto
  x.free = $.idbFree(x.id);
  x.obj = new IDBTransaction(NEW, x);
  live.set(x.id ?? x, x);
  born.push(x);
  d.live++;
  return x;
};
/** Se non c'è più niente da fare, quello che ha cambiato vale. */
const close = (x) => {
  if (x.done || x.now || x.queue.length) return;
  if (!x.free) return ask(x, null, () => {}, null);
  try {
    if (x.up && x.d.meta.id) $.idbKeep(x.id, x.d.meta.id, x.d.name, $.pack(x.d.meta, [], [], ""));
  } catch (e) {
    return abort(x, e);
  }
  $.idbEnd(x.id, true, x.strict);
  over(x, true);
  mail.push({ path: [x.obj, x.d.obj], type: "complete", after: () => x.end?.(true) });
  soon();
};
const abort = (x, e) => {
  if (x.done) return;
  $.idbEnd(x.id, false);
  x.error = e;
  over(x);
  const gone = new DOMException("The transaction was aborted, so the request cannot be fulfilled.", "AbortError");
  for (const { r } of x.queue) if (r) refuse(r, gone, x.obj, x.d.obj);
  x.queue = [];
  mail.push({ path: [x.obj, x.d.obj], type: "abort", flags: BUBBLES, after: () => x.end?.(false) });
  soon();
};
const refuse = (r, e, ...up) => mail.push({ path: [r.obj, ...up], type: "error", flags: BUBBLES | CANCEL, on: () => ([r.done, r.result, r.error] = [true, undefined, e]) });
const over = (x) => {
  [x.done, x.active, x.now] = [true, false, null];
  live.delete(x.id ?? x);
  quit(x);
  x.d.live--;
  if (x.d.closing) shut(x.d);
};
/** Una richiesta: `run` si esegue quando tocca a lei, e può volerci più di un giro. */
const ask = (x, source, run, r = { source, x }) => {
  if (r && !r.obj) new IDBRequest(NEW, r);
  if (r) r.done = false;
  x.queue.push({ r, run });
  enter(x);
  soon();
  return r?.obj;
};
/** Finita, o la pagina ha detto che non chiede altro. */
const ended = (x) => x.done || x.last;
/** Si può ancora chiedere qualcosa a questo magazzino, o indice? */
const alive = (w, { x, s, i }, write) => {
  if (s.gone || i?.gone) fail("InvalidStateError", `${w}The ${i ? "index or its " : ""}object store has been deleted.`);
  if (!x.active) fail("TransactionInactiveError", `${w}The transaction ${ended(x) ? "has finished" : "is not active"}.`);
  if (write && x.mode === "readonly") fail("ReadOnlyError", `${w}The transaction is read-only.`);
};

// ── Richieste ───────────────────────────────────────────────────────────────────────────────────

class IDBRequest extends EventTarget {
  #r;
  constructor(k, r) {
    own(k, new.target);
    super();
    this.#r = r;
    r.obj = this;
  }
  #end(k) {
    if (!this.#r.done) fail("InvalidStateError", `Failed to read the '${k}' property from 'IDBRequest': The request has not finished.`);
    return this.#r[k];
  }
  get result() {
    return this.#end("result");
  }
  get error() {
    return this.#end("error");
  }
  get source() {
    return this.#r.source ?? null;
  }
  get transaction() {
    return this.#r.x?.obj ?? null;
  }
  get readyState() {
    return this.#r.done ? "done" : "pending";
  }
}
ons(IDBRequest.prototype, "success error");
class IDBOpenDBRequest extends IDBRequest {}
ons(IDBOpenDBRequest.prototype, "blocked upgradeneeded");

/** Le finestre sull'archivio: di un magazzino, o di un indice. */
const pane = ({ x, s, i }, [lo, hi, loOpen, hiOpen], dir = "next") => {
  const w = $.idbOpen(x.d.meta.id, s.id, i ? i.id : RECORDS, lo, hi, loOpen, hiOpen);
  w.back = dir.startsWith("prev");
  w.uniq = !!i && dir.endsWith("unique");
  return w;
};
const DIRS = ["next", "nextunique", "prev", "prevunique"];
const toDir = (w, d = "next") => {
  if (!DIRS.includes(`${d}`)) throw new T(`${w}The provided value '${d}' is not a valid enum value of type IDBCursorDirection.`);
  return `${d}`;
};
/** Quello che si legge allo stesso modo da un magazzino e da un indice: `of(o)` dice che cosa c'è sotto. */
const reads = (C, of) => {
  const one = (name, what) => function (q) {
    const w = at(name, C.name), o = of(this);
    need(w, arguments, 1);
    alive(w, o);
    const p = pane(o, span(w, q, true));
    return ask(o.x, this, () => $.idbScan(p, 1, what)[0]);
  };
  const all = (name, what, wrap) => function (q, n) {
    const w = at(name, C.name), o = of(this);
    alive(w, o);
    let dir;
    if (wrap || (isObj(q) && !(q instanceof IDBKeyRange) && !$.idbKey(q))) ({ query: q, count: n, direction: dir } = q ?? {});
    if (n !== undefined && !(n > -1 && n < 2 ** 32)) throw new T(`${w}Value is outside the 'unsigned long' value range.`);
    let left = Math.trunc(n ?? 0) || 2 ** 32;
    const p = pane(o, span(w, q), toDir(w, dir)), r = [], wide = wrap ? 3 : 1;
    return ask(o.x, this, () => {
      const v = $.idbScan(p, Math.min(SLICE, left), what), n = v.length / wide;
      for (let i = 0; i < v.length; i += wide) r.push(wrap ? wrap(v[i], v[i + 1], v[i + 2]) : v[i]);
      left -= n;
      return n === SLICE && left ? MORE : r;
    });
  };
  const cursor = (name, only) => function (q, d) {
    const w = at(name, C.name), o = of(this);
    alive(w, o);
    const dir = toDir(w, d), c = { o, dir, only, p: pane(o, span(w, q), dir), r: { source: this, x: o.x } };
    c.obj = new (only ? IDBCursor : IDBCursorWithValue)(NEW, c);
    return ask(o.x, this, () => step(c, 1), c.r);
  };
  const m = {
    get: one("get", VALUE), getKey: one("getKey", PRIMARY),
    getAll: all("getAll", VALUE), getAllKeys: all("getAllKeys", PRIMARY), getAllRecords: all("getAllRecords", KEY | PRIMARY | VALUE, (...v) => new IDBRecord(NEW, ...v)),
    openCursor: cursor("openCursor", false), openKeyCursor: cursor("openKeyCursor", true),
    count(q) {
      const w = at("count", C.name), o = of(this);
      alive(w, o);
      const p = pane(o, span(w, q));
      return ask(o.x, this, () => $.idbScan(p, 0, 0));
    },
  };
  for (const k of Object.keys(m)) defineProperty(C.prototype, k, { value: m[k], writable: true, enumerable: true, configurable: true });
};
class IDBRecord {
  constructor(k, key, primaryKey, value) {
    own(k, new.target);
    $.read(this, { key: () => key, primaryKey: () => primaryKey, value: () => value });
  }
}

/** Porta un cursore avanti di `n` voci, o fino a una chiave. */
const step = (c, n, k, p) => {
  const wide = c.only ? 4 : 5, all = $.idbScan(c.p, n, KEY | PRIMARY | RAW | (c.only ? 0 : VALUE), k, p), v = all.length < n * wide ? [] : all.slice(-wide);
  c.got = v.length > 0;
  [c.key, c.primary] = v;
  c.value = c.only ? undefined : v[2];
  [c.rawKey, c.rawPrimary] = v.slice(-2);
  return c.got ? c.obj : null;
};
let curOf;
class IDBCursor {
  #c;
  constructor(k, c) {
    own(k, new.target);
    this.#c = c;
  }
  static {
    curOf = (o) => o.#c;
  }
  get source() {
    return this.#c.r.source;
  }
  get direction() {
    return this.#c.dir;
  }
  get key() {
    return this.#c.key;
  }
  get primaryKey() {
    return this.#c.primary;
  }
  get request() {
    return this.#c.r.obj;
  }
  /** Il cursore, se si può muovere o cambiare. */
  #here(name, write) {
    const w = at(name, "IDBCursor"), c = this.#c;
    alive(w, c.o);
    if (write && c.o.x.mode === "readonly") fail("ReadOnlyError", `${w}The record may not be ${name}d inside a read-only transaction.`);
    if (!c.got) fail("InvalidStateError", `${w}The cursor is being iterated or has iterated past its end.`);
    if (write && c.only) fail("InvalidStateError", `${w}The cursor is a key cursor.`);
    return [w, c];
  }
  #move(c, n, k, p) {
    c.got = false;
    let left = n;
    ask(c.o.x, null, () => {
      // un salto lungo si fa a pezzi
      const now = Math.min(left, SLICE);
      left -= now;
      const r = step(c, now, k, p);
      return r && left ? MORE : r;
    }, c.r);
  }
  advance(n) {
    const w = at("advance", "IDBCursor");
    if (!(n >= 0 && n < 2 ** 32)) throw new T(`${w}Value is outside the 'unsigned long' value range.`);
    if (n < 1) throw new T(`${w}A count argument with value 0 (zero) was supplied, must be greater than 0.`);
    this.#move(this.#here("advance")[1], Math.trunc(n));
  }
  continue(k) {
    const [w, c] = this.#here("continue");
    this.#move(c, 1, k === undefined ? undefined : this.#past(w, c, key(w, k)));
  }
  /** Si va solo avanti (o solo indietro). */
  #past(w, c, k, p) {
    const back = c.p.back, d = $.idbCmp(k, c.rawKey) * (back ? -1 : 1);
    if (d < 0 || (d === 0 && (!p || $.idbCmp(p, c.rawPrimary) * (back ? -1 : 1) <= 0))) fail("DataError", `${w}The parameter is ${back ? "greater" : "less"} than or equal to this cursor's position.`);
    return k;
  }
  continuePrimaryKey(k, p) {
    const w = at("continuePrimaryKey", "IDBCursor"), c = this.#c;
    alive(w, c.o);
    if (!c.o.i) fail("InvalidAccessError", `${w}The cursor's source is not an index.`);
    if (c.dir.endsWith("unique")) fail("InvalidAccessError", `${w}The cursor's direction is not 'next' or 'prev'.`);
    this.#here("continuePrimaryKey");
    const a = key(w, k), b = key(w, p);
    this.#move(c, 1, this.#past(w, c, a, b), b);
  }
  update(v) {
    const [w, c] = this.#here("update", true);
    return put(w, c.o, this, v, undefined, false, c.rawPrimary);
  }
  delete() {
    const [, { o, rawPrimary: k }] = this.#here("delete", true);
    return ask(o.x, this, wipe(o, [k, k]));
  }
}
class IDBCursorWithValue extends IDBCursor {
  get value() {
    return curOf(this).value;
  }
}

// ── Magazzini e indici ──────────────────────────────────────────────────────────────────────────

const listOf = (s) => [...s.indexes].map(([n, i]) => [n, i]);
/** Toglie le voci di un intervallo, a pezzi. */
const wipe = ({ x, s }, range) => {
  const p = pane({ x, s }, range), ix = listOf(s);
  return () => ($.idbDel(x.id, x.d.meta.id, s.id, p, ix) ? MORE : undefined);
};
const put = (w, { x, s }, source, v, k, add, mine) => {
  const { path } = s, inside = path !== null;
  if (!mine && inside && k !== undefined) fail("DataError", `${w}The object store uses in-line keys and the key parameter was provided.`);
  if (!mine && !inside && !s.auto && k === undefined) fail("DataError", `${w}The object store uses out-of-line keys and has no key generator and the key parameter was not provided.`);
  let id = mine ?? (k === undefined ? undefined : key(w, k)), b;
  // chi legge le proprietà mentre si copia non può chiedere altro
  x.active = false;
  try {
    b = $.pack(v, [], [], w.slice(0, -2));
  } finally {
    x.active = !x.done;
  }
  if (x.done) fail("TransactionInactiveError", `${w}The transaction has finished.`);
  if (inside) {
    const found = $.idbAt(b, path);
    if (mine) {
      if (!found || $.idbCmp(found, mine)) fail("DataError", `${w}The effective object store of this cursor uses in-line keys and evaluating the key path of the value parameter results in a different value than the cursor's effective key.`);
    } else if (found === null) fail("DataError", `${w}Evaluating the object store's key path yielded a value that is not a valid key.`);
    else if (found === undefined) {
      if (!s.auto) fail("DataError", `${w}Evaluating the object store's key path did not yield a value.`);
      if (!fits($.unpack(b, []), path)) fail("DataError", `${w}A generated key could not be inserted into the value.`);
    } else id = found;
  }
  const ix = listOf(s), db = x.d.meta.id;
  return ask(x, source, () => {
    let [k, now] = [id, b];
    if (s.auto && k) $.idbCount(x.id, db, s.id, k);
    if (!k) {
      k = $.idbCount(x.id, db, s.id);
      if (inside) {
        const v = $.unpack(b, []);
        inject(v, path, $.idbVal(k));
        now = $.pack(v, [], [], w.slice(0, -2));
      }
    }
    $.idbPut(x.id, db, s.id, k, now, add, ix);
    return $.idbVal(k);
  });
};
/** Si sta cambiando com'è fatta la base di dati? */
const upgrading = (w, x) => {
  if (!x?.up || x.done) fail("InvalidStateError", `${w}The database is not running a version change transaction.`);
  if (!x.active) fail("TransactionInactiveError", `${w}The transaction is not active.`);
};
/** Cambia nome a un magazzino o a un indice, che stanno in `all`. */
const rename = (C, name, x, all, me, gone) => {
  const w = `Failed to set the 'name' property on '${C}': `, old = [...all].find((e) => e[1] === me)?.[0];
  if (gone) fail("InvalidStateError", `${w}The ${C === "IDBIndex" ? "index or its " : ""}object store has been deleted.`);
  if (!x.up) fail("InvalidStateError", `${w}The database is not running a version change transaction.`);
  if (!x.active) fail("TransactionInactiveError", `${w}The transaction is not active.`);
  if (old === name) return;
  if (all.has(name)) fail("ConstraintError", `${w}${C === "IDBIndex" ? "An index" : "An object store"} with the specified name already exists.`);
  all.delete(old);
  all.set(name, me);
};
class IDBObjectStore {
  #o;
  #name;
  constructor(k, o, name) {
    own(k, new.target);
    [this.#o, this.#name] = [o, name];
  }
  static {
    reads(this, (o) => o.#o);
  }
  get name() {
    return this.#name;
  }
  set name(n) {
    const { x, s } = this.#o;
    rename("IDBObjectStore", `${n}`, x, x.d.meta.stores, s, s.gone);
    x.made.delete(this.#name);
    x.made.set((this.#name = `${n}`), this);
  }
  get keyPath() {
    return this.#o.s.path;
  }
  get autoIncrement() {
    return this.#o.s.auto;
  }
  get indexNames() {
    return names(this.#o.s.indexes.keys());
  }
  get transaction() {
    return this.#o.x.obj;
  }
  put(v, k) {
    const w = at("put", "IDBObjectStore");
    need(w, arguments, 1);
    alive(w, this.#o, true);
    return put(w, this.#o, this, v, k, false);
  }
  add(v, k) {
    const w = at("add", "IDBObjectStore");
    need(w, arguments, 1);
    alive(w, this.#o, true);
    return put(w, this.#o, this, v, k, true);
  }
  delete(q) {
    const w = at("delete", "IDBObjectStore");
    need(w, arguments, 1);
    alive(w, this.#o, true);
    return ask(this.#o.x, this, wipe(this.#o, span(w, q, true)));
  }
  clear() {
    alive(at("clear", "IDBObjectStore"), this.#o, true);
    const { x, s } = this.#o, parts = [RECORDS, ...listOf(s).map((i) => i[1].id)];
    return ask(x, this, () => {
      for (const p of parts) $.idbDrop(x.id, x.d.meta.id, s.id, p);
    });
  }
  index(n) {
    const w = at("index", "IDBObjectStore"), { x, s, made = (this.#o.made = new Map()) } = this.#o, i = s.indexes.get(`${n}`);
    if (s.gone) fail("InvalidStateError", `${w}The object store has been deleted.`);
    if (ended(x)) fail("InvalidStateError", `${w}The transaction has finished.`);
    if (!i) fail("NotFoundError", `${w}The specified index was not found.`);
    if (!made.has(i)) made.set(i, new IDBIndex(NEW, { x, s, i }, this, `${n}`));
    return made.get(i);
  }
  createIndex(n, p, o) {
    const w = at("createIndex", "IDBObjectStore"), { x, s } = this.#o, name = `${n}`, path = toPath(p), { unique, multiEntry } = o ?? {};
    need(w, arguments, 2);
    if (!x.up || x.done) upgrading(w);
    alive(w, this.#o);
    if (s.indexes.has(name)) fail("ConstraintError", `${w}An index with the specified name already exists.`);
    if (!isPath(path)) fail("SyntaxError", `${w}The keyPath argument contains an invalid key path.`);
    if (multiEntry && Array.isArray(path)) fail("InvalidAccessError", `${w}The keyPath argument was an array and the multiEntry option is true.`);
    const i = { id: x.d.meta.next++, path, unique: !!unique, multi: !!multiEntry };
    s.indexes.set(name, i);
    // le voci che ci sono già
    const all = pane({ x, s }, []);
    ask(x, null, () => ($.idbFill(x.id, x.d.meta.id, s.id, all, [[name, i]]) ? MORE : undefined), null);
    return this.index(name);
  }
  deleteIndex(n) {
    const w = at("deleteIndex", "IDBObjectStore"), { x, s } = this.#o, i = s.indexes.get(`${n}`);
    if (!x.up || x.done) upgrading(w);
    alive(w, this.#o);
    if (!i) fail("NotFoundError", `${w}The specified index was not found.`);
    i.gone = true;
    s.indexes.delete(`${n}`);
    ask(x, null, () => $.idbDrop(x.id, x.d.meta.id, s.id, i.id), null);
  }
}
class IDBIndex {
  #o;
  #store;
  #name;
  constructor(k, o, store, name) {
    own(k, new.target);
    [this.#o, this.#store, this.#name] = [o, store, name];
  }
  static {
    reads(this, (o) => o.#o);
  }
  get name() {
    return this.#name;
  }
  set name(n) {
    const { x, s, i } = this.#o;
    rename("IDBIndex", `${n}`, x, s.indexes, i, s.gone || i.gone);
    this.#name = `${n}`;
  }
  get objectStore() {
    return this.#store;
  }
  get keyPath() {
    return this.#o.i.path;
  }
  get multiEntry() {
    return this.#o.i.multi;
  }
  get unique() {
    return this.#o.i.unique;
  }
}

// ── Transazioni e basi di dati ──────────────────────────────────────────────────────────────────

class IDBTransaction extends EventTarget {
  #x;
  constructor(k, x) {
    own(k, new.target);
    super();
    this.#x = x;
  }
  get objectStoreNames() {
    const { up, d, scope } = this.#x;
    return names(up ? d.meta.stores.keys() : scope);
  }
  get mode() {
    return this.#x.mode;
  }
  get durability() {
    return this.#x.strict ?? "default";
  }
  get db() {
    return this.#x.d.obj;
  }
  get error() {
    return this.#x.error;
  }
  objectStore(n) {
    const w = at("objectStore", "IDBTransaction"), x = this.#x, name = `${n}`;
    if (ended(x)) fail("InvalidStateError", `${w}The transaction has finished.`);
    const s = (x.up || x.scope.includes(name)) && x.d.meta.stores.get(name);
    if (!s) fail("NotFoundError", `${w}The specified object store was not found.`);
    if (!x.made.has(name)) x.made.set(name, new IDBObjectStore(NEW, { x, s }, name));
    return x.made.get(name);
  }
  commit() {
    const x = this.#x;
    if (!x.active) fail("InvalidStateError", `${at("commit", "IDBTransaction")}The transaction ${ended(x) ? "has finished" : "is not active"}.`);
    [x.active, x.last] = [false, true];
    close(x);
  }
  abort() {
    const x = this.#x;
    if (ended(x)) fail("InvalidStateError", `${at("abort", "IDBTransaction")}The transaction has finished.`);
    abort(x, null);
  }
}
ons(IDBTransaction.prototype, "abort complete error");

/** Le connessioni aperte della pagina, e chi vuole aprire o cancellare. */
const conns = new Map(), asks = new Map();
/** Chiude una connessione, quando le sue transazioni sono finite. */
const shut = (d) => {
  d.closing = true;
  if (d.live || !conns.delete(d.id)) return;
  $.idbShut(d.id);
};
const connect = (name, meta) => {
  const d = { id: $.idbConn(name), name, meta, live: 0 };
  d.obj = new IDBDatabase(NEW, d);
  conns.set(d.id, d);
  return d;
};
class IDBDatabase extends EventTarget {
  #d;
  constructor(k, d) {
    own(k, new.target);
    super();
    this.#d = d;
  }
  get name() {
    return this.#d.name;
  }
  get version() {
    return this.#d.meta.version;
  }
  get objectStoreNames() {
    return names(this.#d.meta.stores.keys());
  }
  close() {
    shut(this.#d);
  }
  transaction(v, mode = "readonly", o) {
    const w = at("transaction", "IDBDatabase"), d = this.#d, scope = [...new Set(isObj(v) && v[Symbol.iterator] ? [...v].map((n) => `${n}`) : [`${v}`])], strict = o?.durability;
    need(w, arguments, 1);
    if (!["readonly", "readwrite", "versionchange"].includes(`${mode}`)) throw new T(`${w}The provided value '${mode}' is not a valid enum value of type IDBTransactionMode.`);
    if (strict !== undefined && !["default", "strict", "relaxed"].includes(strict)) throw new T(`${w}Failed to read the 'durability' property from 'IDBTransactionOptions': The provided value '${strict}' is not a valid enum value of type IDBTransactionDurability.`);
    if (d.up) fail("InvalidStateError", `${w}A version change transaction is running.`);
    if (d.closing) fail("InvalidStateError", `${w}The database connection is closing.`);
    if (!scope.length) fail("InvalidAccessError", `${w}The storeNames parameter was empty.`);
    if (!scope.every((n) => d.meta.stores.has(n))) fail("NotFoundError", `${w}One of the specified object stores was not found.`);
    if (`${mode}` === "versionchange") throw new T(`${w}The mode provided ('versionchange') is not one of 'readonly' or 'readwrite'.`);
    return begin(d, scope, `${mode}`, strict).obj;
  }
  createObjectStore(n, o) {
    const w = at("createObjectStore", "IDBDatabase"), { up: x, meta } = this.#d, name = `${n}`, p = o?.keyPath, path = p === undefined || p === null ? null : toPath(p), auto = !!o?.autoIncrement;
    upgrading(w, x);
    if (path !== null && !isPath(path)) fail("SyntaxError", `${w}The keyPath option is not a valid key path.`);
    if (meta.stores.has(name)) fail("ConstraintError", `${w}An object store with the specified name already exists.`);
    if (auto && (path === "" || Array.isArray(path))) fail("InvalidAccessError", `${w}The autoIncrement option was set but the keyPath option was empty or an array.`);
    meta.stores.set(name, { id: meta.next++, path, auto, indexes: new Map() });
    return x.obj.objectStore(name);
  }
  deleteObjectStore(n) {
    const w = at("deleteObjectStore", "IDBDatabase"), { up: x, meta } = this.#d, name = `${n}`, s = meta.stores.get(name);
    upgrading(w, x);
    if (!s) fail("NotFoundError", `${w}The specified object store was not found.`);
    s.gone = true;
    meta.stores.delete(name);
    x.made.delete(name);
    ask(x, null, () => $.idbDrop(x.id, meta.id, s.id), null);
  }
}
ons(IDBDatabase.prototype, "abort close error versionchange");

// ── Aprire e cancellare ─────────────────────────────────────────────────────────────────────────

const want = (name, version) => {
  const r = {}, a = { r, name, version, id: $.idbAsk(name) };
  new IDBOpenDBRequest(NEW, r);
  asks.set(a.id, a);
  task(advance, a);
  return r.obj;
};
/** Un'apertura è finita: bene, o male. */
const served = (a, v, e, event) => {
  asks.delete(a.id);
  $.idbEnd(a.id, true);
  if (e) return refuse(a.r, e), soon();
  [a.r.done, a.r.result, a.r.error] = [true, v, null];
  mail.push({ path: [a.r.obj], type: "success", ...event });
  soon();
};
/** Porta avanti chi vuole aprire (`version`) o cancellare (0) una base di dati, fin dove può. */
const advance = (a) => {
  if (!asks.has(a.id) || a.up) return;
  const { r, name } = a;
  if (!a.meta) {
    if (!$.idbFree(a.id)) return;
    a.meta = $.idbMeta(name) ?? { version: 0, next: INDEXES, stores: new Map() };
    if (typeof a.meta === "number") {
      if (a.version !== 0) return served(a, undefined, new DOMException("Internal error opening backing store for indexedDB.open.", "UnknownError"));
      a.meta = { id: a.meta, version: 1 };
    }
    a.old = a.meta.version;
    a.version ??= a.old || 1;
    a.init = { oldVersion: a.old, newVersion: a.version || null };
    if (a.version && a.old > a.version) return served(a, undefined, new DOMException(`The requested version (${a.version}) is less than the existing version (${a.old}).`, "VersionError"));
    if (a.old === a.version && a.old) return served(a, connect(name, a.meta).obj);
    if (a.old) $.idbCall(name, a.old, a.version);
  }
  const left = a.old ? $.idbLeft(name) : 0;
  if (left) {
    if (left === 2 && !a.told) {
      a.told = true;
      mail.push({ path: [r.obj], class: CHANGE, type: "blocked", init: a.init });
      soon();
    }
    return;
  }
  if (!a.version) {
    if (a.old) {
      const c = $.idbConn(name), x = $.idbBegin(c, [], true);
      $.idbDrop(x, a.meta.id);
      $.idbKeep(x, a.meta.id, name);
      $.idbEnd(x, true);
      $.idbShut(c);
    }
    return served(a, undefined, null, { class: CHANGE, init: a.init });
  }
  const d = (a.up = connect(name, a.meta)), x = (d.up = begin(d, [], "versionchange"));
  d.meta.id ??= $.idbNew();
  d.meta.version = a.version;
  [x.up, x.now, r.done, r.result, r.error, r.x] = [true, r, true, d.obj, null, x];
  x.end = (ok) => {
    d.up = r.x = null;
    const why = ok ? d.closing && "The connection was closed." : "Version change transaction was aborted in upgradeneeded event handler.";
    if (!ok) {
      d.meta = $.idbMeta(name) ?? { version: 0, stores: new Map() };
      shut(d);
    }
    served(a, d.obj, why && new DOMException(why, "AbortError"));
  };
  mail.push({ path: [r.obj], class: CHANGE, type: "upgradeneeded", init: a.init, on: () => (x.active = true), after: (_, threw) => heard(x, threw) });
  soon();
};
class IDBFactory {
  constructor(k) {
    own(k, IDBFactory);
  }
  open(n, v) {
    const w = at("open", "IDBFactory"), name = `${n}`;
    need(w, arguments, 1);
    if (v !== undefined && !(v > -1 && v < 2 ** 53)) throw new T(`${w}Value is ${Number.isFinite(+v) ? "outside the 'unsigned long long' value range" : "not of type 'unsigned long long'"}.`);
    if (v !== undefined && v < 1) throw new T(`${w}The version provided must not be 0.`);
    return want(name, v === undefined ? undefined : Math.trunc(v));
  }
  deleteDatabase(n) {
    need(at("deleteDatabase", "IDBFactory"), arguments, 1);
    return want(`${n}`, 0);
  }
  async databases() {
    const v = $.idbBases(), r = [];
    for (let i = 0; i < v.length; i += 2) r.push({ name: v[i + 1], version: $.idbMeta(v[i])?.version });
    return r;
  }
  cmp(a, b) {
    const w = at("cmp", "IDBFactory");
    need(w, arguments, 2);
    return $.idbCmp(key(w, a), key(w, b));
  }
}

give({ DOMStringList, IDBFactory, IDBDatabase, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBRecord, IDBKeyRange, IDBRequest, IDBOpenDBRequest, indexedDB: new IDBFactory(NEW) });
return {
  /** Fine di un giro: le transazioni nate adesso non accettano altro finché non arriva una risposta. */
  idbRest() {
    const v = born;
    born = [];
    for (const x of v) {
      if (!x.up) x.active = false;
      close(x);
    }
  },
  /** Qualcosa è cambiato, qui o in un'altra scheda: le note di `common.rs`. */
  idbNews(v) {
    for (let i = 0; i < v.length; i += 3) {
      const [id, old, to] = v.slice(i, i + 3), d = conns.get(id), x = live.get(id), a = asks.get(id);
      if (a) advance(a);
      else if (x) {
        x.free = true;
        enter(x);
      } else if (old > 0) {
        const after = () => $.idbTold(id);
        if (!d || d.closing) after();
        else mail.push({ path: [d.obj], class: CHANGE, type: "versionchange", init: { oldVersion: old, newVersion: to || null }, after });
      } else if (d && old === GONE) {
        // chiusa da fuori: i dati sono stati cancellati, o la pagina dormiva
        conns.delete(id);
        d.closing = true;
        for (const x of live.values()) if (x.d === d) abort(x, new DOMException("The connection was closed.", "AbortError"));
        mail.push({ path: [d.obj], type: "close" });
      }
    }
    soon();
  },
};
})
