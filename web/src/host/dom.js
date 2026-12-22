// Pezzi del documento scritti in JavaScript: riquadri e matrici, `Range` e selezione, chi percorre l'albero,
// documenti letti da un testo, animazioni chieste dagli script.
(($) => {
"use strict";
const { give, emit, ons, task, Promise: P, DOMException } = $;
const { defineProperty, keys, assign, freeze, setPrototypeOf } = Object, iter = Symbol.iterator, T = TypeError, W = globalThis, EventTarget = $.face("EventTarget").constructor, Fragment = $.face("DocumentFragment").constructor;
const read = (o, all) => {
  for (const k of keys(all)) defineProperty(o, k, { get: typeof all[k] === "function" ? all[k] : () => all[k], enumerable: true, configurable: true });
  return o;
};

// ── Riquadri, punti, matrici ────────────────────────────────────────────────────────────────────

class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) {
    this.x = x;
    this.y = y;
    this.width = width;
    this.height = height;
  }
  get left() {
    return Math.min(this.x, this.x + this.width);
  }
  get top() {
    return Math.min(this.y, this.y + this.height);
  }
  get right() {
    return Math.max(this.x, this.x + this.width);
  }
  get bottom() {
    return Math.max(this.y, this.y + this.height);
  }
  toJSON() {
    const { x, y, width, height, top, right, bottom, left } = this;
    return { x, y, width, height, top, right, bottom, left };
  }
  static fromRect(o = {}) {
    return new this(o.x, o.y, o.width, o.height);
  }
}
class DOMRect extends DOMRectReadOnly {}
$.rect = (x, y, w, h) => new DOMRect(x, y, w, h);

class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) {
    assign(this, { x, y, z, w });
  }
  matrixTransform(m) {
    return new DOMMatrix(m).transformPoint(this);
  }
  toJSON() {
    return { x: this.x, y: this.y, z: this.z, w: this.w };
  }
  static fromPoint(o = {}) {
    return new this(o.x, o.y, o.z, o.w);
  }
}
class DOMPoint extends DOMPointReadOnly {}

/** Le sedici caselle, per colonne; `a…f` sono quelle del piano. */
const CELLS = [];
for (let i = 1; i < 5; i++) for (let j = 1; j < 5; j++) CELLS.push(`m${i}${j}`);
const FLAT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 }, ONE = freeze([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
const times = (a, b) => {
  const r = [];
  for (let c = 0; c < 4; c++) for (let i = 0; i < 4; i++) r.push(a[i] * b[c * 4] + a[4 + i] * b[c * 4 + 1] + a[8 + i] * b[c * 4 + 2] + a[12 + i] * b[c * 4 + 3]);
  return r;
};
const plane = (a, b, c, d, e, f) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1];
const angle = (s) => parseFloat(s) * (/rad$/.test(s) ? 180 / Math.PI : /turn$/.test(s) ? 360 : /grad$/.test(s) ? 0.9 : 1);
class DOMMatrixReadOnly {
  constructor(v) {
    let m = [...ONE];
    if (typeof v === "string") m = readMatrix(v);
    else if (v instanceof DOMMatrixReadOnly) m = v._m;
    else if (v?.length === 6) m = plane(...v);
    else if (v?.length === 16) m = [...v];
    else if (v && typeof v === "object") m = plane(v.a ?? v.m11 ?? 1, v.b ?? v.m12 ?? 0, v.c ?? v.m21 ?? 0, v.d ?? v.m22 ?? 1, v.e ?? v.m41 ?? 0, v.f ?? v.m42 ?? 0);
    defineProperty(this, "_m", { value: m.map(Number), writable: true });
  }
  static {
    const cell = (k, i) => defineProperty(this.prototype, k, { get() { return this._m[i]; }, set(v) { this._m[i] = +v; }, enumerable: true, configurable: true });
    CELLS.forEach(cell);
    for (const k of keys(FLAT)) cell(k, FLAT[k]);
  }
  get is2D() {
    return [2, 3, 6, 7, 8, 9, 11, 14].every((i) => !this._m[i]) && this._m[10] === 1 && this._m[15] === 1;
  }
  get isIdentity() {
    return this._m.every((v, i) => v === ONE[i]);
  }
  #by(m) {
    const r = new DOMMatrix();
    r._m = times(this._m, m);
    return r;
  }
  multiply(o) {
    return this.#by(new DOMMatrix(o)._m);
  }
  translate(x = 0, y = 0, z = 0) {
    return this.#by([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1]);
  }
  scale(x = 1, y = x, z = 1, a = 0, b = 0) {
    const r = this.translate(a, b).#by([x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1]);
    return a || b ? r.translate(-a, -b) : r;
  }
  rotate(x = 0, y, z) {
    if (y === undefined && z === undefined) return this.rotateAxisAngle(0, 0, 1, x);
    return this.rotateAxisAngle(0, 0, 1, z ?? 0).rotateAxisAngle(0, 1, 0, y ?? 0).rotateAxisAngle(1, 0, 0, x);
  }
  rotateAxisAngle(x = 0, y = 0, z = 0, deg = 0) {
    // gli angoli retti tornano esatti
    const n = Math.hypot(x, y, z) || 1, r = (deg * Math.PI) / 180, k = (((deg / 90) % 4) + 4) % 4, right = Number.isInteger(k);
    const s = right ? [0, 1, 0, -1][k] : Math.sin(r), c = right ? [1, 0, -1, 0][k] : Math.cos(r), t = 1 - c;
    x /= n;
    y /= n;
    z /= n;
    return this.#by([t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0, t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0, t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0, 0, 0, 0, 1]);
  }
  skewX(deg = 0) {
    return this.#by(plane(1, 0, Math.tan((deg * Math.PI) / 180), 1, 0, 0));
  }
  skewY(deg = 0) {
    return this.#by(plane(1, Math.tan((deg * Math.PI) / 180), 0, 1, 0, 0));
  }
  flipX() {
    return this.scale(-1, 1);
  }
  flipY() {
    return this.scale(1, -1);
  }
  inverse() {
    // Gauss-Jordan sulle righe della matrice affiancata a quella identica
    const a = [0, 1, 2, 3].map((i) => [0, 1, 2, 3].map((j) => this._m[j * 4 + i]).concat([0, 1, 2, 3].map((j) => +(i === j)))), r = new DOMMatrix();
    for (let i = 0; i < 4; i++) {
      let p = i;
      for (let k = i + 1; k < 4; k++) if (Math.abs(a[k][i]) > Math.abs(a[p][i])) p = k;
      if (!a[p][i]) {
        r._m = Array(16).fill(NaN);
        return r;
      }
      [a[i], a[p]] = [a[p], a[i]];
      const d = a[i][i];
      a[i] = a[i].map((v) => v / d);
      for (let k = 0; k < 4; k++) {
        const f = a[k][i];
        if (k !== i && f) a[k] = a[k].map((v, j) => v - f * a[i][j]);
      }
    }
    r._m = r._m.map((_, i) => a[i % 4][4 + (i >> 2)]);
    return r;
  }
  transformPoint(p = {}) {
    const v = [p.x ?? 0, p.y ?? 0, p.z ?? 0, p.w ?? 1], at = (i) => this._m[i] * v[0] + this._m[4 + i] * v[1] + this._m[8 + i] * v[2] + this._m[12 + i] * v[3];
    return new DOMPoint(at(0), at(1), at(2), at(3));
  }
  toFloat32Array() {
    return Float32Array.from(this._m);
  }
  toFloat64Array() {
    return Float64Array.from(this._m);
  }
  toString() {
    return this.is2D ? `matrix(${keys(FLAT).map((k) => this[k]).join(", ")})` : `matrix3d(${this._m.join(", ")})`;
  }
  toJSON() {
    const r = { is2D: this.is2D, isIdentity: this.isIdentity };
    for (const k of [...keys(FLAT), ...CELLS]) r[k] = this[k];
    return r;
  }
  static fromMatrix(o) {
    return new this(o);
  }
  static fromFloat32Array(v) {
    return new this(v);
  }
  static fromFloat64Array(v) {
    return new this(v);
  }
}
class DOMMatrix extends DOMMatrixReadOnly {
  multiplySelf(o) {
    this._m = this.multiply(o)._m;
    return this;
  }
  preMultiplySelf(o) {
    this._m = new DOMMatrix(o).multiply(this)._m;
    return this;
  }
  setMatrixValue(s) {
    this._m = readMatrix(s);
    return this;
  }
}
for (const k of ["translate", "scale", "rotate", "rotateAxisAngle", "skewX", "skewY"]) {
  defineProperty(DOMMatrix.prototype, `${k}Self`, { value(...a) { this._m = this[k](...a)._m; return this; }, writable: true, configurable: true });
}
defineProperty(DOMMatrix.prototype, "invertSelf", { value() { this._m = this.inverse()._m; return this; }, writable: true, configurable: true });
/** `matrix(…)`, `translate(10px) rotate(3deg)`, `none`. */
const readMatrix = (s) => {
  let m = new DOMMatrix();
  for (const [, f, args] of s.matchAll(/([\w]+)\(([^)]*)\)/g)) {
    const v = args.split(/[\s,]+/).filter((x) => x), n = v.map(parseFloat);
    const by = { matrix: () => m.multiply(new DOMMatrix(n)), matrix3d: () => m.multiply(new DOMMatrix(n)), translate: () => m.translate(n[0], n[1]), translate3d: () => m.translate(...n), translateX: () => m.translate(n[0]), translateY: () => m.translate(0, n[0]), translateZ: () => m.translate(0, 0, n[0]), scale: () => m.scale(...n), scale3d: () => m.scale(...n), scaleX: () => m.scale(n[0], 1), scaleY: () => m.scale(1, n[0]), rotate: () => m.rotate(angle(v[0])), rotateZ: () => m.rotate(angle(v[0])), rotateX: () => m.rotateAxisAngle(1, 0, 0, angle(v[0])), rotateY: () => m.rotateAxisAngle(0, 1, 0, angle(v[0])), rotate3d: () => m.rotateAxisAngle(n[0], n[1], n[2], angle(v[3])), skew: () => m.skewX(angle(v[0])).skewY(angle(v[1] ?? "0")), skewX: () => m.skewX(angle(v[0])), skewY: () => m.skewY(angle(v[0])) }[f];
    if (!by) throw new DOMException(`Failed to parse '${s}'.`, "SyntaxError");
    m = by();
  }
  return m._m;
};

