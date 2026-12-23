// Le funzioni di serie che chiamano altre funzioni: scritte qui girano nella macchina, senza usare la pila di Rust.
// Il codice della pagina può cambiare ogni oggetto globale: quello che serve si prende tutto all'inizio.
// `$call(f, this, …)` chiama con quel `this`, `$put(o, k, v)` crea una proprietà senza guardare i prototipi.
(($) => {
"use strict";
const { def, ctor, isCtor, obj, show, key, speciesOf, blank, kind, now, len, species, gather, sortText, scatter, list, valid, typedSpecies, typedCreate, sortNum, clone, settled, load, TA } = $;
const G = globalThis, A = Array, AP = A.prototype, P = Promise, M = Map, S = Set, SP = S.prototype, O = Object, T = TypeError, R = RangeError, Agg = AggregateError;
const iter = Symbol.iterator, asyncIter = Symbol.asyncIterator, tag = Symbol.toStringTag;
const { isArray } = A, { setPrototypeOf, defineProperty, create, is } = O, NO = {};
const caps = P.withResolvers, resolveTo = P.resolve, mapGet = M.prototype.get, mapSet = M.prototype.set, mapEach = M.prototype.forEach;

const isObj = (o) => (typeof o === "object" && o !== null) || typeof o === "function";
const fn = (f) => {
  if (typeof f !== "function") throw new T(show(f) + " is not a function");
  return f;
};

// ── Liste ───────────────────────────────────────────────────────────────────────────────────────

// in un array tipizzato non ci sono buchi: `typed` salta il controllo
const common = (typed, size) => ({
  every(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = 0; i < n; i++) if ((typed || i in o) && !$call(f, t, o[i], i, o)) return false;
    return true;
  },
  some(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = 0; i < n; i++) if ((typed || i in o) && $call(f, t, o[i], i, o)) return true;
    return false;
  },
  forEach(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = 0; i < n; i++) if (typed || i in o) $call(f, t, o[i], i, o);
  },
  find(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = 0; i < n; i++) {
      const v = o[i];
      if ($call(f, t, v, i, o)) return v;
    }
  },
  findIndex(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = 0; i < n; i++) if ($call(f, t, o[i], i, o)) return i;
    return -1;
  },
  findLast(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = n - 1; i >= 0; i--) {
      const v = o[i];
      if ($call(f, t, v, i, o)) return v;
    }
  },
  findLastIndex(f, t = undefined) {
    const o = obj(this), n = size(o);
    fn(f);
    for (let i = n - 1; i >= 0; i--) if ($call(f, t, o[i], i, o)) return i;
    return -1;
  },
  reduce(f, ...a) {
    const o = obj(this), n = size(o);
    fn(f);
    let i = 0, v = a[0];
    if (!a.length) {
      while (i < n && !(typed || i in o)) i++;
      if (i >= n) throw new T("Reduce of empty array with no initial value");
      v = o[i++];
    }
    for (; i < n; i++) if (typed || i in o) v = $call(f, undefined, v, o[i], i, o);
    return v;
  },
  reduceRight(f, ...a) {
    const o = obj(this), n = size(o);
    fn(f);
    let i = n - 1, v = a[0];
    if (!a.length) {
      while (i >= 0 && !(typed || i in o)) i--;
      if (i < 0) throw new T("Reduce of empty array with no initial value");
      v = o[i--];
    }
    for (; i >= 0; i--) if (typed || i in o) v = $call(f, undefined, v, o[i], i, o);
    return v;
  },
});
def(AP, common(false, len));
def(TA.prototype, common(true, valid));

