//! Il minimo di OpenGL con cui un'app compone la sua finestra: carica un'immagine e la copia sullo schermo (Qt lo fa appena dentro
//! c'è un riquadro 3D, anche nascosto). Tutto il resto risponde di no, con la ragione: il 3D vero è del nostro motore grafico.
use crate::coll::{field, keep};
use crate::objc::*;
use crate::view::{self, surface};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

const SHADERS: [&str; 2] = ["textureTransform * vec3(textureCoord,1.0)", "tmpFragColor = texture"];
const ONLY: &[u8] = b"HaikuOS: per ora si sa solo copiare un'immagine\0";
/// Nomi di ciò che un programma legge: due per vertice, poi quelli uguali per tutti.
const NAMES: [&str; 7] = ["vertexCoord", "textureCoord", "vertexTransform", "textureTransform", "textureSampler", "swizzle", "opacity"];

/// Punti come arrivano; `rgba`: il rosso è il primo byte.
#[derive(Default)]
struct Tex { w: usize, h: usize, px: Vec<u32>, rgba: bool }
#[derive(Default)]
struct Shader { code: String, kind: usize, ok: bool }
#[derive(Clone, Copy)]
struct Prog { parts: usize, ok: bool, four: [f32; 16], three: [f32; 9], swap: bool, alpha: f32 }
/// Da dove si leggono i vertici: memoria (o posto nel blocco), quanti numeri, ogni quanti byte, quale blocco.
#[derive(Clone, Copy)]
struct Attr { at: usize, n: usize, step: usize, buf: usize }
/// I contesti di un'app vedono tutti le stesse cose: qui stanno una volta sola.
struct Gl { now: Ref, tex: Vec<Tex>, bufs: Vec<Vec<u8>>, shaders: Vec<Shader>, progs: Vec<Prog>, attrs: [Attr; 2], bound: usize, buf: usize, prog: usize, port: [i32; 4], clip: Option<[i32; 4]>, cut: [i32; 4], blend: bool, flat: bool, clear: u32, row: usize }
static mut G: Gl = Gl { now: 0, tex: Vec::new(), bufs: Vec::new(), shaders: Vec::new(), progs: Vec::new(), attrs: [Attr { at: 0, n: 0, step: 0, buf: 0 }; 2], bound: 0, buf: 0, prog: 0, port: [0; 4], clip: None, cut: [0; 4], blend: false, flat: false, clear: 0xFF00_0000, row: 0 };
unsafe fn g() -> &'static mut Gl { &mut *&raw mut G }
/// L'oggetto numero `n` di un elenco (da 1).
fn nth<T>(v: &mut [T], n: usize) -> Option<&mut T> { v.get_mut(n.wrapping_sub(1)) }
unsafe fn fresh<T: Default>(v: &mut Vec<T>, n: i32, out: *mut u32) { for i in 0..n.max(0) as usize { v.push(T::default()); *out.add(i) = v.len() as u32; } }
unsafe fn free<T: Default>(v: &mut [T], n: i32, ids: *const u32) { for i in 0..n.max(0) as usize { if let Some(t) = nth(v, *ids.add(i) as usize) { *t = T::default(); } } }
fn turned(p: u32) -> u32 { p & 0xFF00_FF00 | (p & 0xFF) << 16 | p >> 16 & 0xFF }