// ── Range ───────────────────────────────────────────────────────────────────────────────────────

const size = (n) => (n.nodeType === 10 ? 0 : n.data !== undefined ? n.data.length : n.childNodes.length);
const index = (n) => {
  let i = 0;
  while ((n = n.previousSibling)) i++;
  return i;
};
const rootOf = (n) => {
  while (n.parentNode) n = n.parentNode;
  return n;
};
/** −1, 0, 1: un punto (nodo e posto) viene prima, è lo stesso, viene dopo. */
const order = (a, i, b, j) => {
  if (a === b) return i < j ? -1 : i > j ? 1 : 0;
  const p = a.compareDocumentPosition(b);
  if (p & 16) {
    while (b.parentNode !== a) b = b.parentNode;
    return index(b) < i ? 1 : -1;
  }
  if (p & 8) return -order(b, j, a, i);
  return p & 4 ? -1 : 1;
};
class AbstractRange {
  constructor(a = document, i = 0, b = a, j = i) {
    defineProperty(this, "_", { value: [a, i, b, j], writable: true });
  }
  get startContainer() {
    return this._[0];
  }
  get startOffset() {
    return this._[1];
  }
  get endContainer() {
    return this._[2];
  }
  get endOffset() {
    return this._[3];
  }
  get collapsed() {
    return this._[0] === this._[2] && this._[1] === this._[3];
  }
}
class StaticRange extends AbstractRange {
  constructor(o) {
    super(o.startContainer, o.startOffset, o.endContainer, o.endOffset);
  }
}
const check = (n, i) => {
  if (!(n instanceof Node)) throw new T("parameter 1 is not of type 'Node'.");
  if (n.nodeType === 10) throw new DOMException("The node provided is of type 'DocumentType'.", "InvalidNodeTypeError");
  if (i > size(n)) throw new DOMException(`The offset ${i} is larger than the node's length (${size(n)}).`, "IndexSizeError");
};
const parentOf = (n) => {
  if (!n.parentNode) throw new DOMException("the given Node has no parent.", "InvalidNodeTypeError");
  return n.parentNode;
};
class Range extends AbstractRange {
  static START_TO_START = 0;
  static START_TO_END = 1;
  static END_TO_END = 2;
  static END_TO_START = 3;
  setStart(n, i) {
    check(n, i);
    const [, , b, j] = this._;
    this._ = rootOf(n) !== rootOf(b) || order(n, i, b, j) > 0 ? [n, i, n, i] : [n, i, b, j];
    moved(this);
  }
  setEnd(n, i) {
    check(n, i);
    const [a, k] = this._;
    this._ = rootOf(n) !== rootOf(a) || order(a, k, n, i) > 0 ? [n, i, n, i] : [a, k, n, i];
    moved(this);
  }
  setStartBefore(n) {
    this.setStart(parentOf(n), index(n));
  }
  setStartAfter(n) {
    this.setStart(parentOf(n), index(n) + 1);
  }
  setEndBefore(n) {
    this.setEnd(parentOf(n), index(n));
  }
  setEndAfter(n) {
    this.setEnd(parentOf(n), index(n) + 1);
  }
  collapse(start = false) {
    const [a, i, b, j] = this._;
    this._ = start ? [a, i, a, i] : [b, j, b, j];
    moved(this);
  }
  selectNode(n) {
    const p = parentOf(n), i = index(n);
    this._ = [p, i, p, i + 1];
    moved(this);
  }
  selectNodeContents(n) {
    check(n, 0);
    this._ = [n, 0, n, size(n)];
    moved(this);
  }
  get commonAncestorContainer() {
    let n = this._[0];
    while (!n.contains(this._[2])) n = n.parentNode;
    return n;
  }
  compareBoundaryPoints(how, r) {
    const [a, i, b, j] = this._, [c, k, d, l] = r._;
    if (rootOf(a) !== rootOf(c)) throw new DOMException("The two Ranges are not in the same tree.", "WrongDocumentError");
    return [() => order(a, i, c, k), () => order(b, j, c, k), () => order(b, j, d, l), () => order(a, i, d, l)][how]();
  }
  comparePoint(n, i) {
    check(n, i);
    const [a, k, b, j] = this._;
    return order(n, i, a, k) < 0 ? -1 : order(n, i, b, j) > 0 ? 1 : 0;
  }
  isPointInRange(n, i) {
    return rootOf(n) === rootOf(this._[0]) && this.comparePoint(n, i) === 0;
  }
  intersectsNode(n) {
    const p = n.parentNode, [a, i, b, j] = this._;
    if (rootOf(n) !== rootOf(a)) return false;
    if (!p) return true;
    const k = index(n);
    return order(p, k, b, j) < 0 && order(p, k + 1, a, i) > 0;
  }
  cloneRange() {
    return new Range(...this._);
  }
  detach() {}
  /** Copia (`clone`), toglie, o tutt'e due: quello che sta dentro, con i pezzi dei nodi tagliati a metà. */
  #take(clone, keep) {
    const f = document.createDocumentFragment(), [a, i, b, j] = this._;
    if (this.collapsed) return f;
    if (a === b && a.data !== undefined) {
      if (keep) f.append(assign(a.cloneNode(), { data: a.data.slice(i, j) }));
      if (!clone) a.replaceData(i, j - i, "");
      if (!clone) this._ = [a, i, a, i];
      return f;
    }
    const top = this.commonAncestorContainer, up = (n) => {
      while (n.parentNode !== top) n = n.parentNode;
      return n;
    };
    const first = a === top ? null : up(a), last = b === top ? null : up(b), out = [];
    for (let n = first ? first.nextSibling : a.childNodes[i], end = last ?? b.childNodes[j] ?? null; n && n !== end; n = n.nextSibling) out.push(n);
    const at = clone ? null : first ? [top, index(first) + 1] : [a, i];
    const half = (n, r) => {
      const c = n.data !== undefined ? null : n.cloneNode(), v = r.#take(clone, keep);
      if (keep) f.append(c ? (c.append(v), c) : v);
    };
    if (first) half(first, new Range(a, i, first, size(first)));
    for (const n of out) if (keep) f.append(clone ? n.cloneNode(true) : n); else n.remove();
    if (last) half(last, new Range(last, 0, b, j));
    if (at) this._ = [...at, ...at];
    return f;
  }
  cloneContents() {
    return this.#take(true, true);
  }
  extractContents() {
    return this.#take(false, true);
  }
  deleteContents() {
    this.#take(false, false);
  }
  insertNode(n) {
    const [a, i] = this._, empty = this.collapsed;
    let p = a, before;
    if (a.nodeType === 3) {
      p = a.parentNode;
      before = i === 0 ? a : i < a.length ? a.splitText(i) : a.nextSibling;
    } else before = a.childNodes[i] ?? null;
    const last = n.nodeType === 11 ? n.lastChild : n;
    p.insertBefore(n, before);
    if (empty && last) this._ = [this._[0], this._[1], p, index(last) + 1];
  }
  surroundContents(n) {
    const f = this.extractContents();
    n.replaceChildren();
    this.insertNode(n);
    n.append(f);
    this.selectNode(n);
  }
  createContextualFragment(html) {
    const n = this._[0];
    return $.fragment(`${html}`, n.nodeType === 1 ? n : n.parentElement);
  }
  toString() {
    let s = "";
    for (const [n, i, j] of texts(this)) s += n.data.slice(i, j);
    return s;
  }
  getClientRects() {
    const v = [];
    for (const [n, i, j] of texts(this)) v.push(...$.textRects(n, i, j));
    if (!v.length && this._[0].nodeType === 1) for (const n of [...this._[0].children].slice(this._[1], this._[3])) v.push(n.getBoundingClientRect());
    return v;
  }
  getBoundingClientRect() {
    const v = this.getClientRects();
    if (!v.length) return new DOMRect();
    const a = Math.min(...v.map((r) => r.left)), b = Math.min(...v.map((r) => r.top));
    return new DOMRect(a, b, Math.max(...v.map((r) => r.right)) - a, Math.max(...v.map((r) => r.bottom)) - b);
  }
}
/** I testi dentro un intervallo, con da dove a dove. */
const texts = (r) => {
  const [a, i, b, j] = r._, v = [], top = r.commonAncestorContainer;
  if (top.nodeType === 3) return [[top, i, j]];
  for (const w = walk(top, 4); w.nextNode(); ) {
    const n = w.currentNode;
    if (r.intersectsNode(n)) v.push([n, n === a ? i : 0, n === b ? j : n.data.length]);
  }
  return v;
};