// ordinamento stabile: pezzi da 8 per inserzione, poi fusioni
const merge = (v, f) => {
  const n = v.length;
  for (let a = 0; a < n; a += 8) {
    const e = a + 8 < n ? a + 8 : n;
    for (let i = a + 1; i < e; i++) {
      const x = v[i];
      let j = i - 1;
      while (j >= a && +$call(f, undefined, v[j], x) > 0) v[j + 1] = v[j--];
      v[j + 1] = x;
    }
  }
  let w = n > 8 ? blank(n) : v;
  for (let s = 8; s < n; s *= 2) {
    for (let a = 0; a < n; a += 2 * s) {
      const m = a + s < n ? a + s : n, e = m + s < n ? m + s : n;
      let i = a, j = m, k = a;
      while (i < m && j < e) w[k++] = +$call(f, undefined, v[i], v[j]) > 0 ? v[j++] : v[i++];
      while (i < m) w[k++] = v[i++];
      while (j < e) w[k++] = v[j++];
    }
    const x = v;
    v = w;
    w = x;
  }
  return v;
};
const order = (f) => {
  if (f !== undefined && typeof f !== "function") throw new T("The comparison function must be either a function or undefined");
};
def(AP, {
  map(f, t = undefined) {
    const o = obj(this), n = len(o);
    fn(f);
    const r = species(o, n);
    for (let i = 0; i < n; i++) if (i in o) $put(r, i, $call(f, t, o[i], i, o));
    return r;
  },
  filter(f, t = undefined) {
    const o = obj(this), n = len(o);
    fn(f);
    const r = species(o, 0);
    for (let i = 0, k = 0; i < n; i++) {
      if (i in o) {
        const v = o[i];
        if ($call(f, t, v, i, o)) $put(r, k++, v);
      }
    }
    return r;
  },
  flatMap(f, t = undefined) {
    const o = obj(this), n = len(o);
    fn(f);
    const r = species(o, 0);
    let k = 0;
    for (let i = 0; i < n; i++) {
      if (!(i in o)) continue;
      const v = $call(f, t, o[i], i, o);
      if (isArray(v)) {
        const m = len(v);
        for (let j = 0; j < m; j++) if (j in v) $put(r, k++, v[j]);
      } else $put(r, k++, v);
    }
    return r;
  },
  sort(f) {
    order(f);
    const o = obj(this), n = len(o);
    if (n < 2) return o;
    const g = gather(o, false, n);
    return scatter(o, f ? merge(g[0], f) : sortText(g[0]), g[1], n);
  },
  toSorted(f) {
    order(f);
    const o = obj(this), n = len(o), r = new A(n), g = gather(o, true, n);
    return scatter(r, f ? merge(g[0], f) : sortText(g[0]), g[1], n);
  },
});
const fromAsync = async (C, items, f, t) => {
  const map = f !== undefined;
  if (map) fn(f);
  const m = items[asyncIter], s = m === undefined || m === null ? items[iter] : m;
  let i = 0;
  if (s !== undefined && s !== null) {
    const r = isCtor(C) ? new C() : [];
    for await (const x of { [s === m ? asyncIter : iter]: () => $call(s, items) }) {
      $put(r, i, map ? await $call(f, t, x, i) : x);
      i++;
    }
    r.length = i;
    return r;
  }
  const o = obj(items), n = len(o), r = isCtor(C) ? new C(n) : new A(n);
  for (; i < n; i++) {
    const x = await o[i];
    $put(r, i, map ? await $call(f, t, x, i) : x);
  }
  r.length = n;
  return r;
};
def(A, {
  from(items, f = undefined, t = undefined) {
    const C = this, map = f !== undefined;
    if (map) fn(f);
    const m = items[iter];
    if (m !== undefined && m !== null) {
      if (C === A && !map) return list(items, m);
      const r = isCtor(C) ? new C() : [];
      let i = 0;
      for (const x of { [iter]: () => $call(m, items) }) {
        $put(r, i, map ? $call(f, t, x, i) : x);
        i++;
      }
      r.length = i;
      return r;
    }
    const o = obj(items), n = len(o), r = isCtor(C) ? new C(n) : new A(n);
    for (let i = 0; i < n; i++) $put(r, i, map ? $call(f, t, o[i], i) : o[i]);
    r.length = n;
    return r;
  },
  fromAsync(items, f = undefined, t = undefined) {
    return fromAsync(this, items, f, t);
  },
});

const typedCtor = (C) => {
  if (!isCtor(C)) throw new T(show(C) + " is not a constructor");
};
const { reverse } = TA.prototype;
def(TA, {
  from(items, f = undefined, t = undefined) {
    const C = this, map = f !== undefined;
    typedCtor(C);
    if (map) fn(f);
    const m = items[iter], v = m === undefined || m === null ? obj(items) : list(items, m), n = len(v), r = typedCreate(C, n);
    for (let i = 0; i < n; i++) r[i] = map ? $call(f, t, v[i], i) : v[i];
    return r;
  },
  of(...a) {
    typedCtor(this);
    const n = a.length, r = typedCreate(this, n);
    for (let i = 0; i < n; i++) r[i] = a[i];
    return r;
  },
});
const typedSort = (o, to, f) => {
  const n = valid(o);
  if (f === undefined) return sortNum(to);
  let v = blank(n);
  for (let i = 0; i < n; i++) v[i] = o[i];
  v = merge(v, f);
  for (let i = 0; i < n; i++) to[i] = v[i];
  return to;
};
def(TA.prototype, {
  map(f, t = undefined) {
    const n = valid(this);
    fn(f);
    const r = typedSpecies(this, n);
    for (let i = 0; i < n; i++) r[i] = $call(f, t, this[i], i, this);
    return r;
  },
  filter(f, t = undefined) {
    const n = valid(this), v = [];
    fn(f);
    let k = 0;
    for (let i = 0; i < n; i++) {
      const x = this[i];
      if ($call(f, t, x, i, this)) $put(v, k++, x);
    }
    const r = typedSpecies(this, k);
    for (let i = 0; i < k; i++) r[i] = v[i];
    return r;
  },
  sort(f) {
    order(f);
    return typedSort(this, this, f);
  },
  toSorted(f) {
    order(f);
    return typedSort(this, clone(this), f);
  },
  toReversed() {
    return $call(reverse, clone(this));
  },
});