class! { NSOpenGLPixelFormat: NSObject, 1;
    // Chi vuole OpenGL 3 o 4 sa già adesso che non c'è.
    - "initWithAttributes:"(o, a: *const u32) -> Ref { let mut i = 0; while *a.add(i) != 0 { if *a.add(i) == 99 && *a.add(i + 1) >= 0x3200 { objc_release(o); return 0; } i += 1; } o }
    - "getValues:forAttribute:forVirtualScreen:"(_o, v: *mut i32, k: u32, _s: i32) { *v = match k { 8 => 24, 11 | 13 => 8, 12 => 24, 5 => 1, _ => 0 }; }
    - "numberOfVirtualScreens"(_o) -> i32 { 1 }
}
// La vista (senza tenerla), la tela, il formato.
class! { NSOpenGLContext: NSObject, 3 dies gone;
    + "currentContext"(_c) -> Ref { g().now } + "clearCurrentContext"(_c) { g().now = 0; }
    - "initWithFormat:shareContext:"(o, f: Ref, _s: Ref) -> Ref { if f == 0 { objc_release(o); return 0; } keep(o, 3, f); o }
    - "makeCurrentContext"(o) { g().now = o; fit(o); } - "update"(o) { fit(o); } - "pixelFormat"(o) -> Ref { field(o, 3) } - "currentVirtualScreen"(_o) -> i32 { 0 } - "setCurrentVirtualScreen:"(_o, _n: i32) {}
    - "view"(o) -> Ref { objc_loadWeak((o + 8) as *mut Ref) } - "setView:"(o, v: Ref) { objc_storeWeak((o + 8) as *mut Ref, v); fit(o); } - "clearDrawable"(o) { objc_storeWeak((o + 8) as *mut Ref, 0); keep(o, 2, 0); }
    - "setValues:forParameter:"(_o, _v: *const i32, _k: u32) {} - "getValues:forParameter:"(_o, v: *mut i32, _k: u32) { *v = 0; } - "CGLContextObj"(o) -> Ref { o }
    - "flushBuffer"(o) { let v = send!(o, "view"); if v != 0 { view::flash(v, field(o, 2)); } }
}
unsafe extern "C" fn gone(o: Ref) { if g().now == o { g().now = 0; } objc_destroyWeak((o + 8) as *mut Ref); objc_release(field(o, 2)); objc_release(field(o, 3)) }
/// La tela, grande come la vista.
unsafe fn fit(o: Ref) {
    let v = send!(o, "view");
    if v == 0 { return; }
    let b = view::bounds(v).size;
    let (w, h) = (b.w.clamp(1.0, 16384.0) as usize, b.h.clamp(1.0, 16384.0) as usize);
    if surface(field(o, 2)).is_none_or(|s| (s.w, s.h) != (w, h)) { let s = view::sheet_of(w, h); keep(o, 2, s); objc_release(s); }
}
/// Il rettangolo della tela dove si può scrivere, con le y in giù.
unsafe fn open(s: &view::Surface, r: [i32; 4]) -> [i32; 4] {
    let r = match g().clip { Some(c) => [r[0].max(c[0]), r[1].max(c[1]), (r[0] + r[2]).min(c[0] + c[2]), (r[1] + r[3]).min(c[1] + c[3])], None => [r[0], r[1], r[0] + r[2], r[1] + r[3]] };
    let (w, h) = (s.w as i32, s.h as i32);
    [r[0].max(0), h - r[3].min(h), r[2].min(w), h - r[1].max(0)]
}
/// Dove finisce il vertice `i` nella vista, e quale punto dell'immagine vuole (da 0 a 1).
unsafe fn corner(p: &Prog, i: usize) -> Option<[f32; 4]> {
    let read = |a: Attr| {
        let mut v = [0.0f32, 0.0, 0.0, 1.0];
        let at = a.at + i * a.step;
        let end = at + a.n * 4;
        let from = if a.buf == 0 { at as *const u8 } else { nth(&mut g().bufs, a.buf).filter(|b| end <= b.len())?.as_ptr().add(at) };
        for k in 0..a.n.min(4) { v[k] = (from as *const f32).add(k).read_unaligned(); }
        Some(v)
    };
    let (v, t) = (read(g().attrs[0])?, read(g().attrs[1])?);
    let (m, n, q) = (&p.four, &p.three, g().port);
    let row = |r: usize| m[r] * v[0] + m[r + 4] * v[1] + m[r + 8] * v[2] + m[r + 12];
    let w = row(3);
    if w == 0.0 { return None; }
    let uv = |r: usize| n[r] * t[0] + n[r + 3] * t[1] + n[r + 6];
    Some([q[0] as f32 + (row(0) / w + 1.0) / 2.0 * q[2] as f32, q[1] as f32 + (row(1) / w + 1.0) / 2.0 * q[3] as f32, uv(0), uv(1)])
}
/// Un rettangolo di due triangoli: basta il primo vertice e il più lontano.
unsafe fn copy(first: usize, n: usize) {
    let (Some(s), Some(&mut p)) = (surface(field(g().now, 2)), nth(&mut g().progs, g().prog)) else { return };
    let v: Vec<[f32; 4]> = (first..first + n).filter_map(|i| corner(&p, i)).collect();
    let (Some(a), Some(t)) = (v.first(), nth(&mut g().tex, g().bound)) else { return };
    let far = |c: &&[f32; 4]| ((c[0] - a[0]).abs() + (c[1] - a[1]).abs()) as i64;
    let b = v.iter().max_by_key(far).unwrap_or(a);
    if t.px.is_empty() || a[0] == b[0] || a[1] == b[1] { return; }
    let round = |x: f32| libm::roundf(x) as i32;
    let (l, d) = (round(a[0].min(b[0])), round(a[1].min(b[1])));
    let [x0, y0, x1, y1] = open(s, [l, d, round(a[0].max(b[0])) - l, round(a[1].max(b[1])) - d]);
    if x0 >= x1 { return; }
    let (ku, kv) = ((b[2] - a[2]) / (b[0] - a[0]), (b[3] - a[3]) / (b[1] - a[1]));
    let (swap, blend, alpha) = (t.rgba != p.swap, g().blend, (p.alpha.clamp(0.0, 1.0) * 255.0) as u32);
    let u: Vec<usize> = (x0..x1).map(|x| ((a[2] + (x as f32 + 0.5 - a[0]) * ku) * t.w as f32).clamp(0.0, t.w as f32 - 1.0) as usize).collect();
    for y in y0..y1 {
        let q = ((a[3] + ((s.h as i32 - y) as f32 - 0.5 - a[1]) * kv) * t.h as f32).clamp(0.0, t.h as f32 - 1.0) as usize;
        let from = &t.px[q * t.w..][..t.w];
        let to = core::slice::from_raw_parts_mut((s.at as *mut u32).add(y as usize * s.step / 4 + x0 as usize), u.len());
        for (d, &x) in to.iter_mut().zip(&u) {
            let c = if swap { turned(from[x]) } else { from[x] };
            *d = 0xFF00_0000 | if !blend { c } else {
                let k = (c >> 24) * alpha / 255;
                let c = if g().flat { quartz::part(c | 0xFF00_0000, k) } else { c & 0xFF_FFFF | k << 24 };
                quartz::over(*d, c)
            };
        }
    }
}
unsafe fn place(p: usize, n: *const u8, from: usize) -> i32 { let n = text(n); if nth(&mut g().progs, p).is_none() { return -1; } NAMES.iter().position(|k| *k == n).filter(|i| (*i < 2) == (from == 0)).map_or(-1, |i| (i - from) as i32) }
unsafe fn log(ok: bool, max: i32, n: *mut i32, out: *mut u8) { let k = if ok || max < 1 { 0 } else { (max as usize - 1).min(ONLY.len() - 1) }; if max > 0 { core::ptr::copy_nonoverlapping(ONLY.as_ptr(), out, k); *out.add(k) = 0; } if !n.is_null() { *n = k as i32; } }
unsafe fn load(x: usize, y: usize, w: usize, h: usize, form: u32, px: *const u8) {
    let row = if g().row == 0 { w } else { g().row };
    let Some(t) = nth(&mut g().tex, g().bound) else { return };
    if px.is_null() || x + w > t.w || y + h > t.h { return; }
    t.rgba = form == 0x1908;
    for i in 0..h { core::ptr::copy_nonoverlapping(px.add(i * row * 4), t.px.as_mut_ptr().add((y + i) * t.w + x).cast(), w * 4); }
}