let chosen = null, forward = true;
const selection = () => ($.selection ??= new Selection());
/** Un intervallo che è anche la selezione è cambiato. */
const moved = (r) => {
  if (r === chosen) told();
};
let telling = false;
const told = () => {
  $.selected(chosen?._ ?? null);
  if (telling) return;
  telling = true;
  task(() => {
    telling = false;
    emit(document, "Event", "selectionchange", null, 0);
  });
};
class Selection {
  get rangeCount() {
    return +!!chosen;
  }
  get isCollapsed() {
    return !chosen || chosen.collapsed;
  }
  get type() {
    return !chosen ? "None" : chosen.collapsed ? "Caret" : "Range";
  }
  get direction() {
    return !chosen || chosen.collapsed ? "none" : forward ? "forward" : "backward";
  }
  get anchorNode() {
    return chosen?._[forward ? 0 : 2] ?? null;
  }
  get anchorOffset() {
    return chosen?._[forward ? 1 : 3] ?? 0;
  }
  get focusNode() {
    return chosen?._[forward ? 2 : 0] ?? null;
  }
  get focusOffset() {
    return chosen?._[forward ? 3 : 1] ?? 0;
  }
  getRangeAt(i) {
    if (i !== 0 || !chosen) throw new DOMException(`Failed to execute 'getRangeAt' on 'Selection': ${i} is not a valid index.`, "IndexSizeError");
    return chosen;
  }
  addRange(r) {
    if (chosen || rootOf(r._[0]) !== document) return;
    chosen = r;
    forward = true;
    told();
  }
  removeAllRanges() {
    if (chosen) {
      chosen = null;
      told();
    }
  }
  empty() {
    this.removeAllRanges();
  }
  removeRange(r) {
    if (r === chosen) this.removeAllRanges();
  }
  setBaseAndExtent(a, i, b, j) {
    check(a, i);
    check(b, j);
    forward = order(a, i, b, j) <= 0;
    chosen = forward ? new Range(a, i, b, j) : new Range(b, j, a, i);
    told();
  }
  collapse(n, i = 0) {
    if (n) this.setBaseAndExtent(n, i, n, i);
    else this.removeAllRanges();
  }
  setPosition(n, i) {
    this.collapse(n, i);
  }
  collapseToStart() {
    this.collapse(this.getRangeAt(0)._[0], chosen._[1]);
  }
  collapseToEnd() {
    this.collapse(this.getRangeAt(0)._[2], chosen._[3]);
  }
  extend(n, i = 0) {
    this.getRangeAt(0);
    this.setBaseAndExtent(this.anchorNode, this.anchorOffset, n, i);
  }
  selectAllChildren(n) {
    this.setBaseAndExtent(n, 0, n, n.childNodes.length);
  }
  containsNode(n, part = false) {
    if (!chosen) return false;
    const p = n.parentNode, i = index(n), [a, k, b, j] = chosen._;
    return part ? chosen.intersectsNode(n) : order(a, k, p, i) <= 0 && order(b, j, p, i + 1) >= 0;
  }
  deleteFromDocument() {
    chosen?.deleteContents();
  }
  modify() {}
  toString() {
    return chosen ? `${chosen}` : "";
  }
}