// una chiave debole sbagliata si scopre prima di chiamare `f`
const probe = new WeakSet(), weakAdd = WeakSet.prototype.add;
for (const C of [M, WeakMap]) {
  const { has, get, set } = C.prototype;
  def(C.prototype, {
    getOrInsertComputed(k, f) {
      const had = $call(has, this, k);
      fn(f);
      if (had) return $call(get, this, k);
      if (C !== M) $call(weakAdd, probe, k);
      const v = $call(f, undefined, k === 0 ? 0 : k);
      $call(set, this, k, v);
      return v;
    },
  });
}

// ── Iteratori ───────────────────────────────────────────────────────────────────────────────────

const IP = $.Iterator, genNext = (function* () {})().next, genReturn = (function* () {})().return;
const step = (o, next) => {
  const r = $call(next, o);
  if (!isObj(r)) throw new T(`Iterator result ${show(r)} is not an object`);
  return r;
};
// chiude un iteratore lasciato a metà; `quit` lo fa per un errore, che vince su tutto
const shut = (o) => {
  const f = o.return;
  if (f !== undefined && f !== null) {
    const r = $call(f, o);
    if (!isObj(r)) throw new T(show(r) + " is not an object");
  }
};
const quit = (o, e) => {
  try {
    shut(o);
  } catch {}
  throw e;
};
const self = (o) => {
  if (!isObj(o)) throw new T(`Iterator helper called on incompatible receiver ${show(o)}`);
};
const need = (o, f) => {
  self(o);
  if (typeof f !== "function") quit(o, new T(show(f) + " is not a function"));
};
// `f(valore, indice)` dice cosa dare (`NO` = niente); prima se ne saltano `skip`, poi se ne danno al più `max`
function* pump(o, next, f, skip, max) {
  for (; skip > 0; skip--) if (step(o, next).done) return;
  for (let i = 0; ; i++) {
    if (i >= max) return shut(o);
    const r = step(o, next);
    if (r.done) return;
    const v = r.value;
    let x, live = false;
    try {
      x = f(v, i);
    } catch (e) {
      quit(o, e);
    }
    if (x === NO) continue;
    try {
      yield x;
      live = true;
    } finally {
      if (!live) shut(o);
    }
  }
}
// un oggetto da scorrere, o già un iteratore
const opened = (v, text) => {
  if (!isObj(v) && !(text && typeof v === "string")) throw new T(show(v) + " is not an object");
  const m = v[iter], o = m === undefined || m === null ? v : $call(m, v);
  if (!isObj(o)) throw new T(show(o) + " is not an object");
  return o;
};
function* flat(o, next, f) {
  for (let i = 0; ; i++) {
    const r = step(o, next);
    if (r.done) return;
    const v = r.value;
    let a, n;
    try {
      a = opened($call(f, undefined, v, i), false);
      n = a.next;
    } catch (e) {
      quit(o, e);
    }
    for (;;) {
      let end, x, live = false;
      try {
        const s = step(a, n);
        end = s.done;
        if (!end) x = s.value;
      } catch (e) {
        quit(o, e);
      }
      if (end) break;
      try {
        yield x;
        live = true;
      } finally {
        if (!live) {
          try {
            shut(a);
          } catch (e) {
            quit(o, e);
          }
          shut(o);
        }
      }
    }
  }
}
function* chain(v) {
  for (let i = 0; i < v.length; i++) {
    const o = $call(v[i].m, v[i].o);
    if (!isObj(o)) throw new T(show(o) + " is not an object");
    const next = o.next;
    for (;;) {
      const r = step(o, next);
      if (r.done) break;
      const x = r.value;
      let live = false;
      try {
        yield x;
        live = true;
      } finally {
        if (!live) shut(o);
      }
    }
  }
}
class Helper {
  #g;
  #o;
  #on = false;
  constructor(g, o) {
    this.#g = g;
    this.#o = o;
  }
  next() {
    const g = this.#g;
    this.#on = true;
    return $call(genNext, g);
  }
  return() {
    const r = $call(genReturn, this.#g);
    if (!this.#on) {
      this.#on = true;
      if (this.#o) shut(this.#o);
    }
    return r;
  }
}
class Wrap {
  #o;
  #n;
  constructor(o, n) {
    this.#o = o;
    this.#n = n;
  }
  next() {
    return $call(this.#n, this.#o);
  }
  return() {
    const o = this.#o, f = o.return;
    return f === undefined || f === null ? { value: undefined, done: true } : $call(f, o);
  }
}
for (const C of [Helper, Wrap]) {
  setPrototypeOf(C.prototype, IP);
  delete C.prototype.constructor;
}
defineProperty(Helper.prototype, tag, { value: "Iterator Helper", configurable: true });

// scorre tutto: `f` torna `NO` per andare avanti
const run = (o, f) => {
  const next = o.next;
  for (let i = 0; ; i++) {
    const r = step(o, next);
    if (r.done) return NO;
    const v = r.value;
    let x;
    try {
      x = f(v, i);
    } catch (e) {
      quit(o, e);
    }
    if (x !== NO) {
      shut(o);
      return x;
    }
  }
};
const limit = (o, n) => {
  self(o);
  let v;
  try {
    v = +n;
  } catch (e) {
    quit(o, e);
  }
  if (v !== v || v <= -1 || (v > 9007199254740991 && v < Infinity)) quit(o, new R(show(n) + " must be positive"));
  return v - (v % 1 || 0);
};
const ItCtor = ctor(function Iterator() {
  if (new.target === undefined || new.target === ItCtor) throw new T("Abstract class Iterator not directly constructable");
}, IP);
defineProperty(G, "Iterator", { value: ItCtor, writable: true, configurable: true });
def(ItCtor, {
  from(v) {
    const o = opened(v, true), next = o.next;
    return $.instance(o, ItCtor) ? o : new Wrap(o, next);
  },
  concat(...items) {
    for (let i = 0; i < items.length; i++) {
      const o = items[i];
      if (!isObj(o)) throw new T(show(o) + " is not an object");
      const m = o[iter];
      if (typeof m !== "function") throw new T(show(o) + " is not iterable");
      items[i] = { o, m };
    }
    return new Helper(chain(items));
  },
});
// due proprietà strane per compatibilità: si possono coprire, non cambiare
for (const [k, v] of [["constructor", ItCtor], [tag, "Iterator"]]) {
  defineProperty(IP, k, {
    get() {
      return v;
    },
    set(x) {
      self(this);
      if (this === IP) throw new T("Cannot assign to this property on Iterator.prototype");
      if ($.own(this, k)) this[k] = x;
      else $put(this, k, x);
    },
    configurable: true,
  });
}
def(IP, {
  map(f) {
    need(this, f);
    return new Helper(pump(this, this.next, (v, i) => $call(f, undefined, v, i), 0), this);
  },
  filter(f) {
    need(this, f);
    return new Helper(pump(this, this.next, (v, i) => ($call(f, undefined, v, i) ? v : NO), 0), this);
  },
  take(n) {
    n = limit(this, n);
    return new Helper(pump(this, this.next, (v) => v, 0, n), this);
  },
  drop(n) {
    n = limit(this, n);
    return new Helper(pump(this, this.next, (v) => v, n), this);
  },
  flatMap(f) {
    need(this, f);
    return new Helper(flat(this, this.next, f), this);
  },
  reduce(f, ...a) {
    need(this, f);
    let v = a[0];
    if (!a.length) v = NO;
    const next = this.next;
    let i = 0;
    if (v === NO) {
      const r = step(this, next);
      if (r.done) throw new T("Reduce of a done iterator with no initial value");
      v = r.value;
      i = 1;
    }
    for (; ; i++) {
      const r = step(this, next);
      if (r.done) return v;
      const x = r.value;
      try {
        v = $call(f, undefined, v, x, i);
      } catch (e) {
        quit(this, e);
      }
    }
  },
  toArray() {
    self(this);
    const a = [];
    run(this, (v, i) => ($put(a, i, v), NO));
    return a;
  },
  forEach(f) {
    need(this, f);
    run(this, (v, i) => ($call(f, undefined, v, i), NO));
  },
  some(f) {
    need(this, f);
    return run(this, (v, i) => ($call(f, undefined, v, i) ? true : NO)) !== NO;
  },
  every(f) {
    need(this, f);
    return run(this, (v, i) => ($call(f, undefined, v, i) ? NO : true)) === NO;
  },
  find(f) {
    need(this, f);
    let x;
    run(this, (v, i) => ($call(f, undefined, v, i) ? ((x = v), true) : NO));
    return x;
  },
});

// ── Promesse ────────────────────────────────────────────────────────────────────────────────────

// il giro comune di `all`, `any`…: `each` si aggancia a ogni promessa, `end` conclude quando non ne manca nessuna
const combine = (C, items, each, end) => {
  const c = $call(caps, C), { promise, resolve, reject } = c, s = { v: [], n: 1, resolve, reject };
  try {
    const f = C.resolve;
    if (typeof f !== "function") throw new T("Promise resolve or reject function is not callable");
    let i = 0;
    for (const x of items) {
      if (end) $put(s.v, i, undefined);
      s.n++;
      each($call(f, C, x), i++, s);
    }
    if (--s.n === 0 && end) end(s);
  } catch (e) {
    $call(reject, undefined, e);
  }
  return promise;
};
// una funzione che vale una volta sola e mette il suo valore al posto `i`
const slot = (s, i, end, once, make) => [
  (v) => {
    if (once.done) return;
    once.done = true;
    $put(s.v, i, make(v));
    if (--s.n === 0) return end(s);
  },
][0];
const allDone = (s) => $call(s.resolve, undefined, s.v);
const noneDone = (s) => {
  const e = new Agg([], "All promises were rejected");
  defineProperty(e, "errors", { value: s.v, writable: true, configurable: true });
  return $call(s.reject, undefined, e);
};
const same = (v) => v;
def(P, {
  all(items) {
    return combine(this, items, (p, i, s) => p.then(slot(s, i, allDone, {}, same), s.reject), allDone);
  },
  allSettled(items) {
    return combine(this, items, (p, i, s) => {
      const once = {};
      p.then(slot(s, i, allDone, once, (value) => ({ status: "fulfilled", value })), slot(s, i, allDone, once, (reason) => ({ status: "rejected", reason })));
    }, allDone);
  },
  any(items) {
    return combine(this, items, (p, i, s) => p.then(s.resolve, slot(s, i, noneDone, {}, same)), noneDone);
  },
  race(items) {
    return combine(this, items, (p, i, s) => p.then(s.resolve, s.reject));
  },
  try(f, ...a) {
    if (!isObj(this)) throw new T("Promise.try called on non-object");
    let v;
    try {
      v = $.apply(f, undefined, a);
    } catch (e) {
      const { promise, reject } = $call(caps, this);
      $call(reject, undefined, e);
      return promise;
    }
    return $call(resolveTo, this, v);
  },
});
def(P.prototype, {
  catch(f) {
    return this.then(undefined, f);
  },
  finally(f) {
    if (!isObj(this)) throw new T("Promise.prototype.finally called on a non-object");
    const C = speciesOf(this, P);
    if (typeof f !== "function") return this.then(f, f);
    return this.then(
      (v) => $call(resolveTo, C, $call(f, undefined)).then(() => v),
      (e) =>
        $call(resolveTo, C, $call(f, undefined)).then(() => {
          throw e;
        }),
    );
  },
});

// da iteratore sincrono ad asincrono (`for await` su un array di promesse)
const follow = (r, o, close) => {
  const c = $call(caps, P), { promise, resolve, reject } = c;
  try {
    const done = !!r.done, v = r.value;
    let p;
    try {
      p = $call(resolveTo, P, v);
    } catch (e) {
      if (!done && close) quit(o, e);
      throw e;
    }
    settled(p, (value) => $call(resolve, undefined, { value, done }), done || !close ? reject : (e) => {
      try {
        shut(o);
      } catch {}
      $call(reject, undefined, e);
    });
  } catch (e) {
    $call(reject, undefined, e);
  }
  return promise;
};
const refuse = (e) => {
  const { promise, reject } = $call(caps, P);
  $call(reject, undefined, e);
  return promise;
};
const asyncFromSync = (o, n) => ({
  next(...a) {
    let r;
    try {
      r = a.length ? $call(n, o, a[0]) : $call(n, o);
      if (!isObj(r)) throw new T(`Iterator result ${show(r)} is not an object`);
    } catch (e) {
      return refuse(e);
    }
    return follow(r, o, true);
  },
  return(...a) {
    let r;
    try {
      const f = o.return;
      if (f === undefined || f === null) return $call(resolveTo, P, { value: a[0], done: true });
      r = a.length ? $call(f, o, a[0]) : $call(f, o);
      if (!isObj(r)) throw new T(show(r) + " is not an object");
    } catch (e) {
      return refuse(e);
    }
    return follow(r, o, false);
  },
  throw(...a) {
    let r;
    try {
      const f = o.throw;
      if (f === undefined || f === null) {
        shut(o);
        throw new T("The iterator does not provide a 'throw' method");
      }
      r = a.length ? $call(f, o, a[0]) : $call(f, o);
      if (!isObj(r)) throw new T(show(r) + " is not an object");
    } catch (e) {
      return refuse(e);
    }
    return follow(r, o, true);
  },
});

// ── Raccolte ────────────────────────────────────────────────────────────────────────────────────

const group = (items, f, make) => {
  if (items === undefined || items === null) throw new T(show(items) + " is not iterable");
  fn(f);
  const m = new M();
  let i = 0;
  for (const x of items) {
    const k = make($call(f, undefined, x, i++)), a = $call(mapGet, m, k);
    if (a) $put(a, a.length, x);
    else $call(mapSet, m, k, [x]);
  }
  return m;
};
def(O, {
  groupBy(items, f) {
    const r = create(null);
    $call(mapEach, group(items, f, key), (v, k) => $put(r, k, v));
    return r;
  },
});
def(M, {
  groupBy(items, f) {
    return group(items, f, same);
  },
});

const setHas = SP.has, setAdd = SP.add, setDel = SP.delete, setValues = SP.values, setNext = new S()[iter]().next, setSize = O.getOwnPropertyDescriptor(SP, "size").get;
const sizeOf = (s) => $call(setSize, s);
// l'altro insieme: basta che abbia `size`, `has` e `keys`
const other = (o) => {
  if (!isObj(o)) throw new T(show(o) + " is not an object");
  const n = +o.size;
  if (n !== n) throw new T("The 'size' property must be a number");
  const size = n - (n % 1 || 0);
  if (size < 0) throw new R(`'${size}' is an invalid size`);
  const has = o.has;
  if (typeof has !== "function") throw new T("The 'has' property must be a function");
  const keys = o.keys;
  if (typeof keys !== "function") throw new T("The 'keys' property must be a function");
  return { o, size, has: (v) => $call(has, o, v), open: () => {
    const it = $call(keys, o);
    if (!isObj(it)) throw new T(show(it) + " is not an object");
    const next = it.next;
    return (f) => {
      for (;;) {
        const r = step(it, next);
        if (r.done) return true;
        if (f(r.value) === false) {
          shut(it);
          return false;
        }
      }
    };
  } };
};
// gli elementi di un insieme nostro, anche mentre cambia; `f` torna false per fermarsi
const eachOf = (s, f) => {
  const it = $call(setValues, s);
  for (;;) {
    const r = $call(setNext, it);
    if (r.done) return true;
    if (f(r.value) === false) return false;
  }
};
const copy = (s) => {
  const r = new S();
  eachOf(s, (v) => {
    $call(setAdd, r, v);
  });
  return r;
};
def(SP, {
  union(b) {
    sizeOf(this);
    const each = other(b).open(), r = copy(this);
    each((v) => {
      $call(setAdd, r, v);
    });
    return r;
  },
  intersection(b) {
    const n = sizeOf(this), r = new S();
    b = other(b);
    if (n <= b.size) {
      eachOf(this, (v) => {
        if (b.has(v)) $call(setAdd, r, v);
      });
    } else {
      b.open()((v) => {
        if ($call(setHas, this, v)) $call(setAdd, r, v);
      });
    }
    return r;
  },
  difference(b) {
    const n = sizeOf(this);
    b = other(b);
    const r = copy(this);
    if (n <= b.size) {
      eachOf(r, (v) => {
        if (b.has(v)) $call(setDel, r, v);
      });
    } else {
      b.open()((v) => {
        $call(setDel, r, v);
      });
    }
    return r;
  },
  symmetricDifference(b) {
    sizeOf(this);
    const each = other(b).open(), r = copy(this);
    each((v) => {
      $call($call(setHas, this, v) ? setDel : setAdd, r, v);
    });
    return r;
  },
  isSubsetOf(b) {
    const n = sizeOf(this);
    b = other(b);
    return n <= b.size && eachOf(this, (v) => !!b.has(v));
  },
  isSupersetOf(b) {
    const n = sizeOf(this);
    b = other(b);
    return n >= b.size && b.open()((v) => $call(setHas, this, v));
  },
  isDisjointFrom(b) {
    const n = sizeOf(this);
    b = other(b);
    return n <= b.size ? eachOf(this, (v) => !b.has(v)) : b.open()((v) => !$call(setHas, this, v));
  },
});

// ── Interfacce comuni del web ───────────────────────────────────────────────────────────────────

const CODES = "IndexSize,,HierarchyRequest,WrongDocument,InvalidCharacter,,NoModificationAllowed,NotFound,NotSupported,InUseAttribute,InvalidState,Syntax,InvalidModification,Namespace,InvalidAccess,,TypeMismatch,Security,Network,Abort,URLMismatch,QuotaExceeded,Timeout,InvalidNodeType,DataClone".split(",");
class DOMException {
  #m;
  #n;
  constructor(message = "", name = "Error") {
    this.#m = `${message}`;
    this.#n = `${name}`;
    defineProperty(this, "stack", { value: new Error(this.#m).stack, writable: true, configurable: true });
  }
  get name() {
    return this.#n;
  }
  get message() {
    return this.#m;
  }
  get code() {
    for (let i = 0; i < CODES.length; i++) if (CODES[i] && CODES[i] + "Error" === this.#n) return i + 1;
    return 0;
  }
}
setPrototypeOf(DOMException.prototype, Error.prototype);
defineProperty(DOMException.prototype, tag, { value: "DOMException", configurable: true });
for (let i = 0; i < CODES.length; i++) {
  if (!CODES[i]) continue;
  // InvalidNodeType diventa INVALID_NODE_TYPE_ERR
  const k = CODES[i].replace(/([a-z])([A-Z])/g, "$1_$2").toUpperCase() + "_ERR", d = { value: i + 1, enumerable: true };
  defineProperty(DOMException, k, d);
  defineProperty(DOMException.prototype, k, d);
}
defineProperty(G, "DOMException", { value: DOMException, writable: true, configurable: true });
const domError = (name, msg) => new DOMException(msg, name);

const ERR = { Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError }, hasOwn = O.prototype.hasOwnProperty, viewCopy = ArrayBuffer.prototype.slice, empty = ArrayBuffer.prototype.transfer;
const timeOf = Date.prototype.getTime, valueOf = O.prototype.valueOf;
const copyOf = (v, seen) => {
  if (typeof v === "symbol" || typeof v === "function") throw domError("DataCloneError", `Failed to execute 'structuredClone' on 'Window': ${show(v)} could not be cloned.`);
  if (!isObj(v)) return v;
  const old = $call(mapGet, seen, v);
  if (old) return old;
  const keep = (r) => ($call(mapSet, seen, v, r), r);
  let r;
  switch (kind(v)) {
    case "Array":
      r = keep([]);
      r.length = v.length;
      break;
    case "Date":
      return keep(new Date($call(timeOf, v)));
    case "RegExp":
      return keep(new RegExp(v.source, v.flags));
    case "Prim":
      return keep(O($.prim(v)));
    case "ArrayBuffer":
      return keep($call(viewCopy, v, 0));
    case "TypedArray":
      r = copyOf(v.buffer, seen);
      return keep(new v.constructor(r, v.byteOffset, v.length));
    case "DataView":
      r = copyOf(v.buffer, seen);
      return keep(new DataView(r, v.byteOffset, v.byteLength));
    case "Map": {
      r = keep(new M());
      const all = [];
      $call(mapEach, v, (x, k) => $put(all, all.length, { k, x }));
      for (let i = 0; i < all.length; i++) $call(mapSet, r, copyOf(all[i].k, seen), copyOf(all[i].x, seen));
      return r;
    }
    case "Set": {
      r = keep(new S());
      const s = copy(v);
      eachOf(s, (x) => {
        $call(setAdd, r, copyOf(x, seen));
      });
      return r;
    }
    case "Error": {
      const C = $call(hasOwn, ERR, v.name) ? ERR[v.name] : Error;
      r = keep(new C(v.message));
      if (v.stack !== undefined) r.stack = `${v.stack}`;
      if ($call(hasOwn, v, "cause")) defineProperty(r, "cause", { value: copyOf(v.cause, seen), writable: true, configurable: true });
      return r;
    }
    case "Object":
      r = keep({});
      break;
    default:
      throw domError("DataCloneError", `Failed to execute 'structuredClone' on 'Window': ${show(v).replace(/^#<(.*)>$/, "$1 object")} could not be cloned.`);
  }
  // quanti elementi di fila, poi le altre chiavi
  const ks = $.names(v);
  for (let i = 0; i < ks[0]; i++) if (i in v) $put(r, i, copyOf(v[i], seen));
  for (let i = 1; i < ks.length; i++) $put(r, ks[i], copyOf(v[ks[i]], seen));
  return r;
};

const since = () => now() - $.origin();
const marks = [];
class PerformanceEntry {
  constructor(v) {
    for (const k in v) this[k] = v[k];
  }
  toJSON() {
    return { ...this };
  }
}
class PerformanceMark extends PerformanceEntry {
  constructor(name, o) {
    super({ name: `${name}`, entryType: "mark", startTime: o?.startTime ?? since(), duration: 0, detail: o?.detail ?? null });
  }
}
class PerformanceMeasure extends PerformanceEntry {}
class PerformanceResourceTiming extends PerformanceEntry {}
class PerformanceNavigationTiming extends PerformanceResourceTiming {}
for (const value of [PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceResourceTiming, PerformanceNavigationTiming]) defineProperty(G, value.name, { value, writable: true, configurable: true });
const noted = (e) => {
  marks.push(e);
  return e;
};
const forget = (type) => (name) => {
  for (let i = marks.length; i-- > 0;) if (marks[i].entryType === type && (name === undefined || marks[i].name === `${name}`)) marks.splice(i, 1);
};
/** I momenti del caricamento della pagina, contati da `from`. */
const loading = (from, born) => {
  const r = {}, [read, a, b, c, d] = $.times().map((t) => t && t - from);
  for (const k of ["fetchStart", "domainLookupStart", "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart", "requestStart", "responseStart", "responseEnd"]) r[k] = born;
  for (const k of ["redirectStart", "redirectEnd", "unloadEventStart", "unloadEventEnd"]) r[k] = 0;
  return { ...r, domInteractive: read, domContentLoadedEventStart: a, domContentLoadedEventEnd: b, domComplete: c, loadEventStart: c, loadEventEnd: d };
};
const opening = () => {
  const t = loading($.origin(), 0.1);
  return new PerformanceNavigationTiming({ name: G.location?.href, entryType: "navigation", startTime: 0, duration: t.loadEventEnd, initiatorType: "navigation", type: "navigate", nextHopProtocol: "h2", redirectCount: 0, workerStart: 0, activationStart: 0, serverTiming: [], ...t });
};
const entries = () => [...G.document ? [opening()] : [], ...marks];
const at = (k, def) => {
  if (typeof k === "number") return k;
  for (let i = marks.length - 1; i >= 0; i--) if (marks[i].name === k) return marks[i].startTime;
  return def;
};
const shared = {
  structuredClone(v, o = undefined) {
    if (arguments.length === 0) throw new T("structuredClone requires at least 1 argument");
    const t = o?.transfer === undefined ? [] : list(o.transfer);
    for (let i = 0; i < t.length; i++) if (kind(t[i]) !== "ArrayBuffer" || t[i].detached) throw domError("DataCloneError", `Value at index ${i} does not have a transferable type.`);
    const r = copyOf(v, new M());
    for (let i = 0; i < t.length; i++) $call(empty, t[i], 0);
    return r;
  },
  reportError(e) {
    $.report(e);
  },
};
for (const k in shared) defineProperty(G, k, { value: shared[k], writable: true, enumerable: true, configurable: true });
defineProperty(G, "performance", { writable: true, enumerable: true, configurable: true, value: def({}, {
  get timeOrigin() {
    return $.origin();
  },
  now: since,
  mark: (name, o) => noted(new PerformanceMark(name, o)),
  measure(name, a, b) {
    const o = isObj(a) ? a : { start: a, end: b }, startTime = at(o.start, 0), to = at(o.end, since());
    return noted(new PerformanceMeasure({ name: `${name}`, entryType: "measure", startTime, duration: o.duration ?? to - startTime, detail: o.detail ?? null }));
  },
  get timing() {
    const o = $.origin();
    return { navigationStart: o, domLoading: o, ...loading(0, o), toJSON() { return { ...this }; } };
  },
  navigation: { type: 0, redirectCount: 0 },
  getEntries: entries,
  getEntriesByType: (t) => entries().filter((e) => e.entryType === t),
  getEntriesByName: (n) => entries().filter((e) => e.name === n),
  clearMarks: forget("mark"),
  clearMeasures: forget("measure"),
  clearResourceTimings() {},
  setResourceTimingBufferSize() {},
  toJSON: () => ({ timeOrigin: $.origin() }),
}) });

// date e numeri nelle lingue del mondo: si caricano la prima volta che servono
let words;
const intl = () => words || (words = load());
defineProperty(G, "Intl", {
  get() {
    const value = intl().Intl;
    defineProperty(G, "Intl", { value, writable: true, configurable: true });
    return value;
  },
  set(value) {
    defineProperty(G, "Intl", { value, writable: true, configurable: true });
  },
  configurable: true,
});
const numberOf = Number.prototype.valueOf, bigOf = BigInt.prototype.valueOf;
def(Number.prototype, {
  toLocaleString(l = undefined, o = undefined) {
    return intl().number($call(numberOf, this), l, o);
  },
});
def(BigInt.prototype, {
  toLocaleString(l = undefined, o = undefined) {
    return intl().number($call(bigOf, this), l, o);
  },
});
def(Date.prototype, {
  toLocaleString(l = undefined, o = undefined) {
    return intl().date($call(timeOf, this), l, o, "dt");
  },
  toLocaleDateString(l = undefined, o = undefined) {
    return intl().date($call(timeOf, this), l, o, "d");
  },
  toLocaleTimeString(l = undefined, o = undefined) {
    return intl().date($call(timeOf, this), l, o, "t");
  },
});

return { asyncFromSync, awaitDone: async (value) => ({ value: await value, done: true }), domError };
})
