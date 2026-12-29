// Quello che sta attorno a un disegno su `<canvas>`: i pixel in un elenco, le immagini pronte da copiare, i fogli che non
// stanno in nessuna pagina. Il disegno è tutto in `canvas.rs`.
(($) => {
"use strict";
const { give, task, Promise: P, DOMException, Blob } = ($.use(0), $.use(2), $);
const T = TypeError, EventTarget = $.face("EventTarget").constructor, NEW = {};
const no = (name, what, why) => {
  throw name === "TypeError" ? new T(`Failed to ${what}: ${why}`) : new DOMException(`Failed to ${what}: ${why}`, name);
};
const need = (a, n, what) => {
  if (a.length < n) no("TypeError", what, `${n} argument${n > 1 ? "s" : ""} required, but only ${a.length} present.`);
};
const on = (f) => function (...a) {
  return f(this, ...a);
};

class ImageData {
  constructor(a, b, c) {
    const what = "construct 'ImageData'";
    need(arguments, 2, what);
    let data = a, width = b >>> 0, height;
    if (a instanceof Uint8ClampedArray) {
      const n = a.length / 4;
      if (!n) no("InvalidStateError", what, "The input data has zero elements.");
      if (n % 1) no("InvalidStateError", what, "The input data length is not a multiple of 4.");
      if (!width) no("IndexSizeError", what, "The source width is zero or not a number.");
      if (n % width) no("IndexSizeError", what, "The input data length is not a multiple of (4 * width).");
      height = n / width;
      if (c !== undefined && typeof c !== "object" && c >>> 0 !== height) no("IndexSizeError", what, "The input data length is not equal to (4 * width * height).");
    } else {
      [width, height] = [a >>> 0, width];
      if (!width) no("IndexSizeError", what, "The source width is zero or not a number.");
      if (!height) no("IndexSizeError", what, "The source height is zero or not a number.");
      data = new Uint8ClampedArray(width * height * 4);
    }
    // si leggono a ogni pixel: proprietà semplici
    const own = { data, width, height, colorSpace: "srgb" };
    for (const k in own) Object.defineProperty(this, k, { value: own[k], enumerable: true });
  }
}

/** Un'immagine pronta da copiare: un foglio che nessuno può più cambiare. */
let take;
class ImageBitmap {
  #w;
  #h;
  #el;
  constructor(k, el) {
    if (k !== NEW) no("TypeError", "construct 'ImageBitmap'", "Illegal constructor");
    $.setSheet(this, (this.#el = el));
    [this.#w, this.#h] = $.sizeOf(el) ?? [0, 0];
  }
  static {
    take = (b) => {
      const el = b.#el;
      b.close();
      return el;
    };
  }
  get width() {
    return this.#w;
  }
  get height() {
    return this.#h;
  }
  close() {
    $.setSheet(this, (this.#el = null));
    this.#w = this.#h = 0;
  }
}
/** Il contesto che mostra immagini già pronte, senza disegnare. */
class ImageBitmapRenderingContext {
  #el;
  constructor(k, el) {
    if (k !== NEW) no("TypeError", "construct 'ImageBitmapRenderingContext'", "Illegal constructor");
    this.#el = el;
  }
  get canvas() {
    return this.#el;
  }
  transferFromImageBitmap(b) {
    const what = "execute 'transferFromImageBitmap' on 'ImageBitmapRenderingContext'";
    if (b && !(b instanceof ImageBitmap)) no("TypeError", what, "parameter 1 is not of type 'ImageBitmap'.");
    const el = b ? take(b) : $.sheet(this.#el.width, this.#el.height);
    if (!el) no("InvalidStateError", what, "The input ImageBitmap has been detached");
    $.moveSheet(el, this.#el);
  }
}

const createImageBitmap = async function (src, ...a) {
  const what = "execute 'createImageBitmap' on 'Window'";
  need(arguments, 1, what);
  const cut = a.length > 3, o = (cut ? a[4] : a[0]) ?? {};
  let el = src;
  if (src instanceof ImageData) {
    el = $.sheet(src.width, src.height);
    put(el.getContext("2d"), src, 0, 0);
  } else if (src instanceof Blob) {
    el = $.decodeSheet(await src.bytes());
    if (!el) throw new DOMException("The source image could not be decoded.", "InvalidStateError");
  }
  const size = $.sizeOf(el);
  if (!size) no("InvalidStateError", what, "The provided element's image is not complete.");
  let [x, y, w, h] = cut ? a.map((v) => v | 0) : [0, 0, ...size];
  if (!w || !h) throw new RangeError(`Failed to ${what}: The crop rect ${w ? "height" : "width"} is 0.`);
  [x, y, w, h] = [Math.min(x, x + w), Math.min(y, y + h), Math.abs(w), Math.abs(h)];
  let { resizeWidth: rw, resizeHeight: rh, resizeQuality: q, imageOrientation: turn } = o;
  if (rw === 0 || rh === 0) no("InvalidStateError", what, `The resize ${rw === 0 ? "width" : "height"} is equal to 0`);
  rw ??= rh ? Math.ceil((w * rh) / h) : w;
  rh ??= rw !== w ? Math.ceil((h * rw) / w) : h;
  return new ImageBitmap(NEW, $.copySheet(el, x, y, w, h, rw, rh, q !== "pixelated", turn === "flipY"));
};

const blob = (el, type, q) => {
  const r = $.snap(el, type, q);
  return r && new Blob([r[0]], { type: r[1] });
};
class OffscreenCanvas extends EventTarget {
  #el;
  #ctx = null;
  constructor(w, h) {
    const what = "construct 'OffscreenCanvas'";
    need(arguments, 2, what);
    super();
    if (w !== NEW && !(w >= 0 && h >= 0 && w < 2 ** 32 && h < 2 ** 32)) no("TypeError", what, "Value is outside the 'unsigned long' value range.");
    this.#el = w === NEW ? h : $.sheet(w, h);
    $.setSheet(this, this.#el);
  }
  get width() {
    return this.#el.width;
  }
  set width(v) {
    this.#el.setAttribute("width", v >>> 0);
  }
  get height() {
    return this.#el.height;
  }
  set height(v) {
    this.#el.setAttribute("height", v >>> 0);
  }
  getContext(k, o) {
    if (!/^(2d|webgl2?|webgpu|bitmaprenderer)$/.test(k)) no("TypeError", "execute 'getContext' on 'OffscreenCanvas'", `The provided value '${k}' is not a valid enum value of type OffscreenRenderingContextType.`);
    const c = $.contextOf(this.#el, k, o);
    if (c) $.setOwner((this.#ctx = c), this);
    return c;
  }
  transferToImageBitmap() {
    if (!this.#ctx) no("InvalidStateError", "execute 'transferToImageBitmap' on 'OffscreenCanvas'", "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context");
    const el = $.sheet(this.width, this.height);
    $.moveSheet(this.#el, el);
    return new ImageBitmap(NEW, el);
  }
  async convertToBlob({ type, quality } = {}) {
    if (!this.#ctx) no("InvalidStateError", "execute 'convertToBlob' on 'OffscreenCanvas'", "The OffscreenCanvas has no rendering context.");
    const b = blob(this.#el, type, quality);
    if (!b) no("IndexSizeError", "execute 'convertToBlob' on 'OffscreenCanvas'", "The size of the OffscreenCanvas is zero.");
    return b;
  }
}

// ── Pixel ───────────────────────────────────────────────────────────────────────────────────────

const CTX = "' on 'CanvasRenderingContext2D'";
const sides = (w, h, what) => {
  [w, h] = [w | 0, h | 0];
  if (!w || !h) no("IndexSizeError", what, `The source ${w ? "height" : "width"} is 0.`);
  return [w, h];
};
const put = (ctx, d, x, y, dx = 0, dy = 0, dw = d.width, dh = d.height) => {
  if (dw < 0) [dx, dw] = [dx + dw, -dw];
  if (dh < 0) [dy, dh] = [dy + dh, -dh];
  const [l, t] = [Math.max(dx, 0), Math.max(dy, 0)];
  $.putPixels(ctx, d.data, d.width, x, y, l, t, Math.min(dx + dw, d.width) - l, Math.min(dy + dh, d.height) - t);
};

give({ ImageData, ImageBitmap, ImageBitmapRenderingContext, OffscreenCanvas, OffscreenCanvasRenderingContext2D: $.face("CanvasRenderingContext2D").constructor, createImageBitmap });
return {
  getTransform: on((c) => new $.DOMMatrix($.mapOf(c))),
  getContextAttributes: on((c) => ({ alpha: !$.isSolid(c), colorSpace: "srgb", colorType: "unorm8", desynchronized: false, willReadFrequently: false })),
  createImageData: on((c, ...a) => {
    const what = `execute 'createImageData${CTX}`;
    need(a, 1, what);
    if (a[0] instanceof ImageData) return new ImageData(a[0].width, a[0].height);
    need(a, 2, what);
    return new ImageData(...sides(a[0], a[1], what).map(Math.abs));
  }),
  getImageData: on((c, ...a) => {
    const what = `execute 'getImageData${CTX}`;
    need(a, 4, what);
    let [x, y] = [a[0] | 0, a[1] | 0], [w, h] = sides(a[2], a[3], what);
    if (w < 0) [x, w] = [x + w, -w];
    if (h < 0) [y, h] = [y + h, -h];
    return new ImageData($.pixels(c, x, y, w, h), w);
  }),
  putImageData: on((c, d, ...a) => {
    const what = `execute 'putImageData${CTX}`;
    need([d, ...a], 3, what);
    if (!(d instanceof ImageData)) no("TypeError", what, "parameter 1 is not of type 'ImageData'.");
    put(c, d, ...a.slice(0, 6).map((v) => v | 0));
  }),
  toBlob: on((el, f, type, q) => {
    if (typeof f !== "function") no("TypeError", "execute 'toBlob' on 'HTMLCanvasElement'", "parameter 1 is not of type 'Function'.");
    const b = blob(el, type, q);
    task(f, b);
  }),
  transferControlToOffscreen: on((el) => new OffscreenCanvas(NEW, el)),
  bitmaprenderer: on((el) => new ImageBitmapRenderingContext(NEW, el)),
  "<ImageData": (d) => [d.data, d.width],
  ">ImageData": (data, w) => new ImageData(data, w),
};
})
