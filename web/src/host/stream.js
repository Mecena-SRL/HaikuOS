// I flussi: chi produce mette pezzi in coda (`ReadableStream`), chi consuma li scrive (`WritableStream`), e chi fa le
// due cose (`TransformStream`).
(($) => {
"use strict";
const { give, Promise: P } = $;
const { defineProperty, assign } = Object, T = TypeError, quiet = (p) => (p.catch(() => {}), p), none = () => {};
const sizeOf = (s) => (typeof s?.size === "function" ? s.size : () => 1);

// ── Lettura ─────────────────────────────────────────────────────────────────────────────────────

/** Il lato nascosto di un flusso: coda, chi aspetta, com'è finito. */
const ins = new WeakMap();
const closeRead = (s) => {
  s.state = "closed";
  for (const w of s.wait.splice(0)) w.resolve({ value: undefined, done: true });
  s.reader?.resolve(undefined);
};
const failRead = (s, e) => {
  if (s.state !== "readable") return;
  assign(s, { state: "errored", error: e, queue: [], total: 0 });
  for (const w of s.wait.splice(0)) w.reject(e);
  s.reader?.reject(e);
};
/** Chiede altri pezzi finché la coda ha posto, o finché qualcuno aspetta. */
const pull = (s) => {
  if (s.state !== "readable" || s.closing || !s.started || !s.src.pull || !(s.wait.length || s.total < s.mark)) return;
  if (s.pulling) {
    s.again = true;
    return;
  }
  s.pulling = true;
  P.resolve().then(() => s.src.pull(s.ctl)).then(() => {
    s.pulling = false;
    if (s.again) {
      s.again = false;
      pull(s);
    }
  }, (e) => failRead(s, e));
};
const take = (s) => {
  s.used = true;
  if (s.queue.length) {
    const { v, n } = s.queue.shift();
    s.total -= n;
    if (s.closing && !s.queue.length) closeRead(s);
    else pull(s);
    return P.resolve({ value: v, done: false });
  }
  if (s.state === "closed") return P.resolve({ value: undefined, done: true });
  if (s.state === "errored") return P.reject(s.error);
  const w = P.withResolvers();
  s.wait.push(w);
  pull(s);
  return w.promise;
};
const cancel = async (s, why) => {
  s.used = true;
  if (s.state === "errored") throw s.error;
  if (s.state === "closed") return;
  assign(s, { queue: [], total: 0 });
  closeRead(s);
  await s.src.cancel?.(why);
};
class ReadableStreamDefaultController {
  #s;
  constructor(s) {
    this.#s = s;
  }
  get desiredSize() {
    const s = this.#s;
    return s.state === "errored" ? null : s.state === "closed" ? 0 : s.mark - s.total;
  }
  get byobRequest() {
    return null;
  }
  enqueue(v) {
    const s = this.#s;
    if (s.state !== "readable" || s.closing) throw new T("Failed to execute 'enqueue' on 'ReadableStreamDefaultController': Cannot enqueue a chunk into a closed readable stream");
    if (s.wait.length) s.wait.shift().resolve({ value: v, done: false });
    else {
      const n = s.size(v);
      s.queue.push({ v, n });
      s.total += n;
    }
    pull(s);
  }
  close() {
    const s = this.#s;
    if (s.state !== "readable" || s.closing) throw new T("Failed to execute 'close' on 'ReadableStreamDefaultController': Cannot close a readable stream that has already been requested to be closed");
    if (s.queue.length) s.closing = true;
    else closeRead(s);
  }
  error(e) {
    failRead(this.#s, e);
  }
}
class ReadableStreamDefaultReader {
  #s;
  #end = P.withResolvers();
  constructor(stream) {
    const s = ins.get(stream);
    if (s.reader) throw new T("Failed to construct 'ReadableStreamDefaultReader': ReadableStreamDefaultReader constructor can only accept readable streams that are not yet locked to a reader");
    this.#s = s;
    s.reader = this.#end;
    quiet(this.#end.promise);
    if (s.state === "closed") this.#end.resolve(undefined);
    if (s.state === "errored") this.#end.reject(s.error);
  }
  get closed() {
    return this.#end.promise;
  }
  read(into) {
    if (!this.#s) return P.reject(new T("This readable stream reader has been released and cannot be used to read from its previous owner stream"));
    const r = take(this.#s);
    // chi legge con un suo buffer (`byob`) riceve i byte lì dentro
    return into === undefined ? r : r.then(({ value, done }) => {
      if (done) return { value: into.subarray(0, 0), done };
      const b = $.view(value), n = Math.min(b.length, into.byteLength);
      new Uint8Array(into.buffer, into.byteOffset, into.byteLength).set(b.subarray(0, n));
      if (n < b.length) {
        this.#s.queue.unshift({ v: b.subarray(n), n: b.length - n });
        this.#s.total += b.length - n;
      }
      return { value: new into.constructor(into.buffer, into.byteOffset, n / (into.BYTES_PER_ELEMENT ?? 1)), done };
    });
  }
  async cancel(why) {
    if (this.#s) await cancel(this.#s, why);
  }
  releaseLock() {
    const s = this.#s;
    if (!s) return;
    this.#s = null;
    s.reader = null;
    const e = new T("Releasing Default reader");
    for (const w of s.wait.splice(0)) w.reject(e);
    this.#end.reject(e);
    this.#end = P.withResolvers();
    quiet(this.#end.promise);
    this.#end.reject(e);
  }
}
class ReadableStream {
  constructor(src = {}, plan = {}) {
    const s = { src: src ?? {}, queue: [], total: 0, wait: [], state: "readable", reader: null, size: src?.type === "bytes" ? (v) => v.byteLength : sizeOf(plan), mark: plan?.highWaterMark ?? (src?.type === "bytes" ? 0 : 1), started: false };
    ins.set(this, s);
    s.ctl = new ReadableStreamDefaultController(s);
    const r = s.src.start?.(s.ctl);
    P.resolve(r).then(() => {
      s.started = true;
      pull(s);
    }, (e) => failRead(s, e));
  }
  get locked() {
    return !!ins.get(this).reader;
  }
  getReader() {
    return new ReadableStreamDefaultReader(this);
  }
  async cancel(why) {
    if (this.locked) throw new T("Failed to execute 'cancel' on 'ReadableStream': Cannot cancel a locked stream");
    await cancel(ins.get(this), why);
  }
  async pipeTo(to, o) {
    const r = this.getReader(), w = to.getWriter(), stop = () => {
      const e = o.signal.reason;
      if (!o.preventAbort) quiet(w.abort(e));
      if (!o.preventCancel) quiet(r.cancel(e));
    };
    if (o?.signal?.aborted) stop();
    else o?.signal?.addEventListener("abort", stop, { once: true });
    try {
      for (;;) {
        await w.ready;
        const { value, done } = await r.read();
        if (o?.signal?.aborted) throw o.signal.reason;
        if (done) break;
        quiet(w.write(value));
      }
      if (!o?.preventClose) await w.close();
    } catch (e) {
      if (ins.get(this).state === "errored") {
        if (!o?.preventAbort) await quiet(w.abort(e));
      } else if (!o?.preventCancel) await quiet(r.cancel(e));
      throw e;
    } finally {
      o?.signal?.removeEventListener("abort", stop);
      r.releaseLock();
      w.releaseLock();
    }
  }
  pipeThrough(t, o) {
    quiet(this.pipeTo(t.writable, o));
    return t.readable;
  }
  tee() {
    const r = this.getReader(), c = [], off = [false, false], why = [];
    let end;
    const over = new P((ok) => (end = ok)), next = async () => {
      const { value, done } = await r.read();
      for (const i of [0, 1]) if (!off[i]) done ? c[i].close() : c[i].enqueue(value);
    };
    const side = (i) => new ReadableStream({
      start: (x) => void (c[i] = x),
      pull: next,
      cancel(e) {
        off[i] = true;
        why[i] = e;
        if (off[1 - i]) end(r.cancel(why));
        return over;
      },
    }, { highWaterMark: 0 });
    r.closed.catch((e) => c.forEach((x) => x.error(e)));
    return [side(0), side(1)];
  }
  async *values(o) {
    const r = this.getReader();
    let open = true;
    try {
      for (;;) {
        const { value, done } = await r.read();
        if (done) {
          open = false;
          return;
        }
        yield value;
      }
    } finally {
      if (open && !o?.preventCancel) await r.cancel();
      r.releaseLock();
    }
  }
  static from(v) {
    const i = v[Symbol.asyncIterator]?.() ?? v[Symbol.iterator]();
    return new ReadableStream({
      async pull(c) {
        const { value, done } = await i.next();
        if (done) c.close();
        else c.enqueue(await value);
      },
      async cancel(e) {
        await i.return?.(e);
      },
    }, { highWaterMark: 0 });
  }
}
defineProperty(ReadableStream.prototype, Symbol.asyncIterator, { value: ReadableStream.prototype.values, writable: true, configurable: true });

// ── Scrittura ───────────────────────────────────────────────────────────────────────────────────

const outs = new WeakMap();
const failWrite = (s, e) => {
  if (s.state === "closed" || s.state === "errored") return;
  s.state = "errored";
  s.error = e;
  for (const j of s.queue.splice(0)) j.done.reject(e);
  s.writer?.ready.reject(e);
  s.writer?.closed.reject(e);
};
/** Scrive un pezzo alla volta, nell'ordine in cui sono arrivati. */
const drain = async (s) => {
  if (s.busy || !s.started) return;
  s.busy = true;
  while (s.queue.length && s.state !== "errored") {
    const j = s.queue[0];
    try {
      if (j.end) await s.dst.close?.();
      else await s.dst.write?.(j.v, s.ctl);
      s.queue.shift();
      s.total -= j.n;
      j.done.resolve(undefined);
      if (j.end) {
        s.state = "closed";
        s.writer?.closed.resolve(undefined);
      } else if (s.mark > s.total) s.writer?.ready.resolve(undefined);
    } catch (e) {
      failWrite(s, e);
    }
  }
  s.busy = false;
};
class WritableStreamDefaultController {
  #s;
  constructor(s) {
    this.#s = s;
  }
  get signal() {
    return (this.#s.halt ??= new AbortController()).signal;
  }
  error(e) {
    failWrite(this.#s, e);
  }
}
class WritableStreamDefaultWriter {
  #s;
  #w = { ready: P.withResolvers(), closed: P.withResolvers() };
  constructor(stream) {
    const s = outs.get(stream);
    if (s.writer) throw new T("Failed to construct 'WritableStreamDefaultWriter': Cannot create writer when WritableStream is locked");
    this.#s = s;
    s.writer = this.#w;
    quiet(this.#w.ready.promise);
    quiet(this.#w.closed.promise);
    if (s.state === "errored") {
      this.#w.ready.reject(s.error);
      this.#w.closed.reject(s.error);
    } else {
      if (s.mark > s.total) this.#w.ready.resolve(undefined);
      if (s.state === "closed") this.#w.closed.resolve(undefined);
    }
  }
  get ready() {
    return this.#w.ready.promise;
  }
  get closed() {
    return this.#w.closed.promise;
  }
  get desiredSize() {
    const s = this.#s;
    return s.state === "errored" ? null : s.state === "closed" ? 0 : s.mark - s.total;
  }
  #put(v, n, end) {
    const s = this.#s;
    if (!s) return P.reject(new T("This writable stream writer has been released"));
    if (s.state === "errored") return P.reject(s.error);
    if (s.state !== "writable" || s.ending) return P.reject(new T("Cannot write to a closing writable stream"));
    const done = P.withResolvers();
    s.queue.push({ v, n, end, done });
    s.total += n;
    s.ending = end;
    if (s.mark <= s.total && !end) {
      this.#w.ready = P.withResolvers();
      quiet(this.#w.ready.promise);
    }
    drain(s);
    return done.promise;
  }
  write(v) {
    return this.#put(v, this.#s?.size(v), false);
  }
  close() {
    return this.#put(undefined, 0, true);
  }
  abort(e) {
    return stopWrite(this.#s, e);
  }
  releaseLock() {
    if (this.#s) this.#s.writer = null;
    this.#s = null;
  }
}
const stopWrite = async (s, e) => {
  if (s.state !== "writable") return;
  failWrite(s, e);
  s.halt?.abort(e);
  await s.dst.abort?.(e);
};
class WritableStream {
  constructor(dst = {}, plan = {}) {
    const s = { dst: dst ?? {}, queue: [], total: 0, state: "writable", writer: null, size: sizeOf(plan), mark: plan?.highWaterMark ?? 1, started: false };
    outs.set(this, s);
    s.ctl = new WritableStreamDefaultController(s);
    P.resolve(s.dst.start?.(s.ctl)).then(() => {
      s.started = true;
      drain(s);
    }, (e) => failWrite(s, e));
  }
  get locked() {
    return !!outs.get(this).writer;
  }
  getWriter() {
    return new WritableStreamDefaultWriter(this);
  }
  async close() {
    const w = this.getWriter(), r = w.close();
    w.releaseLock();
    await r;
  }
  async abort(e) {
    if (this.locked) throw new T("Failed to execute 'abort' on 'WritableStream': Cannot abort a stream that already has a writer");
    await stopWrite(outs.get(this), e);
  }
}
class TransformStreamDefaultController {
  #c;
  #end;
  constructor(c, end) {
    this.#c = c;
    this.#end = end;
  }
  get desiredSize() {
    return this.#c.desiredSize;
  }
  enqueue(v) {
    this.#c.enqueue(v);
  }
  error(e) {
    this.#c.error(e);
    this.#end(e);
  }
  terminate() {
    this.#c.close();
    this.#end(new T("The transform stream has been terminated"));
  }
}
class TransformStream {
  constructor(t = {}, put, get = { highWaterMark: 0 }) {
    t ??= {};
    let c, room = P.withResolvers();
    this.readable = new ReadableStream({
      start: (x) => void (c = x),
      pull: () => room.resolve(undefined),
      cancel: (e) => (failWrite(outs.get(this.writable), e), t.cancel?.(e)),
    }, get);
    const ctl = new TransformStreamDefaultController(c, (e) => failWrite(outs.get(this.writable), e));
    this.writable = new WritableStream({
      start: () => t.start?.(ctl),
      async write(v) {
        // aspetta che di là qualcuno legga: così chi scrive non corre avanti
        if (c.desiredSize <= 0) {
          room = P.withResolvers();
          if (!ins.get(this.of).wait.length) await room.promise;
        }
        try {
          await (t.transform ? t.transform(v, ctl) : ctl.enqueue(v));
        } catch (e) {
          c.error(e);
          throw e;
        }
      },
      async close() {
        await t.flush?.(ctl);
        if (ins.get(this.of).state === "readable") c.close();
      },
      abort: (e) => c.error(e),
      of: this.readable,
    }, put);
  }
}
/** Chi traduce fra testo e byte. */
const coder = (make) => class {
  constructor(...a) {
    const t = new TransformStream(make(...a));
    this.readable = t.readable;
    this.writable = t.writable;
  }
};
const TextEncoderStream = coder(() => ({ transform: (s, c) => `${s}` && c.enqueue($.encode(`${s}`)) }));
const TextDecoderStream = coder((label, o) => {
  const d = new TextDecoder(label, o), put = (c, s) => s && c.enqueue(s);
  return { transform: (b, c) => put(c, d.decode(b, { stream: true })), flush: (c) => put(c, d.decode()) };
});
class CountQueuingStrategy {
  constructor({ highWaterMark }) {
    this.highWaterMark = highWaterMark;
  }
  size() {
    return 1;
  }
}
class ByteLengthQueuingStrategy extends CountQueuingStrategy {
  size(v) {
    return v.byteLength;
  }
}

give({ ReadableStream, ReadableStreamDefaultReader, ReadableStreamDefaultController, WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStream, TransformStreamDefaultController, TextEncoderStream, TextDecoderStream, CountQueuingStrategy, ByteLengthQueuingStrategy });

/** Un flusso con quei byte dentro. */
$.streamOf = (b) => new ReadableStream({
  start(c) {
    if (b.length) c.enqueue(b.slice());
    c.close();
  },
});
/** Tutti i byte di un flusso. */
$.drain = async (s) => {
  const v = [];
  for await (const x of s) {
    if (!ArrayBuffer.isView(x)) throw new T("Received non-Uint8Array chunk");
    v.push($.view(x));
  }
  return $.concat(v);
};
$.disturbed = (s) => !!s && ins.get(s).used === true;
return {};
})