c! {
    fn glGetString(k: u32) -> *const u8 { (match k { 0x1F00 => "HaikuOS\0", 0x1F01 => "Copia di immagini\0", 0x1F02 => "2.1 HaikuOS\0", 0x8B8C => "1.20\0", 0x1F03 => "\0", _ => return core::ptr::null() }).as_ptr() }
    fn glGetIntegerv(k: u32, v: *mut i32) { if k == 0x0BA2 { return core::ptr::copy_nonoverlapping(g().port.as_ptr(), v, 4); } *v = match k { 0x0D33 => 16384, 0x8872 => 1, 0x8869 => 2, 0x8069 => g().bound as i32, 0x8B8D => g().prog as i32, 0x8894 => g().buf as i32, _ => 0 }; }
    fn glViewport(x: i32, y: i32, w: i32, h: i32) { g().port = [x, y, w, h]; }
    fn glScissor(x: i32, y: i32, w: i32, h: i32) { g().cut = [x, y, w, h]; if g().clip.is_some() { g().clip = Some(g().cut); } }
    fn glEnable(k: u32) { match k { 0x0BE2 => g().blend = true, 0x0C11 => g().clip = Some(g().cut), _ => {} } } fn glDisable(k: u32) { match k { 0x0BE2 => g().blend = false, 0x0C11 => g().clip = None, _ => {} } }
    fn glIsEnabled(k: u32) -> bool { match k { 0x0BE2 => g().blend, 0x0C11 => g().clip.is_some(), _ => false } }
    fn glBlendFunc(s: u32, _d: u32) { g().flat = s == 0x0302; } fn glBlendFuncSeparate(s: u32, _d: u32, _a: u32, _b: u32) { g().flat = s == 0x0302; }
    fn glClearColor(r: f32, v: f32, b: f32, _a: f32) { let k = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32; g().clear = 0xFF00_0000 | k(r) << 16 | k(v) << 8 | k(b); }
    fn glClear(k: u32) { if k & 0x4000 != 0 { if let Some(s) = surface(field(g().now, 2)) { let [x, y, r, b] = open(s, [0, 0, s.w as i32, s.h as i32]); for y in y..b { if x < r { core::slice::from_raw_parts_mut((s.at as *mut u32).add(y as usize * s.step / 4 + x as usize), (r - x) as usize).fill(g().clear); } } } } }

    fn glGenTextures(n: i32, o: *mut u32) { fresh(&mut g().tex, n, o) } fn glDeleteTextures(n: i32, o: *const u32) { free(&mut g().tex, n, o) } fn glBindTexture(_k: u32, t: u32) { g().bound = t as usize; } fn glIsTexture(t: u32) -> bool { nth(&mut g().tex, t as usize).is_some() }
    fn glPixelStorei(k: u32, v: i32) { if k == 0x0CF2 { g().row = v.max(0) as usize; } }
    fn glTexImage2D(_k: u32, l: i32, _i: i32, w: i32, h: i32, _b: i32, form: u32, _t: u32, px: *const u8) { if l != 0 { return; } let (w, h) = (w.clamp(0, 16384) as usize, h.clamp(0, 16384) as usize); if let Some(t) = nth(&mut g().tex, g().bound) { (t.w, t.h) = (w, h); t.px.clear(); t.px.resize(w * h, 0); } load(0, 0, w, h, form, px) }
    fn glTexSubImage2D(_k: u32, l: i32, x: i32, y: i32, w: i32, h: i32, form: u32, _t: u32, px: *const u8) { if l == 0 && x | y | w | h >= 0 { load(x as usize, y as usize, w as usize, h as usize, form, px) } }

    fn glGenBuffers(n: i32, o: *mut u32) { fresh(&mut g().bufs, n, o) } fn glDeleteBuffers(n: i32, o: *const u32) { free(&mut g().bufs, n, o) } fn glBindBuffer(k: u32, b: u32) { if k == 0x8892 { g().buf = b as usize; } }
    fn glBufferData(k: u32, n: usize, p: *const u8, _u: u32) { if k == 0x8892 { if let Some(b) = nth(&mut g().bufs, g().buf) { b.clear(); if p.is_null() { b.resize(n, 0) } else { b.extend_from_slice(core::slice::from_raw_parts(p, n)) } } } }
    fn glBufferSubData(k: u32, at: usize, n: usize, p: *const u8) { if k == 0x8892 { if let Some(t) = nth(&mut g().bufs, g().buf).and_then(|b| b.get_mut(at..at.checked_add(n)?)) { t.copy_from_slice(core::slice::from_raw_parts(p, n)); } } }
    fn glVertexAttribPointer(i: u32, n: i32, _t: u32, _z: bool, step: i32, at: usize) { let buf = g().buf; if let Some(a) = g().attrs.get_mut(i as usize) { *a = Attr { at, n: n.max(0) as usize, step: if step == 0 { n * 4 } else { step } as usize, buf }; } }

    fn glCreateShader(k: u32) -> u32 { g().shaders.push(Shader { kind: (k == 0x8B30) as usize, ..Shader::default() }); g().shaders.len() as u32 }
    fn glShaderSource(s: u32, n: i32, p: *const *const u8, l: *const i32) { let Some(s) = nth(&mut g().shaders, s as usize) else { return }; s.code.clear(); for i in 0..n.max(0) as usize { let (p, l) = (*p.add(i), if l.is_null() { -1 } else { *l.add(i) }); if l < 0 { s.code.push_str(&text(p)) } else { s.code.push_str(&String::from_utf8_lossy(core::slice::from_raw_parts(p, l as usize))) } } }
    fn glCompileShader(s: u32) { if let Some(s) = nth(&mut g().shaders, s as usize) { s.ok = s.code.contains(SHADERS[s.kind]); } }
    fn glGetShaderiv(s: u32, k: u32, v: *mut i32) { let ok = nth(&mut g().shaders, s as usize).is_some_and(|s| s.ok); *v = match k { 0x8B81 => ok as i32, 0x8B84 if !ok => ONLY.len() as i32, _ => 0 }; }
    fn glGetShaderInfoLog(s: u32, max: i32, n: *mut i32, out: *mut u8) { log(nth(&mut g().shaders, s as usize).is_some_and(|s| s.ok), max, n, out) }
    fn glCreateProgram() -> u32 { g().progs.push(Prog { parts: 0, ok: false, four: [0.0; 16], three: [0.0; 9], swap: false, alpha: 1.0 }); g().progs.len() as u32 }
    fn glAttachShader(p: u32, s: u32) { if let (Some(p), Some(s)) = (nth(&mut g().progs, p as usize), nth(&mut g().shaders, s as usize)) { if s.ok { p.parts |= 1 << s.kind; } } }
    fn glLinkProgram(p: u32) { if let Some(p) = nth(&mut g().progs, p as usize) { p.ok = p.parts == 3; } }
    fn glGetProgramiv(p: u32, k: u32, v: *mut i32) { let ok = nth(&mut g().progs, p as usize).is_some_and(|p| p.ok); *v = match k { 0x8B82 | 0x8B83 => ok as i32, 0x8B84 if !ok => ONLY.len() as i32, _ => 0 }; }
    fn glGetProgramInfoLog(p: u32, max: i32, n: *mut i32, out: *mut u8) { log(nth(&mut g().progs, p as usize).is_some_and(|p| p.ok), max, n, out) }
    fn glUseProgram(p: u32) { g().prog = p as usize; } fn glIsProgram(p: u32) -> bool { nth(&mut g().progs, p as usize).is_some() }
    fn glGetAttribLocation(p: u32, n: *const u8) -> i32 { place(p as usize, n, 0) } fn glGetUniformLocation(p: u32, n: *const u8) -> i32 { place(p as usize, n, 2) }
    fn glUniform1i(l: i32, v: i32) { if let (3, Some(p)) = (l, nth(&mut g().progs, g().prog)) { p.swap = v != 0; } } fn glUniform1f(l: i32, v: f32) { if let (4, Some(p)) = (l, nth(&mut g().progs, g().prog)) { p.alpha = v; } }
    fn glUniformMatrix4fv(l: i32, _n: i32, _t: bool, v: *const f32) { if let (0, Some(p)) = (l, nth(&mut g().progs, g().prog)) { p.four = *v.cast(); } } fn glUniformMatrix3fv(l: i32, _n: i32, _t: bool, v: *const f32) { if let (1, Some(p)) = (l, nth(&mut g().progs, g().prog)) { p.three = *v.cast(); } }
    fn glDrawArrays(k: u32, first: i32, n: i32) { if (4..=6).contains(&k) && nth(&mut g().progs, g().prog).is_some_and(|p| p.ok) { copy(first.max(0) as usize, n.clamp(0, 6) as usize) } }
    fn glReadPixels(x: i32, y: i32, w: i32, h: i32, form: u32, _t: u32, out: *mut u32) {
        let Some(s) = surface(field(g().now, 2)) else { return };
        for (j, i) in (0..h).flat_map(|j| (0..w).map(move |i| (j, i))) { let (a, b) = (x + i, s.h as i32 - 1 - y - j); if a >= 0 && b >= 0 && a < s.w as i32 && b < s.h as i32 { let c = *(s.at as *const u32).add(b as usize * s.step / 4 + a as usize); out.add((j * w + i) as usize).write_unaligned(if form == 0x1908 { turned(c) } else { c }); } }
    }
    // Disegnare fuori dalla finestra non si può, e lo si dice.
    fn glCheckFramebufferStatus(_k: u32) -> u32 { 0x8CDD }
}
