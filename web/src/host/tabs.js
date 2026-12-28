// Fra una scheda e l'altra dello stesso sito: canali, l'evento `storage`, le serrature; e quanto posto ha il sito.
// Chi c'è e chi aspetta lo sa `common.rs`.
(($) => {
"use strict";
const { give, emit, ons, read, task, Promise: P, DOMException } = ($.use(1), $);
const T = TypeError, EventTarget = $.face("EventTarget").constructor, NEW = {};
/** Le classi nascono solo da qui. */
const own = (k, C) => {
  if (k !== NEW) throw new T(`Failed to construct '${C.name}': Illegal constructor`);
};

// ── Canali ──────────────────────────────────────────────────────────────────────────────────────

/** Chi ascolta in questa pagina, per nome. Per le altre pagine un canale è la stanza `b` + nome; `s` è `localStorage`. */
const rooms = new Map();
const tell = (name, b, from) => {
  const v = rooms.get(name) ?? [];
  for (const c of v) if (c !== from) task(() => v.has(c) && emit(c, "MessageEvent", "message", { data: $.unpack(b, []), origin: location.origin, lastEventId: "", source: null, ports: [] }, 0));
};
class BroadcastChannel extends EventTarget {
  constructor(name) {
    if (!arguments.length) throw new T("Failed to construct 'BroadcastChannel': 1 argument required, but only 0 present.");
    super();
    name = `${name}`;
    read(this, { name });
    if (!rooms.has(name)) {
      rooms.set(name, new Set());
      $.roomJoin("b" + name, true);
    }
    rooms.get(name).add(this);
  }
  postMessage(data) {
    const w = "Failed to execute 'postMessage' on 'BroadcastChannel'", { name } = this;
    if (!rooms.get(name)?.has(this)) throw new DOMException(`${w}: Channel is closed`, "InvalidStateError");
    const b = $.pack(data, [], [], w);
    tell(name, b, this);
    $.roomPost("b" + name, b);
  }
  close() {
    const v = rooms.get(this.name);
    if (!v?.delete(this) || v.size) return;
    rooms.delete(this.name);
    $.roomJoin("b" + this.name, false);
  }
}
ons(BroadcastChannel.prototype, "message messageerror");

// ── Serrature ───────────────────────────────────────────────────────────────────────────────────

class Lock {
  constructor(k, name, mode) {
    own(k, Lock);
    read(this, { name, mode });
  }
}
/** Le serrature chieste da questa pagina, per numero: che cosa fare quando sono sue, e quando gliele tolgono. */
const claims = new Map(), GONE = -2;
class LockManager {
  constructor(k) {
    own(k, LockManager);
  }
  request(name, o, f) {
    const w = "Failed to execute 'request' on 'LockManager': ", no = (t) => {
      throw new DOMException(w + t, "NotSupportedError");
    };
    if (arguments.length < 3) [o, f] = [{}, o];
    return new P((ok, bad) => {
      if (arguments.length < 2) throw new T(`${w}2 arguments required, but only ${arguments.length} present.`);
      name = `${name}`;
      const { mode = "exclusive", ifAvailable, steal, signal } = o ?? {};
      if (mode !== "exclusive" && mode !== "shared") throw new T(`${w}Failed to read the 'mode' property from 'LockOptions': The provided value '${mode}' is not a valid enum value of type LockMode.`);
      if (typeof f !== "function") throw new T(`${w}parameter ${arguments.length < 3 ? 2 : 3} is not of type 'Function'.`);
      if (name[0] === "-") no("Names cannot start with '-'.");
      if (steal && ifAvailable) no("The 'steal' and 'ifAvailable' options cannot be used together.");
      if (steal && mode !== "exclusive") no("The 'steal' option may only be used with 'exclusive' locks.");
      if (signal && steal) no("The 'signal' and 'steal' options cannot be used together.");
      if (signal && ifAvailable) no("The 'signal' and 'ifAvailable' options cannot be used together.");
      signal?.throwIfAborted();
      const id = $.lockAsk(name, mode === "shared", !!steal);
      const leave = () => {
        claims.delete(id);
        $.idbEnd(id, true);
      };
      const run = async (lock) => f(lock), mine = $.idbFree(id);
      if (ifAvailable && !mine) {
        leave();
        return task(() => run(null).then(ok, bad));
      }
      const stop = () => {
        leave();
        bad(signal.reason);
      };
      signal?.addEventListener("abort", stop, { once: true });
      claims.set(id, {
        give: () => task(() => {
          if (!claims.has(id)) return;
          signal?.removeEventListener("abort", stop);
          run(new Lock(NEW, name, mode)).finally(leave).then(ok, bad);
        }),
        lose() {
          claims.delete(id);
          bad(new DOMException("Lock broken by another request with the 'steal' option.", "AbortError"));
        },
      });
      if (mine) claims.get(id).give();
    });
  }
  async query() {
    // risponde dopo chi ha chiesto prima
    await new P((ok) => task(ok));
    const v = $.lockList(), r = { held: [], pending: [] };
    for (let i = 0; i < v.length; i += 4) r[v[i + 3] ? "held" : "pending"].push({ clientId: v[i + 2], mode: v[i + 1] ? "shared" : "exclusive", name: v[i] });
    return r;
  }
}

class StorageManager {
  constructor(k) {
    own(k, StorageManager);
  }
  async estimate() {
    const [usage, quota] = $.usage();
    return { quota, usage, usageDetails: {} };
  }
  async persist() {
    return $.usage()[2];
  }
  async persisted() {
    return $.usage()[2];
  }
}

$.locks = new LockManager(NEW);
$.depot = new StorageManager(NEW);
give({ BroadcastChannel, Lock, LockManager, StorageManager });
return {
  /** È arrivata posta, o si è liberato qualcosa: le note di `common.rs`. */
  tabNews(notes) {
    const p = $.roomMail();
    for (let i = 0; i < p.length; i += 2) {
      if (p[i] !== "s") {
        tell(p[i].slice(1), p[i + 1]);
        continue;
      }
      const [key, oldValue, newValue, url] = $.unpack(p[i + 1], []);
      task(emit, globalThis, "StorageEvent", "storage", { key, oldValue, newValue, url, storageArea: localStorage }, 0);
    }
    for (let i = 0; i < notes.length; i += 3) claims.get(notes[i])?.[notes[i + 1] === GONE ? "lose" : "give"]();
  },
};
})
