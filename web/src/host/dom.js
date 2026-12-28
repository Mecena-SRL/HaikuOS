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

// ── Animazioni viste dagli script (web-animations-1): i tempi li tiene il registro dei movimenti ─

const dashed = (k) => (k === "cssFloat" ? "float" : k === "cssOffset" ? "offset" : k.startsWith("--") ? k : k.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`));
const camel = (k) => (k === "float" ? "cssFloat" : k.startsWith("--") ? k : k.replace(/-([a-z])/g, (_, c) => c.toUpperCase()));
const HOLD = ["offset", "easing", "composite"], PARTS = [null, "::before", "::after"];
const NUMS = { delay: -Infinity, endDelay: -Infinity, iterationStart: 0, iterations: 0, duration: 0 };
const WORDS = { direction: ["normal", "reverse", "alternate", "alternate-reverse"], fill: ["none", "forwards", "backwards", "both", "auto"] };
const bad = (msg) => {
  throw new T(msg);
};
const easing = (s) => $.mCurve(`${s}`) ?? bad(`'${s}' is not a valid value for easing`);
/** Un elenco di fotogrammi, o un elenco di valori per ogni proprietà: ognuno col suo posto. */
const readFrames = (v) => {
  let f = [];
  if (v != null && typeof v !== "object") bad("Failed to convert value to 'object'.");
  if (v?.[iter]) {
    for (const x of v) {
      if (x != null && typeof x !== "object") bad("Keyframes must be objects, or null or undefined.");
      const props = {};
      for (const k of keys(x ?? {})) if (!HOLD.includes(k)) props[k] = `${x[k]}`;
      f.push({ offset: x?.offset ?? null, easing: x?.easing ?? "linear", composite: x?.composite ?? "auto", props });
    }
  } else if (v != null) {
    const list = (x) => (x === undefined ? [] : typeof x === "object" && x?.[iter] ? [...x] : [x]), at = new Map();
    for (const k of keys(v)) {
      if (HOLD.includes(k)) continue;
      list(v[k]).forEach((x, i, all) => {
        const o = all.length > 1 ? i / (all.length - 1) : 1;
        if (!at.has(o)) at.set(o, {});
        at.get(o)[k] = `${x}`;
      });
    }
    const [off, ease, mode] = HOLD.map((k) => list(v[k]));
    f = [...at].sort((a, b) => a[0] - b[0]).map(([, props], i) => ({ offset: off[i] ?? null, easing: ease[i % ease.length] ?? "linear", composite: mode[i % mode.length] ?? "auto", props }));
  }
  let last = 0;
  for (const x of f) {
    x.easing = easing(x.easing);
    if (x.offset === null) continue;
    x.offset = +x.offset;
    if (!(x.offset >= 0 && x.offset <= 1)) bad("Offsets must be null or in the range [0,1].");
    if (x.offset < last) bad("Offsets must be monotonically non-decreasing.");
    last = x.offset;
  }
  // chi non dice dove sta si divide lo spazio che c'è
  f.forEach((x, i) => (x.at = x.offset ?? (i === f.length - 1 ? 1 : i ? null : 0)));
  for (let i = 1, j; i < f.length; i = j + 1) {
    for (j = i; f[j].at === null; ) j++;
    const a = f[i - 1].at, step = (f[j].at - a) / (j - i + 1);
    for (let k = i; k < j; k++) f[k].at = a + step * (k - i + 1);
  }
  return f;
};

let owner, own, ends, terms, stateOf, refresh, hear, adopt, awake;
class AnimationEffect {
  #t = { delay: 0, direction: "normal", duration: "auto", easing: "linear", endDelay: 0, fill: "auto", iterationStart: 0, iterations: 1 };
  #by = null;
  static {
    /** L'animazione che lo fa correre. */
    owner = (e) => e.#by;
    own = (e, a) => {
      e.#by = a;
    };
    const active = ({ duration: d, iterations: n }) => (n && d > 0 ? d * n : 0);
    ends = (e) => (e ? Math.max(0, e.#t.delay + active(e.#t) + e.#t.endDelay) : 0);
    /** I tempi come li vuole il registro. */
    terms = (e) => {
      const t = e?.#t ?? {};
      return [t.delay ?? 0, t.endDelay ?? 0, +t.duration || 0, t.iterations ?? 1, t.iterationStart ?? 0, t.direction, t.fill, t.easing];
    };
    this.active = active;
  }
  getTiming() {
    return { ...this.#t };
  }
  getComputedTiming() {
    const t = this.#t, duration = +t.duration || 0, [localTime, progress, currentIteration] = this.#by ? stateOf(this.#by) : [null, null, null];
    return { ...t, duration, fill: t.fill === "auto" ? "none" : t.fill, activeDuration: duration && t.iterations ? duration * t.iterations : 0, endTime: ends(this), localTime, progress, currentIteration };
  }
  updateTiming(o) {
    const t = {};
    for (const k of keys(NUMS)) {
      if (o?.[k] === undefined) continue;
      t[k] = k === "duration" && o[k] === "auto" ? "auto" : +o[k];
      if (t[k] !== "auto" && !(t[k] >= NUMS[k] && (Number.isFinite(t[k]) || k === "duration" || k === "iterations"))) bad(`${k} must be ${NUMS[k] ? "a number" : "non-negative"}.`);
    }
    for (const k of keys(WORDS)) {
      if (o?.[k] === undefined) continue;
      t[k] = `${o[k]}`;
      if (!WORDS[k].includes(t[k])) bad(`The provided value '${t[k]}' is not a valid enum value of type ${k === "fill" ? "FillMode" : "PlaybackDirection"}.`);
    }
    if (o?.easing !== undefined) t.easing = easing(o.easing);
    assign(this.#t, t);
    if (this.#by) refresh(this.#by, "mTime", terms(this));
  }
}
class KeyframeEffect extends AnimationEffect {
  #target;
  #part = 0;
  #frames;
  composite = "replace";
  constructor(target, frames, o) {
    super();
    if (target instanceof KeyframeEffect) {
      this.#target = target.#target;
      this.#part = target.#part;
      this.#frames = target.#frames;
      this.updateTiming(target.getTiming());
      return;
    }
    this.updateTiming(typeof o === "number" ? { duration: o } : o);
    this.#target = target ?? null;
    this.#part = Math.max(0, PARTS.indexOf(o?.pseudoElement?.replace(/^:+/, "::") ?? null));
    if (o?.composite) this.composite = o.composite;
    this.#frames = readFrames(frames);
  }
  get target() {
    return this.#target;
  }
  set target(v) {
    this.#target = v;
    if (owner(this)) refresh(owner(this));
  }
  get pseudoElement() {
    return PARTS[this.#part];
  }
  set pseudoElement(v) {
    this.#part = Math.max(0, PARTS.indexOf(v));
    if (owner(this)) refresh(owner(this));
  }
  getKeyframes() {
    return this.#frames.map((f) => ({ offset: f.offset, computedOffset: f.at, easing: f.easing, composite: f.composite, ...f.props }));
  }
  setKeyframes(v) {
    this.#frames = readFrames(v);
    if (owner(this)) refresh(owner(this), "mKeys", this._rows());
  }
  _rows() {
    return this.#frames.map((f) => [f.at, f.easing, ...keys(f.props).flatMap((k) => [dashed(k), f.props[k]])]);
  }
}

/** I movimenti di adesso che hanno un oggetto, e chi aspetta il prossimo fotogramma. */
const moving = new Map(), waiting = new Map(), now = $.mNow;
const later = () => {
  const p = P.withResolvers();
  p.promise.catch(() => {});
  return p;
};
const wrong = (name, why) => new DOMException(`Failed to execute '${name}' on 'Animation': ${why}`, "InvalidStateError");
const stopped = () => new DOMException("The user aborted a request.", "AbortError");
class Animation extends EventTarget {
  id = "";
  #id = 0;
  #effect;
  #timeline;
  #start = null;
  #hold = null;
  #rate = 1;
  /** Parte col prossimo fotogramma, e fino ad allora dice la velocità di prima. */
  #wait = false;
  #was;
  #ready;
  #done = later();
  /** 1: `finished` è mantenuta; 2: la pagina ha avuto anche l'evento. */
  #over = 0;
  #replace = "active";
  static {
    stateOf = (a) => {
      const m = a.#see();
      return [a.#time, m?.[4] ?? null, m?.[5] ?? null];
    };
    refresh = (a, what, v) => {
      a.#see();
      if (!what) a.#drop();
      else if (a.#id) $[what](a.#id, v);
      a.#settle();
    };
    /** Il registro dice che cosa è successo a un movimento. */
    hear = (id, ty) => {
      const a = moving.get(id);
      if (!a) return;
      const m = a.#see(), leave = () => {
        moving.delete(id);
        a.#id = 0;
      };
      if (ty === "gone") return leave();
      if (ty === "remove") {
        leave();
        if (a.#replace === "persisted") return a.#put();
        a.#replace = "removed";
      } else if (ty === "cancel") {
        leave();
        a.#reset();
      } else {
        if (!m) a.#hold = a.#rate < 0 ? 0 : ends(a.#effect);
        if (a.#state !== "finished") return;
        a.#tell();
        if (!ty || a.#over > 1) return;
        a.#over = 2;
        if (!m) leave();
      }
      emit(a, "AnimationPlaybackEvent", ty, { currentTime: a.#time, timelineTime: now() }, 0);
    };
    awake = () => {
      for (const a of [...waiting.keys()]) a.#wake();
    };
    /** L'oggetto di un movimento nato dai fogli di stile. */
    adopt = (id, sort, name, el, part) => {
      const [t, ...rows] = $.mRead(id), a = new (sort ? CSSAnimation : CSSTransition)(new KeyframeEffect(el, rows.map(([offset, easing, ...v]) => {
        const f = { offset, easing };
        for (let i = 0; i < v.length; i += 2) f[camel(v[i])] = v[i + 1];
        return f;
      }), { delay: t[0], endDelay: t[1], duration: t[2], iterations: t[3], iterationStart: t[4], direction: t[5], fill: t[6], easing: t[7], pseudoElement: PARTS[part] ?? undefined }));
      defineProperty(a, sort ? "animationName" : "transitionProperty", { value: name, configurable: true });
      a.#id = id;
      a.#see();
      moving.set(id, a);
      return a;
    };
  }
  constructor(effect = null, line = timeline) {
    super();
    this.#timeline = line;
    this.#take(effect);
  }
  #take(e) {
    if (e && owner(e)) owner(e).effect = null;
    this.#effect = e;
    if (e) own(e, this);
  }
  /** Prende lo stato dal registro, se c'è ancora: tutto il resto lavora su questa copia, e `#put` la riporta là. */
  #see() {
    const m = this.#id && $.mGet(this.#id);
    if (m === true) [this.#start, this.#hold, this.#wait] = [null, null, false];
    else if (m) [this.#start, this.#hold, this.#rate, this.#wait] = m;
    return m === true ? null : m || null;
  }
  #put() {
    if (!this.#id || !$.mGet(this.#id)) {
      if (this.#start === null && this.#hold === null) return;
      const e = this.#effect;
      this.#id = $.mNew(e?.target ?? null, Math.max(0, PARTS.indexOf(e?.pseudoElement ?? null)), e?._rows?.() ?? [], terms(e));
      moving.set(this.#id, this);
    }
    $.mSet(this.#id, this.#start, this.#hold, this.#rate, this.#wait);
  }
  #drop() {
    if (this.#id) $.mStop(this.#id);
    moving.delete(this.#id);
    this.#id = 0;
  }
  get #time() {
    if (this.#hold !== null || this.#start === null) return this.#hold;
    const t = (now() - this.#start) * this.#rate;
    return this.#rate < 0 ? Math.max(t, 0) : Math.min(t, ends(this.#effect));
  }
  get #state() {
    const t = this.#time, r = this.#rate;
    return t === null ? "idle" : this.#start === null && !this.#wait ? "paused" : (r > 0 && t >= ends(this.#effect)) || (r < 0 && t <= 0) ? "finished" : "running";
  }
  /** Dopo un cambio: chi è arrivato in fondo si ferma, gli altri corrono; `jump`: il suo tempo è stato deciso adesso. */
  #settle(jump) {
    const r = this.#rate;
    if (!this.#wait && this.#start !== null && r) {
      const t = jump && this.#hold !== null ? this.#hold : (now() - this.#start) * r;
      if (r > 0 ? t < ends(this.#effect) : t > 0) {
        if (jump && this.#hold !== null) this.#start = now() - this.#hold / r;
        this.#hold = null;
      } else if (jump) this.#hold = t;
    }
    this.#put();
    if (this.#state !== "finished") {
      if (this.#over) this.#done = later();
      this.#over = 0;
    } else if (!this.#over) P.resolve().then(() => this.#state === "finished" && this.#tell());
  }
  #tell() {
    this.#over ||= 1;
    this.#done.resolve(this);
  }
  #pend() {
    if (waiting.has(this)) return;
    const p = later();
    waiting.set(this, p);
    this.#ready = p.promise;
    $.mWait();
  }
  #wake() {
    this.#was = undefined;
    waiting.get(this)?.resolve(this);
    waiting.delete(this);
  }
  #reset() {
    waiting.get(this)?.reject(stopped());
    if (waiting.delete(this)) this.#ready = undefined;
    this.#done.reject(stopped());
    this.#done = later();
    this.#over = 0;
    this.#start = this.#hold = null;
    this.#wait = false;
  }
  /** Parte da dov'è; se è già in fondo, da capo. */
  #go(name, rewind) {
    const t = this.#time, r = this.#rate, end = ends(this.#effect);
    if (rewind && (t === null || (r < 0 ? t <= 0 || t > end : t < 0 || t >= end))) {
      if (r < 0 && end === Infinity) throw wrong(name, "Cannot play reversed Animation with infinite target effect end.");
      this.#hold = r < 0 ? end : 0;
    } else if (this.#hold === null) {
      if (rewind) return;
      this.#hold = t;
    }
    this.#start = null;
    this.#wait = true;
    this.#pend();
    this.#settle();
  }
  get effect() {
    return this.#effect;
  }
  set effect(e) {
    if (e === this.#effect) return;
    this.#see();
    if (this.#effect) own(this.#effect, null);
    this.#take(e);
    this.#drop();
    this.#settle();
  }
  get timeline() {
    return this.#timeline;
  }
  set timeline(v) {
    this.#timeline = v;
  }
  get playState() {
    this.#see();
    return this.#state;
  }
  get pending() {
    return waiting.has(this);
  }
  get replaceState() {
    return this.#replace;
  }
  get finished() {
    return this.#done.promise;
  }
  get ready() {
    return (this.#ready ??= P.resolve(this));
  }
  get startTime() {
    this.#see();
    return this.#start;
  }
  set startTime(v) {
    this.#see();
    const t = this.#time;
    this.#start = v == null ? null : +v;
    if (this.#start === null) this.#hold = t;
    else if (this.#rate) this.#hold = null;
    this.#wait = false;
    this.#wake();
    this.#settle(true);
  }
  get currentTime() {
    this.#see();
    return this.#time;
  }
  set currentTime(v) {
    this.#see();
    if (v != null) this.#seek(+v);
    else if (this.#time !== null) bad("Failed to set the 'currentTime' property on 'Animation': currentTime may not be changed from resolved to unresolved");
  }
  #seek(t) {
    if (this.#start === null && !this.#wait) this.#wake();
    if (this.#hold !== null || this.#start === null || !this.#rate) this.#hold = t;
    else this.#start = now() - t / this.#rate;
    this.#settle(true);
  }
  get playbackRate() {
    this.#see();
    return this.#was ?? this.#rate;
  }
  set playbackRate(r) {
    this.#see();
    const t = this.#time;
    this.#was = undefined;
    this.#rate = +r;
    if (t !== null) this.#seek(t);
  }
  updatePlaybackRate(r) {
    this.#see();
    const t = this.#time, s = this.#state;
    if (s === "idle" || s === "paused") {
      this.#rate = +r;
      return this.#put();
    }
    this.#was ??= this.#rate;
    this.#rate = +r;
    this.#hold = t;
    this.#go("updatePlaybackRate");
  }
  play() {
    this.#see();
    this.#go("play", true);
  }
  reverse() {
    this.#see();
    const t = this.#time, r = this.#rate;
    this.#was ??= r;
    this.#rate = -r;
    this.#hold = t;
    try {
      this.#go("reverse", true);
    } catch (e) {
      this.#rate = r;
      this.#was = undefined;
      throw e;
    }
  }
  pause() {
    this.#see();
    const t = this.#time, back = this.#rate < 0, end = ends(this.#effect);
    if (this.#state === "paused") return;
    if (t === null && back && end === Infinity) throw wrong("pause", "Cannot play reversed Animation with infinite target effect end.");
    this.#hold = t ?? (back ? end : 0);
    this.#start = null;
    this.#wait = false;
    this.#pend();
    this.#settle();
  }
  finish() {
    this.#see();
    const r = this.#rate, end = ends(this.#effect);
    if (!r) throw wrong("finish", "Cannot finish Animation with a playbackRate of 0.");
    if (r > 0 && end === Infinity) throw wrong("finish", "Cannot finish Animation with an infinite target effect end.");
    this.#hold = r > 0 ? end : 0;
    this.#start = now() - this.#hold / r;
    this.#wait = false;
    this.#wake();
    this.#settle(true);
    this.#tell();
  }
  cancel() {
    this.#see();
    if (this.#state !== "idle") {
      this.#reset();
      task(emit, this, "AnimationPlaybackEvent", "cancel", { currentTime: null, timelineTime: now() }, 0);
    }
    if (this.#id) $.mStop(this.#id);
  }
  persist() {
    if (this.#replace === "removed") this.#put();
    this.#replace = "persisted";
  }
  commitStyles() {
    const e = this.#effect, el = e?.target;
    if (!el?.isConnected) throw wrong("commitStyles", "Target element is not rendered.");
    const s = getComputedStyle(el), names = new Set(e._rows().flatMap((r) => r.slice(2).filter((_, i) => i % 2 === 0)));
    for (const k of names) el.style.setProperty(k, s.getPropertyValue(k));
  }
}
ons(Animation.prototype, "finish cancel remove");
class CSSTransition extends Animation {}
class CSSAnimation extends Animation {}
class AnimationTimeline {
  get currentTime() {
    return now();
  }
}
class DocumentTimeline extends AnimationTimeline {}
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

const UNITS = ["", "", "%", "em", "ex", "px", "cm", "mm", "in", "pt", "pc"], PX = { cm: 96 / 2.54, mm: 96 / 25.4, in: 96, pt: 4 / 3, pc: 16 };
const box = (el) => {
  const [x = 0, y = 0, width = 0, height = 0] = (el.getAttribute("viewBox") ?? "").trim().split(/[\s,]+/).map(Number);
  return { x, y, width, height };
};
const liveBox = (el) => {
  const o = {};
  for (const k of keys(box(el))) defineProperty(o, k, { get: () => box(el)[k], set: (v) => el.setAttribute("viewBox", Object.values({ ...box(el), [k]: +v }).join(" ")), enumerable: true });
  return o;
};
class SVGLength {
  #el;
  #k;
  #text = "0";
  constructor(el, k) {
    this.#el = el;
    this.#k = k;
  }
  /** Quanti px vale l'unità in cui è scritta. */
  get #px() {
    const u = UNITS[this.unitType], el = this.#el, k = this.#k ?? "";
    if (u === "em" || u === "ex") return (el ? parseFloat(getComputedStyle(el).fontSize) : 16) / (u === "ex" ? 2 : 1);
    if (u !== "%") return PX[u] ?? 1;
    const o = el?.ownerSVGElement, v = o ? box(o) : {}, { width: w = 0, height: h = 0 } = v.width && v.height ? v : (o ?? el)?.getBoundingClientRect() ?? {};
    return (/x|^width|Width$/.test(k) ? w : /y|^height|Height$/.test(k) ? h : Math.hypot(w, h) / Math.SQRT2) / 100;
  }
  get valueAsString() {
    const el = this.#el, k = this.#k;
    return el ? el.getAttribute(k) ?? (el.localName === "svg" && (k === "width" || k === "height") ? "100%" : "0") : this.#text;
  }
  set valueAsString(v) {
    if (this.#el) this.#el.setAttribute(this.#k, v);
    else this.#text = String(v);
  }
  get unitType() {
    return UNITS.lastIndexOf(this.valueAsString.match(/[a-z%]*$/i)[0].toLowerCase());
  }
  get valueInSpecifiedUnits() {
    return parseFloat(this.valueAsString) || 0;
  }
  set valueInSpecifiedUnits(v) {
    this.valueAsString = v + UNITS[this.unitType];
  }
  get value() {
    return this.valueInSpecifiedUnits * this.#px;
  }
  set value(v) {
    this.valueInSpecifiedUnits = v / this.#px;
  }
  newValueSpecifiedUnits(type, v) {
    this.valueAsString = v + UNITS[type];
  }
  convertToSpecifiedUnits(type) {
    const v = this.value;
    this.newValueSpecifiedUnits(type, 1);
    this.value = v;
  }
}
class SVGAnimatedLength {
  constructor(el, k) {
    const v = new SVGLength(el, k);
    read(this, { baseVal: v, animVal: v });
  }
}
class SVGAnimatedString {
  constructor(el, k) {
    const d = { get: () => el.getAttribute(k) ?? (k === "href" ? el.getAttribute("xlink:href") : null) ?? "", set: (v) => el.setAttribute(k, v), enumerable: true };
    defineProperty(this, "baseVal", d);
    defineProperty(this, "animVal", { get: d.get, enumerable: true });
  }
}
let owned, written;
class SVGTransform {
  #at = "";
  #own;
  constructor() {
    assign(this, { type: 1, matrix: new DOMMatrix(), angle: 0 });
  }
  static {
    ["UNKNOWN", "MATRIX", "TRANSLATE", "SCALE", "ROTATE", "SKEWX", "SKEWY"].forEach((k, value) => [this, this.prototype].forEach((o) => defineProperty(o, `SVG_TRANSFORM_${k}`, { value, enumerable: true })));
    owned = (t, f) => void (t.#own = f);
    written = (t) => t.#text();
  }
  #to(type, matrix, angle = 0, at = "") {
    assign(this, { type, matrix, angle });
    this.#at = at;
    this.#own?.();
  }
  setMatrix(m) {
    this.#to(1, new DOMMatrix(m));
  }
  setTranslate(x, y = 0) {
    this.#to(2, new DOMMatrix().translate(x, y));
  }
  setScale(x, y = x) {
    this.#to(3, new DOMMatrix().scale(x, y));
  }
  setRotate(a, x = 0, y = 0) {
    this.#to(4, new DOMMatrix().translate(x, y).rotate(a).translate(-x, -y), a, x || y ? ` ${x} ${y}` : "");
  }
  setSkewX(a) {
    this.#to(5, new DOMMatrix().skewX(a), a);
  }
  setSkewY(a) {
    this.#to(6, new DOMMatrix().skewY(a), a);
  }
  #text() {
    const { a, b, c, d, e, f } = this.matrix, g = this.angle;
    return ["", `matrix(${a} ${b} ${c} ${d} ${e} ${f})`, `translate(${e} ${f})`, `scale(${a} ${d})`, `rotate(${g}${this.#at})`, `skewX(${g})`, `skewY(${g})`][this.type];
  }
}
/** L'attributo `transform` come elenco: cambiarne un pezzo riscrive l'attributo. */
class SVGTransformList {
  #el;
  #text = "";
  #all = [];
  constructor(el) {
    this.#el = el;
  }
  see() {
    const text = this.#el.getAttribute("transform") ?? "";
    if (text !== this.#text) {
      this.#all = [];
      for (const [, k, v] of text.matchAll(/(\w+)\s*\(([^)]*)\)/g)) {
        const t = new SVGTransform(), n = v.trim().split(/[\s,]+/).map(Number);
        t[`set${k[0].toUpperCase()}${k.slice(1)}`]?.(...(k === "matrix" ? [n] : n));
        this.#all.push(t);
      }
      this.#own(text);
    }
    return this;
  }
  #own(text) {
    this.#text = text;
    this.#all.forEach((t) => owned(t, () => this.#put()));
    keys(this).forEach((k) => delete this[k]);
    assign(this, this.#all);
  }
  #put(back) {
    this.#own(this.#all.map(written).join(" "));
    if (this.#text) this.#el.setAttribute("transform", this.#text);
    else this.#el.removeAttribute("transform");
    return back;
  }
  #cut(i, n, ...t) {
    if (i >= this.see().#all.length + (n ? 0 : 1)) throw new DOMException(`The index provided (${i}) is greater than or equal to the maximum bound (${this.#all.length}).`, "IndexSizeError");
    const out = this.#all.splice(i, n, ...t);
    return this.#put(t[0] ?? out[0]);
  }
  get numberOfItems() {
    return this.see().#all.length;
  }
  get length() {
    return this.numberOfItems;
  }
  getItem(i) {
    if (i >= this.numberOfItems) throw new DOMException(`The index provided (${i}) is greater than or equal to the maximum bound (${this.#all.length}).`, "IndexSizeError");
    return this.#all[i];
  }
  clear() {
    this.#all = [];
    this.#put();
  }
  initialize(t) {
    this.#all = [];
    return this.#cut(0, 0, t);
  }
  appendItem(t) {
    return this.#cut(this.numberOfItems, 0, t);
  }
  insertItemBefore(t, i) {
    return this.#cut(Math.min(i, this.numberOfItems), 0, t);
  }
  replaceItem(t, i) {
    return this.#cut(i, 1, t);
  }
  removeItem(i) {
    return this.#cut(i, 1);
  }
  createSVGTransformFromMatrix(m) {
    const t = new SVGTransform();
    t.setMatrix(m);
    return t;
  }
  consolidate() {
    if (!this.numberOfItems) return null;
    const t = this.createSVGTransformFromMatrix(this.#all.reduce((m, t) => m.multiply(t.matrix), new DOMMatrix()));
    this.#all = [t];
    return this.#put(t);
  }
  [iter]() {
    return this.see().#all[iter]();
  }
}
const flat = (el) => ($.flatPath(el) ?? []);

give({
  DOMRectReadOnly, DOMRect, DOMPointReadOnly, DOMPoint, DOMMatrixReadOnly, DOMMatrix, WebKitCSSMatrix: DOMMatrix, AbstractRange, StaticRange, Range, Selection, NodeFilter, TreeWalker, NodeIterator, DOMParser, XMLSerializer, DOMImplementation, XPathResult,
  AnimationEffect, KeyframeEffect, Animation, CSSTransition, CSSAnimation, AnimationTimeline, DocumentTimeline, ShadowRoot, SVGLength, SVGAnimatedLength, SVGAnimatedString, SVGTransform, SVGTransformList,
});

/** Chiama con l'elemento come primo argomento. */
const on = (f) => function (...a) {
  return f(this, ...a);
};
/** Le figure che si possono copiare (`js/clone.rs`), e i numeri di cui sono fatte. */
const packs = {};
for (const [f, ...all] of [[(r) => [r.x, r.y, r.width, r.height], DOMRect, DOMRectReadOnly], [(p) => [p.x, p.y, p.z, p.w], DOMPoint, DOMPointReadOnly], [(m) => [[...m._m]], DOMMatrix, DOMMatrixReadOnly]])
  for (const C of all) {
    packs[`<${C.name}`] = f;
    packs[`>${C.name}`] = (...v) => new C(...v);
  }
return {
  ...packs,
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
  animations: on((el, o) => {
    if (!el.isConnected) return [];
    for (const id of moving.keys()) if (!$.mGet(id)) moving.delete(id);
    const v = $.mList(el, el === document || !!o?.subtree), r = [];
    for (let i = 0; i < v.length; i += 5) r.push(moving.get(v[i]) ?? adopt(...v.slice(i, i + 5)));
    return r;
  }),
  motion: hear,
  launched: awake,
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
    if (k === "transform") {
      const v = (m[k] ??= new SVGTransformList(el));
      return read({}, { baseVal: () => v.see(), animVal: () => v.see() });
    }
    return (m[k] ??= k === "class" || k === "href" ? new SVGAnimatedString(el, k) : k === "viewBox" ? read({}, { baseVal: liveBox(el), animVal: liveBox(el) }) : new SVGAnimatedLength(el, k));
  }),
  bbox: on((el) => {
    const m = $.svgBox(el);
    return new DOMRect(...m);
  }),
  ctm: on((el, page) => new DOMMatrix($.svgMatrix(el, page))),
  /** `createSVG…` */
  shape: (k, m) => {
    if (k === "Transform") return new SVGTransformList().createSVGTransformFromMatrix(m);
    return k === "Point" ? new DOMPoint() : k === "Matrix" ? new DOMMatrix() : k === "Rect" ? new DOMRect() : k === "Length" ? new SVGLength() : { value: 0 };
  },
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