// ── Chi percorre l'albero ───────────────────────────────────────────────────────────────────────

const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_PROCESSING_INSTRUCTION: 64, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_TYPE: 512, SHOW_DOCUMENT_FRAGMENT: 1024 };
class Walker {
  constructor(root, whatToShow = NodeFilter.SHOW_ALL, filter = null) {
    read(this, { root, whatToShow, filter });
  }
  _ok(n) {
    if (!((1 << (n.nodeType - 1)) & this.whatToShow)) return 3;
    const f = this.filter;
    return f ? (typeof f === "function" ? f(n) : f.acceptNode(n)) : 1;
  }
}
class TreeWalker extends Walker {
  currentNode;
  constructor(...a) {
    super(...a);
    this.currentNode = this.root;
  }
  #go(n) {
    if (n) this.currentNode = n;
    return n;
  }
  parentNode() {
    let n = this.currentNode;
    while (n && n !== this.root) {
      n = n.parentNode;
      if (n && this._ok(n) === 1) return this.#go(n);
    }
    return null;
  }
  #child(first, next) {
    let n = this.currentNode[first];
    while (n) {
      const r = this._ok(n);
      if (r === 1) return this.#go(n);
      if (r === 3 && n[first]) {
        n = n[first];
        continue;
      }
      while (n && !n[next]) {
        n = n.parentNode;
        if (!n || n === this.root || n === this.currentNode) return null;
      }
      n = n[next];
    }
    return null;
  }
  firstChild() {
    return this.#child("firstChild", "nextSibling");
  }
  lastChild() {
    return this.#child("lastChild", "previousSibling");
  }
  #sibling(first, next) {
    let n = this.currentNode;
    if (n === this.root) return null;
    for (;;) {
      let s = n[next];
      while (s) {
        n = s;
        const r = this._ok(n);
        if (r === 1) return this.#go(n);
        s = r === 2 || !n[first] ? n[next] : n[first];
      }
      n = n.parentNode;
      if (!n || n === this.root || this._ok(n) === 1) return null;
    }
  }
  nextSibling() {
    return this.#sibling("firstChild", "nextSibling");
  }
  previousSibling() {
    return this.#sibling("lastChild", "previousSibling");
  }
  nextNode() {
    let n = this.currentNode, r = 1;
    for (;;) {
      while (r !== 2 && n.firstChild) {
        n = n.firstChild;
        r = this._ok(n);
        if (r === 1) return this.#go(n);
      }
      while (n && n !== this.root && !n.nextSibling) n = n.parentNode;
      if (!n || n === this.root) return null;
      n = n.nextSibling;
      r = this._ok(n);
      if (r === 1) return this.#go(n);
    }
  }
  previousNode() {
    let n = this.currentNode;
    while (n !== this.root) {
      let s = n.previousSibling;
      while (s) {
        n = s;
        let r = this._ok(n);
        while (r !== 2 && n.lastChild) {
          n = n.lastChild;
          r = this._ok(n);
        }
        if (r === 1) return this.#go(n);
        s = n.previousSibling;
      }
      if (n === this.root || !(n = n.parentNode)) return null;
      if (this._ok(n) === 1) return this.#go(n);
    }
    return null;
  }
}
class NodeIterator extends Walker {
  #w = new TreeWalker(this.root);
  #before = true;
  get referenceNode() {
    return this.#w.currentNode;
  }
  get pointerBeforeReferenceNode() {
    return this.#before;
  }
  nextNode() {
    for (;;) {
      if (this.#before) this.#before = false;
      else if (!this.#w.nextNode()) return null;
      if (this._ok(this.#w.currentNode) === 1) return this.#w.currentNode;
    }
  }
  previousNode() {
    for (;;) {
      if (!this.#before) this.#before = true;
      else if (!this.#w.previousNode()) return null;
      if (this._ok(this.#w.currentNode) === 1) return this.#w.currentNode;
    }
  }
  detach() {}
}
const walk = (root, show, filter) => new TreeWalker(root, show, filter);

// ── Documenti letti da un testo ─────────────────────────────────────────────────────────────────

class DOMParser {
  parseFromString(s, type) {
    return $.parse(`${s}`, type !== "text/html");
  }
}
class XMLSerializer {
  serializeToString(n) {
    const s = $.html(n).replace(/<((?:area|base|br|col|embed|hr|img|input|link|meta|source|track|wbr)\b(?:"[^"]*"|[^">])*)>/g, "<$1 />");
    return n.namespaceURI && !n.hasAttribute("xmlns") ? s.replace(/^<[^\s>]+/, `$& xmlns="${n.namespaceURI}"`) : s;
  }
}
class DOMImplementation {
  hasFeature() {
    return true;
  }
  createHTMLDocument(title) {
    const d = $.parse("<!DOCTYPE html><html><head></head><body></body></html>");
    if (title !== undefined) d.head.append(assign(document.createElement("title"), { textContent: title }));
    return d;
  }
  createDocument(ns, name) {
    const d = $.parse("", true);
    if (name) d.append(document.createElementNS(ns, name));
    return d;
  }
  createDocumentType(name) {
    return $.parse(`<!DOCTYPE ${name}>`).firstChild;
  }
}
const implementation = new DOMImplementation();

// XPath: solo i percorsi che le librerie usano davvero, fatti di passi e di prove fra parentesi quadre
class XPathResult {
  static ANY_TYPE = 0;
  static NUMBER_TYPE = 1;
  static STRING_TYPE = 2;
  static BOOLEAN_TYPE = 3;
  static UNORDERED_NODE_ITERATOR_TYPE = 4;
  static ORDERED_NODE_ITERATOR_TYPE = 5;
  static UNORDERED_NODE_SNAPSHOT_TYPE = 6;
  static ORDERED_NODE_SNAPSHOT_TYPE = 7;
  static ANY_UNORDERED_NODE_TYPE = 8;
  static FIRST_ORDERED_NODE_TYPE = 9;
  #v;
  #x;
  #i = 0;
  constructor(v, type) {
    // un risultato è un elenco di nodi, o un valore solo
    if (Array.isArray(v)) this.#v = v;
    else [this.#v, this.#x] = [[], v];
    this.resultType = type || (Array.isArray(v) ? 4 : { number: 1, string: 2, boolean: 3 }[typeof v]);
  }
  iterateNext() {
    return this.#v[this.#i++] ?? null;
  }
  get snapshotLength() {
    return this.#v.length;
  }
  snapshotItem(i) {
    return this.#v[i] ?? null;
  }
  get singleNodeValue() {
    return this.#v[0] ?? null;
  }
  get stringValue() {
    return `${this.#x ?? this.#v[0]?.textContent ?? this.#v[0]?.value ?? ""}`;
  }
  get numberValue() {
    return Number(this.stringValue);
  }
  get booleanValue() {
    return this.#x === undefined ? this.#v.length > 0 : !!this.#x;
  }
}
/** Una prova (`@class`, `contains(., "x")`, `2`) su un nodo. */
const test = (src) => {
  let i = 0;
  const tok = src.match(/"[^"]*"|'[^']*'|[\w:-]+(?=\()|@[\w:*-]+|\d+|!=|[()=,]|\.\.?|[\w:*-]+/g) ?? [];
  const word = (w) => tok[i] === w && ++i;
  const value = () => {
    const t = tok[i++];
    if (t === undefined) return () => "";
    if (/^["']/.test(t)) return () => t.slice(1, -1);
    if (/^\d/.test(t)) return () => +t;
    if (t === ".") return (n) => n.textContent ?? n.value;
    if (t === "@*") return (n) => [...(n.attributes ?? [])];
    if (t[0] === "@") return (n) => n.getAttribute?.(t.slice(1)) ?? null;
    if (word("(")) {
      const a = [];
      while (tok[i] !== ")" && i < tok.length) {
        a.push(any());
        word(",");
      }
      i++;
      const s = (n, k) => `${k < a.length ? a[k](n) ?? "" : n.textContent}`;
      return {
        text: () => (n) => [...n.childNodes].filter((c) => c.nodeType === 3).map((c) => c.data).join(""), name: () => (n) => n.name ?? n.localName, "local-name": () => (n) => n.localName ?? n.name, position: () => (n, k) => k + 1, last: () => (n, k, m) => m,
        not: () => (n, ...r) => !yes(a[0](n, ...r)), contains: () => (n) => s(n, 0).includes(s(n, 1)), "starts-with": () => (n) => s(n, 0).startsWith(s(n, 1)), "normalize-space": () => (n) => s(n, 0).trim().replace(/\s+/g, " "), "string-length": () => (n) => s(n, 0).length, concat: () => (n) => a.map((f) => f(n)).join(""),
      }[t]?.() ?? (() => false);
    }
    return (n) => [...n.children].filter((c) => t === "*" || c.localName === t.toLowerCase());
  };
  // `@*[starts-with(name(), "on")]`: una prova dentro l'altra è già stata messa da parte
  const one = () => {
    const a = value(), op = tok[i] === "=" || tok[i] === "!=" ? tok[i++] : null;
    if (!op) return a;
    const b = value();
    return (n, ...r) => {
      const x = a(n, ...r), y = b(n, ...r);
      return ((typeof x === "number" ? x === +y : x !== null && `${x}` === `${y}`) === (op === "="));
    };
  };
  const all = () => {
    let f = word("(") ? inner() : one();
    while (word("and")) {
      const a = f, b = word("(") ? inner() : one();
      f = (...r) => yes(a(...r)) && yes(b(...r));
    }
    return f;
  };
  const any = () => {
    let f = all();
    while (word("or")) {
      const a = f, b = all();
      f = (...r) => yes(a(...r)) || yes(b(...r));
    }
    return f;
  };
  const inner = () => {
    const f = any();
    word(")");
    return f;
  };
  const f = any();
  return (n, k, m) => {
    const v = f(n, k, m);
    return typeof v === "number" ? v === k + 1 : yes(v);
  };
};
const yes = (v) => (Array.isArray(v) ? v.length > 0 : v !== null && !!v);
/** Divide in passi e prove, contando le parentesi. */
const steps = (s) => {
  const out = [];
  let i = 0;
  while (i < s.length) {
    let deep = s.startsWith("//", i);
    i += deep ? 2 : +(s[i] === "/");
    const m = /^(descendant-or-self::|descendant::|child::|self::|parent::|following-sibling::|preceding-sibling::|ancestor::)?(@?[\w:*-]+(\(\))?|\.\.?)/.exec(s.slice(i));
    if (!m) return null;
    i += m[0].length;
    const tests = [];
    while (s[i] === "[") {
      let n = 0, q = "", j = i;
      do {
        const c = s[j++];
        if (q) q = c === q ? "" : q;
        else if (c === '"' || c === "'") q = c;
        else n += (c === "[") - (c === "]");
      } while (n && j < s.length);
      const body = s.slice(i + 1, j - 1), sub = /^(@\*|\*|[\w-]+)\[(.*)\]$/s.exec(body.trim());
      if (sub) {
        const f = test(sub[2]);
        tests.push((el) => (sub[1] === "@*" ? [...el.attributes] : [...el.children]).some((x, k, v) => f(x, k, v.length)));
      } else tests.push(test(body));
      i = j;
    }
    out.push({ deep, axis: m[1]?.slice(0, -2) ?? "child", name: m[2], tests });
  }
  return out;
};
const xpath = (s, ctx = document) => {
  const m = /^\s*(count|string|boolean|number|not|normalize-space)\((.*)\)\s*$/s.exec(s);
  if (m) {
    const v = xpath(m[2], ctx), t = v[0]?.textContent ?? "";
    return { count: v.length, string: t, boolean: v.length > 0, number: Number(t), not: !v.length, "normalize-space": t.trim().replace(/\s+/g, " ") }[m[1]];
  }
  let v = [s.startsWith("/") ? document : ctx];
  for (const p of steps(s.trim().replace(/^\(|\)$/g, "")) ?? []) {
    const next = new Set();
    for (const n of v) {
      const from = p.deep ? [n, ...(n.querySelectorAll?.("*") ?? [])] : [n];
      for (const x of from) {
        const line = (k) => {
          const r = [];
          for (let y = x[k]; y; y = y[k]) r.push(y);
          return r;
        };
        let got = p.name === "." ? [x] : p.name === ".." ? [x.parentNode] : p.name[0] === "@" ? [x.getAttributeNode?.(p.name.slice(1))] : p.name === "text()" ? [...x.childNodes].filter((c) => c.nodeType === 3) : p.name === "node()" ? [...x.childNodes]
          : { child: () => [...x.children], self: () => [x], parent: () => [x.parentElement], descendant: () => [...x.querySelectorAll("*")], "descendant-or-self": () => [x, ...x.querySelectorAll("*")], "following-sibling": () => line("nextElementSibling"), "preceding-sibling": () => line("previousElementSibling"), ancestor: () => line("parentElement") }[p.axis]().filter((c) => c && (p.name === "*" || c.localName === p.name.toLowerCase().replace(/^.*:/, "")));
        got = got.filter((c) => c);
        for (const t of p.tests) got = got.filter((c, k, all) => t(c, k, all.length));
        got.forEach((c) => next.add(c));
      }
    }
    v = [...next];
  }
  return v;
};

// ── Animazioni chieste dagli script ─────────────────────────────────────────────────────────────

/** La curva di un tempo (`ease-out`, `cubic-bezier(…)`, `steps(4)`). */
const curve = (s = "linear") => {
  const c = /cubic-bezier\(([^)]+)\)/.exec(s)?.[1].split(",").map(Number) ?? { ease: [0.25, 0.1, 0.25, 1], "ease-in": [0.42, 0, 1, 1], "ease-out": [0, 0, 0.58, 1], "ease-in-out": [0.42, 0, 0.58, 1] }[s];
  const n = /steps\((\d+)/.exec(s)?.[1];
  if (n) return (t) => (s.includes("start") ? Math.ceil(t * n) : Math.floor(t * n)) / n;
  if (!c) return (t) => t;
  const at = (a, b, t) => ((1 - 3 * b + 3 * a) * t + 3 * b - 6 * a) * t * t + 3 * a * t;
  return (x) => {
    if (x <= 0 || x >= 1) return x;
    let lo = 0, hi = 1;
    for (let i = 0; i < 24; i++) {
      const t = (lo + hi) / 2;
      if (at(c[0], c[2], t) < x) lo = t;
      else hi = t;
    }
    return at(c[1], c[3], lo);
  };
};
/** Un valore fra due: si mescolano i numeri, se i testi hanno la stessa forma. */
const mix = (a, b, t) => {
  if (t <= 0 || a === b) return a;
  if (t >= 1) return b;
  const re = /-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?/g, x = a.match(re) ?? [], y = b.match(re) ?? [], shape = (s) => s.replace(re, "#").replace(/#(px|%|deg)?/g, "#");
  if (x.length !== y.length || shape(a) !== shape(b)) return t < 0.5 ? a : b;
  let i = 0;
  const color = /^rgb/.test(b);
  return (/[a-z%]/i.test(b) ? b : a).replace(re, () => {
    const v = +x[i] + (y[i++] - x[i - 1]) * t;
    return color && i < 4 ? Math.round(v) : +v.toFixed(4);
  });
};
const dashed = (k) => (k === "cssFloat" ? "float" : k === "cssOffset" ? "offset" : k.startsWith("--") ? k : k.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`));
const HOLD = ["offset", "easing", "composite"], running = new Set();
class AnimationEffect {
  #t;
  constructor(o) {
    this.#t = { delay: 0, endDelay: 0, fill: "auto", iterationStart: 0, iterations: 1, duration: "auto", direction: "normal", easing: "linear", ...(typeof o === "number" ? { duration: o } : o) };
  }
  getTiming() {
    return { ...this.#t };
  }
  getComputedTiming() {
    const t = this.#t, duration = +t.duration || 0, activeDuration = duration * t.iterations;
    return { ...t, duration, activeDuration, endTime: Math.max(0, t.delay + activeDuration + t.endDelay), fill: t.fill === "auto" ? "none" : t.fill, localTime: null, progress: null, currentIteration: null };
  }
  updateTiming(o) {
    assign(this.#t, o);
  }
}
class KeyframeEffect extends AnimationEffect {
  constructor(target, frames, o) {
    super(o);
    this.target = target;
    this.pseudoElement = o?.pseudoElement ?? null;
    this.setKeyframes(frames);
  }
  getKeyframes() {
    return this._frames.map((f) => ({ offset: f.offset, computedOffset: f.at, easing: f.easing ?? "linear", composite: "auto", ...f.raw }));
  }
  setKeyframes(v) {
    let f = v;
    if (v && !v[iter]) {
      // `{ opacity: [0, 1] }`: un elenco per proprietà
      const n = Math.max(1, ...keys(v).map((k) => [v[k]].flat().length));
      f = Array.from({ length: n }, (_, i) => {
        const r = {};
        for (const k of keys(v)) {
          const a = [v[k]].flat();
          if (a.length === n) r[k] = a[i];
          else if (a.length === 1 && i === n - 1) r[k] = a[0];
        }
        return r;
      });
    }
    f = [...(f ?? [])].map((x) => {
      const props = {}, raw = {};
      for (const k of keys(x)) if (!HOLD.includes(k)) (raw[k] = x[k]), (props[dashed(k)] = `${x[k]}`);
      return { offset: x.offset ?? null, easing: x.easing, props, raw };
    });
    // i fotogrammi senza un posto si dividono lo spazio che c'è
    if (f.length === 1) f[0].at = f[0].offset ?? 1;
    f.forEach((x, i) => (x.at = x.offset ?? (i === f.length - 1 ? 1 : i === 0 ? 0 : null)));
    for (let i = 1; i < f.length; i++) {
      if (f[i].at !== null) continue;
      let j = i;
      while (f[j].at === null) j++;
      f[i].at = f[i - 1].at + (f[j].at - f[i - 1].at) / (j - i + 1);
    }
    defineProperty(this, "_frames", { value: f, writable: true, configurable: true });
  }
}
class Animation extends EventTarget {
  id = "";
  #effect;
  #rate = 1;
  #from = null;
  #hold = 0;
  #state = "idle";
  #done = P.withResolvers();
  #old = new Map();
  constructor(effect = null) {
    super();
    this.#effect = effect;
    this.#done.promise.catch(() => {});
  }
  get effect() {
    return this.#effect;
  }
  get timeline() {
    return timeline;
  }
  get playState() {
    return this.#state;
  }
  get pending() {
    return false;
  }
  get replaceState() {
    return "active";
  }
  get startTime() {
    return this.#from;
  }
  set startTime(v) {
    this.#from = v;
  }
  get finished() {
    return this.#done.promise;
  }
  get ready() {
    return P.resolve(this);
  }
  get playbackRate() {
    return this.#rate;
  }
  set playbackRate(r) {
    const t = this.currentTime;
    this.#rate = r;
    if (t !== null) this.currentTime = t;
  }
  get currentTime() {
    return this.#state === "idle" ? null : this.#state === "running" ? (performance.now() - this.#from) * this.#rate : this.#hold;
  }
  set currentTime(t) {
    this.#hold = +t;
    this.#from = performance.now() - t / this.#rate;
    if (this.#state === "idle") this.#state = "paused";
    if (this.#state === "finished") this.play();
    this.#draw();
  }
  get #end() {
    return this.#effect?.getComputedTiming().endTime ?? 0;
  }
  play() {
    let t = this.#state === "idle" ? (this.#rate < 0 ? this.#end : 0) : this.currentTime;
    if (this.#rate > 0 && t >= this.#end) t = 0;
    if (this.#rate < 0 && t <= 0) t = this.#end;
    if (this.#state === "finished") this.#renew();
    this.#from = performance.now() - t / this.#rate;
    this.#state = "running";
    if (!running.size) requestAnimationFrame(frame);
    running.add(this);
    this.#draw();
  }
  pause() {
    this.#hold = this.currentTime ?? 0;
    this.#state = "paused";
    running.delete(this);
  }
  reverse() {
    this.updatePlaybackRate(-this.#rate);
    this.play();
  }
  updatePlaybackRate(r) {
    this.playbackRate = r;
  }
  finish() {
    this.#hold = this.#rate > 0 ? this.#end : 0;
    this.#finish();
  }
  cancel() {
    const was = this.#state;
    this.#state = "idle";
    running.delete(this);
    this.#undo();
    if (was === "idle") return;
    this.#done.reject(new DOMException("The user aborted a request.", "AbortError"));
    this.#renew();
    task(emit, this, "AnimationPlaybackEvent", "cancel", { currentTime: null }, 0);
  }
  #renew() {
    this.#done = P.withResolvers();
    this.#done.promise.catch(() => {});
  }
  #finish() {
    this.#state = "finished";
    running.delete(this);
    this.#draw();
    this.#done.resolve(this);
    task(emit, this, "AnimationPlaybackEvent", "finish", { currentTime: this.#hold, timelineTime: performance.now() }, 0);
  }
  commitStyles() {
    this.#old.clear();
  }
  persist() {}
  _tick() {
    const t = this.currentTime;
    if (this.#rate > 0 ? t >= this.#end : t <= 0) this.finish();
    else this.#draw();
  }
  #undo() {
    for (const [k, v] of this.#old) if (v === "") this.#effect.target.style.removeProperty(k); else this.#effect.target.style.setProperty(k, v);
    this.#old.clear();
  }
  /** Mette sull'elemento i valori di questo momento. */
  #draw() {
    const e = this.#effect, el = e?.target, t = this.currentTime;
    if (!el || t === null) return;
    const o = e.getComputedTiming(), x = t - o.delay, fill = o.fill;
    if ((x < 0 && fill !== "backwards" && fill !== "both") || (x >= o.activeDuration && this.#state === "finished" && fill !== "forwards" && fill !== "both")) return this.#undo();
    let p = o.duration ? Math.min(Math.max(x, 0), o.activeDuration) / o.duration + o.iterationStart : x < 0 ? 0 : o.iterations + o.iterationStart;
    let n = Math.floor(p);
    if (n && x >= o.activeDuration && p === n) n--;
    p -= n;
    if (o.direction === "reverse" || (o.direction === "alternate" && n % 2) || (o.direction === "alternate-reverse" && !(n % 2))) p = 1 - p;
    p = curve(o.easing)(p);
    const f = e._frames, names = new Set(f.flatMap((k) => keys(k.props)));
    for (const k of names) {
      const v = f.filter((a) => k in a.props);
      if (!this.#old.has(k)) this.#old.set(k, el.style.getPropertyValue(k));
      // dove manca il primo o l'ultimo valore vale quello che l'elemento ha senza animazione
      const own = () => {
        const now = el.style.getPropertyValue(k);
        el.style.setProperty(k, this.#old.get(k));
        const r = getComputedStyle(el).getPropertyValue(k);
        el.style.setProperty(k, now);
        return r;
      };
      if (v[0].at > 0) v.unshift({ at: 0, props: { [k]: (v[0].base ??= own()) } });
      if (v.at(-1).at < 1) v.push({ at: 1, props: { [k]: (v.at(-1).base ??= own()) } });
      let i = v.findLastIndex((a) => a.at <= p);
      i = Math.min(Math.max(i, 0), v.length - 2);
      const a = v[i], b = v[i + 1];
      el.style.setProperty(k, mix(a.props[k], b.props[k], curve(a.easing)((p - a.at) / (b.at - a.at || 1))));
    }
  }
}
ons(Animation.prototype, "finish cancel remove");
const frame = () => {
  for (const a of [...running]) a._tick();
  if (running.size) requestAnimationFrame(frame);
};
class DocumentTimeline {
  get currentTime() {
    return performance.now();
  }
}
const timeline = new DocumentTimeline();

// ── Parti ombra: per ora un riquadro dentro l'elemento ──────────────────────────────────────────

class ShadowRoot extends Fragment {}
const shadows = new WeakMap();
const attachShadow = (host, o) => {
  if (shadows.has(host)) throw new DOMException("Failed to execute 'attachShadow' on 'Element': Shadow root cannot be created on a host which already hosts a shadow tree.", "NotSupportedError");
  const root = document.createElement("div");
  read(root, { host, mode: o?.mode ?? "open", delegatesFocus: !!o?.delegatesFocus, activeElement: () => (root.contains(document.activeElement) ? document.activeElement : null), styleSheets: () => document.styleSheets });
  defineProperty(root, "adoptedStyleSheets", { get: () => document.adoptedStyleSheets, set(v) { for (const s of v) if (!document.adoptedStyleSheets.includes(s)) document.adoptedStyleSheets.push(s); }, configurable: true });
  root.elementFromPoint = (x, y) => document.elementFromPoint(x, y);
  root.getElementById = (id) => root.querySelector(`#${CSS.escape(id)}`);
  shadows.set(host, root);
  host.append(root);
  return root;
};

// ── SVG ─────────────────────────────────────────────────────────────────────────────────────────

class SVGLength {
  constructor(el, k) {
    read(this, { value: () => parseFloat(el.getAttribute(k)) || 0, valueInSpecifiedUnits: () => parseFloat(el.getAttribute(k)) || 0, valueAsString: () => el.getAttribute(k) ?? "0", unitType: 1 });
  }
}
class SVGAnimatedLength {
  constructor(el, k) {
    read(this, { baseVal: () => new SVGLength(el, k), animVal: () => new SVGLength(el, k) });
  }
}
class SVGAnimatedString {
  constructor(el, k) {
    const d = { get: () => el.getAttribute(k) ?? (k === "href" ? el.getAttribute("xlink:href") : null) ?? "", set: (v) => el.setAttribute(k, v), enumerable: true };
    defineProperty(this, "baseVal", d);
    defineProperty(this, "animVal", { get: d.get, enumerable: true });
  }
}
const box = (el) => {
  const [x, y, width, height] = (el.getAttribute("viewBox") ?? "0 0 0 0").split(/[\s,]+/).map(Number);
  return { x, y, width, height };
};
const flat = (el) => ($.flatPath(el) ?? []);

give({
  DOMRectReadOnly, DOMRect, DOMPointReadOnly, DOMPoint, DOMMatrixReadOnly, DOMMatrix, WebKitCSSMatrix: DOMMatrix, AbstractRange, StaticRange, Range, Selection, NodeFilter, TreeWalker, NodeIterator, DOMParser, XMLSerializer, DOMImplementation, XPathResult,
  AnimationEffect, KeyframeEffect, Animation, DocumentTimeline, ShadowRoot, SVGLength, SVGAnimatedLength, SVGAnimatedString,
});

/** Chiama con l'elemento come primo argomento. */
const on = (f) => function (...a) {
  return f(this, ...a);
};
return {
  rect: $.rect,
  range: () => new Range(),
  selection,
  walker: (root, show, filter) => walk(root, show, filter),
  iterator: (root, show, filter) => new NodeIterator(root, show, filter),
  implementation: () => implementation,
  timeline: () => timeline,
  xpath(s, ctx, ns, type) {
    if (ctx === undefined) return { evaluate: (n, t) => new XPathResult(xpath(`${s}`, n), t) };
    return new XPathResult(xpath(`${s}`, ctx), type);
  },
  /** `document.execCommand`: le sole richieste che i siti fanno ancora. */
  exec(name, _, value = "") {
    const el = document.activeElement, own = el && $.marked(el);
    switch ((name = `${name}`.toLowerCase())) {
      case "copy":
      case "cut": {
        const d = new DataTransfer(), text = own ?? `${selection()}`;
        const go = $.emit(el ?? document.body, "ClipboardEvent", name, { clipboardData: d }, 3);
        const s = go ? text : d.getData("text/plain");
        if (s) $.copy(s);
        if (go && own && name === "cut") $.write(el, "", "deleteByCut");
        return !go || s !== "";
      }
      case "selectall":
        own !== null ? el.select() : selection().selectAllChildren(document.body);
        return true;
      case "inserttext":
      case "delete":
        if (own === null) return false;
        name === "delete" ? $.write(el, "", "deleteContentBackward") : $.write(el, `${value}`, "insertText");
        return true;
    }
    return false;
  },
  /** Incollare: vero se la pagina ci ha pensato da sé. */
  paste: on((el, text) => {
    const d = new DataTransfer();
    d.setData("text/plain", text);
    return !$.emit(el, "ClipboardEvent", "paste", { clipboardData: d }, 3);
  }),
  fullscreen: () => P.reject(new T("fullscreen error")),
  animate: on((el, frames, o) => {
    const a = new Animation(new KeyframeEffect(el, frames, o));
    a.id = o?.id ?? "";
    a.play();
    return a;
  }),
  animations: on((el, o) => [...running].filter((a) => a.effect?.target === el || (el === document || o?.subtree) && el.contains(a.effect?.target))),
  styleMap: on((el) => {
    const s = getComputedStyle(el), get = (k) => {
      const v = s.getPropertyValue(k), n = parseFloat(v);
      return v === "" ? null : assign(Number.isNaN(n) ? { value: v } : { value: n, unit: v.replace(/^[-\d.e]+/, "") || "number" }, { toString: () => v });
    };
    return { get, has: (k) => get(k) !== null, getAll: (k) => [get(k)] };
  }),
  attachShadow: on(attachShadow),
  shadowRoot: on((el) => {
    const r = shadows.get(el);
    return r?.mode === "open" ? r : null;
  }),
  animated: on((el, k) => {
    const o = ($.lengths ??= new WeakMap()), m = o.get(el) ?? {};
    o.set(el, m);
    return (m[k] ??= k === "class" || k === "href" ? new SVGAnimatedString(el, k) : k === "viewBox" ? read({}, { baseVal: () => box(el), animVal: () => box(el) }) : new SVGAnimatedLength(el, k));
  }),
  bbox: on((el) => {
    const m = $.svgBox(el);
    return new DOMRect(...m);
  }),
  ctm: on((el, page) => new DOMMatrix($.svgMatrix(el, page))),
  point: () => new DOMPoint(),
  matrix: () => new DOMMatrix(),
  pathLength: on((el) => {
    const v = flat(el);
    let n = 0;
    for (let i = 2; i < v.length; i += 2) if (!Number.isNaN(v[i])) n += Math.hypot(v[i] - v[i - 2], v[i + 1] - v[i - 1]) || 0;
    return n;
  }),
  pathPoint: on((el, at) => {
    const v = flat(el);
    for (let i = 2; i < v.length; i += 2) {
      const n = Math.hypot(v[i] - v[i - 2], v[i + 1] - v[i - 1]) || 0;
      if (n && at <= n) return new DOMPoint(v[i - 2] + ((v[i] - v[i - 2]) * at) / n, v[i - 1] + ((v[i + 1] - v[i - 1]) * at) / n);
      at -= n;
    }
    return new DOMPoint(v.at(-2), v.at(-1));
  }),
  textLength: on((el) => $.svgBox(el)[2]),
  assigned: () => [],
  assignedElements: () => [],
};
})
