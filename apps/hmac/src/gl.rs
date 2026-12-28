//! Il minimo di OpenGL con cui un'app compone la sua finestra: carica un'immagine e la copia sullo schermo (Qt lo fa appena dentro
//! c'è un riquadro 3D, anche nascosto; VLC lo fa coi fotogrammi, che arrivano in due o tre piani: luce e colore). Tutto il resto
//! risponde di no, con la ragione: il 3D vero è del nostro motore grafico.
use crate::coll::{field, keep};
use crate::found::{auto, Rect};
use crate::objc::*;
use crate::view::{self, surface, NSView};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Quello che c'è nei programmi che sappiamo: di Qt e di VLC, per i vertici e per i punti.
const SHADERS: [[&str; 2]; 2] = [["textureTransform * vec3(textureCoord,1.0)", "OrientationMatrix * MultiTexCoord0"], ["tmpFragColor = texture", "gl_FragColor = result * FillColor;"]];
const ONLY: &[u8] = b"HaikuOS: per ora si sa solo copiare un'immagine\0";
/// Nomi di ciò che un programma legge, col loro numero: per ogni vertice, poi quelli uguali per tutti.
const EACH: [(&str, i32); 6] = [("vertexCoord", 0), ("VertexPosition", 0), ("textureCoord", 1), ("MultiTexCoord0", 1), ("MultiTexCoord1", 2), ("MultiTexCoord2", 3)];
const SAME: [(&str, i32); 16] = [("vertexTransform", 0), ("ProjectionMatrix", 0), ("ZoomMatrix", 1), ("ZRotMatrix", 2), ("XRotMatrix", 3), ("YRotMatrix", 4), ("OrientationMatrix", 5), ("textureTransform", 5), ("textureSampler", 6), ("Texture0", 6), ("Texture1", 7), ("Texture2", 8), ("swizzle", 9), ("opacity", 10), ("Coefficients", 11), ("FillColor", 12)];
const ONE: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// Punti come arrivano: interi in `px` (`rgba`: il rosso è il primo byte), o `n` byte ciascuno in `raw`, una fetta di fotogramma.
#[derive(Default)]
struct Tex { w: usize, h: usize, n: usize, px: Vec<u32>, raw: Vec<u8>, rgba: bool }
#[derive(Default)]
struct Shader { code: String, kind: usize, ok: bool }
/// `mats`: cinque per la posizione, una per l'immagine; `units`: da dove leggono; `takes`: per luce e due colori, da quale immagine, quale suo byte, quale coefficiente.
#[derive(Clone)]
struct Prog { parts: usize, ok: bool, mats: [[f32; 16]; 6], units: [usize; 3], swap: bool, alpha: f32, coef: [[f32; 4]; 4], takes: Vec<[usize; 3]> }
/// Da dove si leggono i vertici: memoria (o posto nel blocco), quanti numeri, ogni quanti byte, quale blocco.
#[derive(Clone, Copy)]
struct Attr { at: usize, n: usize, step: usize, buf: usize }
/// I contesti di un'app vedono tutti le stesse cose: qui stanno una volta sola.
struct Gl { now: Ref, tex: Vec<Tex>, bufs: Vec<Vec<u8>>, shaders: Vec<Shader>, progs: Vec<Prog>, attrs: [Attr; 4], bound: [usize; 8], unit: usize, buf: usize, list: usize, prog: usize, port: [i32; 4], clip: Option<[i32; 4]>, cut: [i32; 4], blend: bool, flat: bool, clear: u32, row: usize, round: usize }
static mut G: Gl = Gl { now: 0, tex: Vec::new(), bufs: Vec::new(), shaders: Vec::new(), progs: Vec::new(), attrs: [Attr { at: 0, n: 0, step: 0, buf: 0 }; 4], bound: [0; 8], unit: 0, buf: 0, list: 0, prog: 0, port: [0; 4], clip: None, cut: [0; 4], blend: false, flat: false, clear: 0xFF00_0000, row: 0, round: 4 };
unsafe fn g() -> &'static mut Gl { &mut *&raw mut G }
unsafe fn bound() -> usize { g().bound[g().unit] }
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
// La vista (senza tenerla), la tela, il formato, la tela da mostrare, se il thread delle finestre deve ancora mostrarla.
class! { NSOpenGLContext: NSObject, 5 dies gone;
    + "currentContext"(_c) -> Ref { g().now } + "clearCurrentContext"(_c) { g().now = 0; }
    - "initWithFormat:shareContext:"(o, f: Ref, _s: Ref) -> Ref { if f == 0 { objc_release(o); return 0; } keep(o, 3, f); o }
    - "makeCurrentContext"(o) { g().now = o; fit(o); } - "update"(o) { fit(o); } - "pixelFormat"(o) -> Ref { field(o, 3) } - "currentVirtualScreen"(_o) -> i32 { 0 } - "setCurrentVirtualScreen:"(_o, _n: i32) {}
    - "view"(o) -> Ref { objc_loadWeak((o + 8) as *mut Ref) } - "setView:"(o, v: Ref) { objc_storeWeak((o + 8) as *mut Ref, v); fit(o); } - "clearDrawable"(o) { objc_storeWeak((o + 8) as *mut Ref, 0); keep(o, 2, 0); }
    - "setValues:forParameter:"(_o, _v: *const i32, _k: u32) {} - "getValues:forParameter:"(_o, v: *mut i32, _k: u32) { *v = 0; } - "CGLContextObj"(o) -> Ref { o }
    - "flushBuffer"(o) {
        let v = send!(o, "view");
        if v == 0 { return; }
        if thread::pthread_main_np() != 0 { return view::flash(v, field(o, 2)); }
        // Da un altro thread: si scambiano le due tele, e questa la mostra quello delle finestre.
        let (new, old) = (field(o, 2), field(o, 4));
        let same = surface(old).zip(surface(new)).is_some_and(|(a, b)| (a.w, a.h) == (b.w, b.h));
        if !same { let s = surface(new).map_or(0, |s| view::sheet_of(s.w, s.h)); objc_release(old); coll::write(o, 2, s); } else { coll::write(o, 2, old); }
        coll::write(o, 4, new);
        if field(o, 5) == 0 { coll::write(o, 5, 1); gcd::dispatch_async_f(gcd::main_queue(), objc_retain(o), shown as *const () as usize); }
    }
}
unsafe extern "C" fn shown(o: Ref) { coll::write(o, 5, 0); let v = send!(o, "view"); if v != 0 { view::flash(v, field(o, 4)); } objc_release(o) }
// Una vista col suo OpenGL: 4 il contesto, 5 il formato.
class! { NSOpenGLView: NSView, 2 dies gone_view;
    + "defaultPixelFormat"(_c) -> Ref { auto(notes::new(&NSOpenGLPixelFormat)) }
    - "initWithFrame:pixelFormat:"(o, r: Rect, f: Ref) -> Ref { let o = send!(o, "initWithFrame:", r); if o != 0 { keep(o, 5, f); } o }
    - "openGLContext"(o) -> Ref { if field(o, 4) == 0 { let c = send!(send!(&raw const NSOpenGLContext as Ref, "alloc"), "initWithFormat:shareContext:", send!(o, "pixelFormat"), 0usize); send!(o, "setOpenGLContext:", c => ()); send!(c, "setView:", o => ()); objc_release(c); } field(o, 4) }
    - "setOpenGLContext:"(o, c: Ref) { keep(o, 4, c) } - "clearGLContext"(o) { keep(o, 4, 0) } - "pixelFormat"(o) -> Ref { if field(o, 5) != 0 { field(o, 5) } else { send!(&raw const NSOpenGLView as Ref, "defaultPixelFormat") } } - "setPixelFormat:"(o, f: Ref) { keep(o, 5, f) }
    - "prepareOpenGL"(_o) {} - "reshape"(_o) {} - "update"(o) { if field(o, 4) != 0 { send!(field(o, 4), "update" => ()) } } - "isOpaque"(_o) -> bool { true }
    - "viewDidMoveToWindow"(o) { if view::view(o).win() != 0 { send!(send!(o, "openGLContext"), "makeCurrentContext" => ()); send!(o, "prepareOpenGL" => ()); grown(o); } }
}
unsafe extern "C" fn gone_view(o: Ref) { objc_release(field(o, 4)); objc_release(field(o, 5)) }
/// Ha cambiato misura: la tela la segue, e il programma lo sa.
pub unsafe fn grown(o: Ref) { if is_kind(o, &NSOpenGLView.class) && field(o, 4) != 0 { send!(o, "update" => ()); send!(o, "reshape" => ()); } }
unsafe extern "C" fn gone(o: Ref) { if g().now == o { g().now = 0; } objc_destroyWeak((o + 8) as *mut Ref); for i in 2..5 { objc_release(field(o, i)); } }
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
/// Dove finisce il vertice `i` nella vista, e quale punto vuole di ognuna delle tre immagini (da 0 a 1).
unsafe fn corner(p: &Prog, i: usize) -> Option<[f32; 8]> {
    let read = |a: Attr| {
        let mut v = [0.0f32, 0.0, 0.0, 1.0];
        let at = a.at + i * a.step;
        let end = at + a.n * 4;
        let from = if a.buf == 0 { at as *const u8 } else { nth(&mut g().bufs, a.buf).filter(|b| end <= b.len())?.as_ptr().add(at) };
        for k in 0..a.n.min(4) { v[k] = (from as *const f32).add(k).read_unaligned(); }
        Some(v)
    };
    let by = |m: &[f32; 16], v: [f32; 4]| core::array::from_fn::<f32, 4, _>(|r| (0..4).map(|c| m[r + c * 4] * v[c]).sum());
    let v = p.mats[..5].iter().rev().fold(read(g().attrs[0])?, |v, m| by(m, v));
    let q = g().port;
    if v[3] == 0.0 { return None; }
    let mut o = [q[0] as f32 + (v[0] / v[3] + 1.0) / 2.0 * q[2] as f32, q[1] as f32 + (v[1] / v[3] + 1.0) / 2.0 * q[3] as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    for k in 0..p.takes.iter().map(|t| t[0] + 1).max().unwrap_or(1) { let t = by(&p.mats[5], read(g().attrs[k + 1])?); (o[2 + k * 2], o[3 + k * 2]) = (t[0], t[1]); }
    Some(o)
}
/// Una riga di una fetta, sfumando fra i punti vicini: da `at`, a passi di `by`, in sessantacinquemillesimi di punto.
fn pull(t: &Tex, c: usize, at: [i32; 2], by: [i32; 2], out: &mut [u8], tmp: &mut Vec<u32>) {
    let (w, h, c) = (t.w, t.h, c.min(t.n - 1));
    let row = |y: usize| &t.raw[y * w * t.n..][..w * t.n];
    let cut = |v: i32, n: usize| { let v = v.clamp(0, (n as i32 - 1) << 16); (v as usize >> 16, (v as u32 >> 8) & 255) };
    if by[1] == 0 {
        // La riga dell'immagine è una sola: prima quella, poi i punti che servono.
        let (y, f) = cut(at[1], h);
        if t.n == 1 && f == 0 && by[0] == 65536 && at[0] >= 0 && at[0] & 0xFF00 == 0 && (at[0] as usize >> 16) + out.len() <= w { return out.copy_from_slice(&row(y)[at[0] as usize >> 16..][..out.len()]); }
        tmp.clear();
        let one = |r: &[u8]| r[c] as u32;
        tmp.extend(row(y).chunks_exact(t.n).zip(row((y + 1).min(h - 1)).chunks_exact(t.n)).map(|(a, b)| one(a) * (256 - f) + one(b) * f));
        tmp.push(tmp[w - 1]);
        let mut u = at[0];
        for o in out { let (x, f) = cut(u, w); *o = (tmp[x] * (256 - f) + tmp[x + 1] * f >> 16) as u8; u += by[0]; }
        return;
    }
    let [mut u, mut v] = at;
    for o in out {
        let ((x, f), (y, g)) = (cut(u, w), cut(v, h));
        let p = |x: usize, y: usize| t.raw[(y.min(h - 1) * w + x.min(w - 1)) * t.n + c] as u32;
        *o = ((p(x, y) * (256 - f) + p(x + 1, y) * f) * (256 - g) + (p(x, y + 1) * (256 - f) + p(x + 1, y + 1) * f) * g >> 16) as u8;
        (u, v) = (u + by[0], v + by[1]);
    }
}
/// Un rettangolo di due triangoli: il primo dice come sta l'immagine, tutti quanto è grande.
unsafe fn copy(list: impl Iterator<Item = usize>) {
    let (Some(s), Some(p)) = (surface(field(g().now, 2)), nth(&mut g().progs, g().prog).filter(|p| p.ok).cloned()) else { return };
    let Some(v) = list.map(|i| corner(&p, i)).collect::<Option<Vec<_>>>().filter(|v| v.len() > 2) else { return };
    let (a, b, d) = (v[0], v[1], v[2]);
    let det = (b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1]);
    if det.abs() < 0.5 { return; }
    let end = |k: usize| v.iter().fold((f32::MAX, f32::MIN), |m, c| (m.0.min(c[k]), m.1.max(c[k])));
    let ((l, r), (d0, u0)) = (end(0), end(1));
    let round = |x: f32| libm::roundf(x) as i32;
    let [x0, y0, x1, y1] = open(s, [round(l), round(d0), round(r) - round(l), round(u0) - round(d0)]);
    if x0 >= x1 { return; }
    let n = (x1 - x0) as usize;
    // Il valore `k` nel punto più a sinistra della riga `y`, e quanto cambia andando a destra: in punti di un'immagine lunga `size`.
    let along = |k: usize, y: i32, size: usize, off: f32| {
        let (p, q) = (b[k] - a[k], d[k] - a[k]);
        let (sx, sy) = ((p * (d[1] - a[1]) - q * (b[1] - a[1])) / det, (q * (b[0] - a[0]) - p * (d[0] - a[0])) / det);
        let fix = |v: f32| (v * size as f32 * 65536.0) as i32;
        (fix(a[k] + sx * (x0 as f32 + 0.5 - a[0]) + sy * ((s.h as i32 - y) as f32 - 0.5 - a[1])) - (off * 65536.0) as i32, fix(sx))
    };
    let to = |y: i32| core::slice::from_raw_parts_mut((s.at as *mut u32).add(y as usize * s.step / 4 + x0 as usize), n);
    let tex = |i: usize| nth(&mut (*&raw mut G).tex, g().bound[p.units[i] & 7]).map(|t| &*t);
    if !p.takes.is_empty() {
        // Luce e due colori: ognuno per i suoi coefficienti, più quello fisso.
        let Some(of) = p.takes.iter().map(|k| tex(k[0]).filter(|t| !t.raw.is_empty())).collect::<Option<Vec<_>>>().filter(|v| v.len() == 3) else { return };
        let (mut rows, mut tmp) = (alloc::vec![0u8; n * 3], Vec::new());
        let k = |c: usize, i: usize| (p.coef[c][i] * if c == 3 { 255.0 * 65536.0 } else { 65536.0 }) as i32;
        let m: [[i32; 4]; 3] = core::array::from_fn(|i| [k(p.takes[0][2], i), k(p.takes[1][2], i), k(p.takes[2][2], i), k(3, i) + 32768]);
        for y in y0..y1 {
            for (i, row) in rows.chunks_exact_mut(n).enumerate() { let (t, j) = (of[i], 2 + p.takes[i][0] * 2); let (u, v) = (along(j, y, t.w, 0.5), along(j + 1, y, t.h, 0.5)); pull(t, p.takes[i][1], [u.0, v.0], [u.1, v.1], row, &mut tmp); }
            let (a, r) = rows.split_at(n);
            let (b, c) = r.split_at(n);
            for (((d, &a), &b), &c) in to(y).iter_mut().zip(a).zip(b).zip(c) { let k = |i: usize| (a as i32 * m[i][0] + b as i32 * m[i][1] + c as i32 * m[i][2] + m[i][3] >> 16).clamp(0, 255) as u32; *d = 0xFF00_0000 | k(0) << 16 | k(1) << 8 | k(2); }
        }
        return;
    }
    let Some(t) = tex(0).filter(|t| !t.px.is_empty()) else { return };
    let (swap, blend, alpha) = (t.rgba != p.swap, g().blend, (p.alpha.clamp(0.0, 1.0) * 255.0) as u32);
    for y in y0..y1 {
        let ((mut u, du), (mut v, dv)) = (along(2, y, t.w, 0.0), along(3, y, t.h, 0.0));
        for d in to(y) {
            let c = t.px[(v >> 16).clamp(0, t.h as i32 - 1) as usize * t.w + (u >> 16).clamp(0, t.w as i32 - 1) as usize];
            (u, v) = (u + du, v + dv);
            let c = if swap { turned(c) } else { c };
            *d = 0xFF00_0000 | if !blend { c } else {
                let k = (c >> 24) * alpha / 255;
                let c = if g().flat { quartz::part(c | 0xFF00_0000, k) } else { c & 0xFF_FFFF | k << 24 };
                quartz::over(*d, c)
            };
        }
    }
}
/// Da un programma di VLC: per luce e colori, quale immagine, quale suo byte, quale coefficiente. Vuoto se i punti sono già pronti.
fn takes(code: &str) -> Vec<[usize; 3]> {
    if !code.contains("Coefficients") { return Vec::new(); }
    let (mut v, mut tex) = (Vec::new(), 0);
    let digit = |t: &str| t.bytes().next().map_or(0, |b| b.wrapping_sub(b'0') as usize).min(3);
    for l in code.split(';') {
        if let Some((_, t)) = l.split_once("(Texture") { tex = digit(t).min(2); if l.contains("vec4 color") { v.push([tex, 0, 0]); } }
        if let Some((_, t)) = l.split_once("val = colors.") { v.push([tex, match t.as_bytes().first() { Some(b'r' | b'x') => 0, Some(b'g' | b'y') => 1, Some(b'b' | b'z') => 2, _ => 3 }, 0]); }
        if let (Some((_, c)), Some((_, k))) = (l.split_once("(color"), l.split_once("* Coefficients[")) { if let Some(v) = v.get_mut(digit(c)) { v[2] = digit(k); } }
    }
    v
}
unsafe fn place(p: usize, n: *const u8, of: &[(&str, i32)]) -> i32 { let n = text(n); if nth(&mut g().progs, p).is_none() { return -1; } of.iter().find(|k| k.0 == n).map_or(-1, |k| k.1) }
/// Il programma in uso.
unsafe fn now() -> Option<&'static mut Prog> { nth(&mut g().progs, g().prog) }
/// Quanti byte ha un punto.
fn bytes(form: u32) -> usize { match form { 0x1903 | 0x1906 | 0x1909 => 1, 0x190A | 0x8227 => 2, _ => 4 } }
unsafe fn log(ok: bool, max: i32, n: *mut i32, out: *mut u8) { let k = if ok || max < 1 { 0 } else { (max as usize - 1).min(ONLY.len() - 1) }; if max > 0 { core::ptr::copy_nonoverlapping(ONLY.as_ptr(), out, k); *out.add(k) = 0; } if !n.is_null() { *n = k as i32; } }
unsafe fn load(x: usize, y: usize, w: usize, h: usize, form: u32, px: *const u8) {
    let row = if g().row == 0 { w } else { g().row };
    let Some(t) = nth(&mut g().tex, bound()) else { return };
    let n = bytes(form);
    if px.is_null() || n != t.n || x + w > t.w || y + h > t.h { return; }
    t.rgba = form == 0x1908;
    // Ogni riga comincia a un multiplo di quattro, come dice OpenGL se nessuno lo cambia.
    let (to, step) = (if n == 4 { t.px.as_mut_ptr().cast() } else { t.raw.as_mut_ptr() }, (row * n).next_multiple_of(g().round));
    for i in 0..h { core::ptr::copy_nonoverlapping(px.add(i * step), to.add(((y + i) * t.w + x) * n), w * n); }
}

c! {
    fn glGetString(k: u32) -> *const u8 { (match k { 0x1F00 => "HaikuOS\0", 0x1F01 => "Copia di immagini\0", 0x1F02 => "2.1 HaikuOS\0", 0x8B8C => "1.20\0", 0x1F03 => "GL_ARB_texture_non_power_of_two\0", _ => return core::ptr::null() }).as_ptr() }
    fn glGetIntegerv(k: u32, v: *mut i32) { if k == 0x0BA2 { return core::ptr::copy_nonoverlapping(g().port.as_ptr(), v, 4); } *v = match k { 0x0D33 => 16384, 0x8872 | 0x8B4D => 8, 0x8869 => 4, 0x8069 => bound() as i32, 0x8B8D => g().prog as i32, 0x8894 => g().buf as i32, _ => 0 }; }
    fn glViewport(x: i32, y: i32, w: i32, h: i32) { g().port = [x, y, w, h]; }
    fn glScissor(x: i32, y: i32, w: i32, h: i32) { g().cut = [x, y, w, h]; if g().clip.is_some() { g().clip = Some(g().cut); } }
    fn glEnable(k: u32) { match k { 0x0BE2 => g().blend = true, 0x0C11 => g().clip = Some(g().cut), _ => {} } } fn glDisable(k: u32) { match k { 0x0BE2 => g().blend = false, 0x0C11 => g().clip = None, _ => {} } }
    fn glIsEnabled(k: u32) -> bool { match k { 0x0BE2 => g().blend, 0x0C11 => g().clip.is_some(), _ => false } }
    fn glBlendFunc(s: u32, _d: u32) { g().flat = s == 0x0302; } fn glBlendFuncSeparate(s: u32, _d: u32, _a: u32, _b: u32) { g().flat = s == 0x0302; }
    fn glClearColor(r: f32, v: f32, b: f32, _a: f32) { let k = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32; g().clear = 0xFF00_0000 | k(r) << 16 | k(v) << 8 | k(b); }
    fn glClear(k: u32) { if k & 0x4000 != 0 { if let Some(s) = surface(field(g().now, 2)) { let [x, y, r, b] = open(s, [0, 0, s.w as i32, s.h as i32]); for y in y..b { if x < r { core::slice::from_raw_parts_mut((s.at as *mut u32).add(y as usize * s.step / 4 + x as usize), (r - x) as usize).fill(g().clear); } } } } }

    fn glGenTextures(n: i32, o: *mut u32) { fresh(&mut g().tex, n, o) } fn glDeleteTextures(n: i32, o: *const u32) { free(&mut g().tex, n, o) } fn glBindTexture(_k: u32, t: u32) { g().bound[g().unit] = t as usize; } fn glActiveTexture(k: u32) { g().unit = k.wrapping_sub(0x84C0).min(7) as usize; }
    fn glGetTexLevelParameteriv(_k: u32, _l: i32, what: u32, v: *mut i32) { let t = nth(&mut g().tex, bound()); *v = match what { 0x1000 => t.map_or(0, |t| t.w as i32), 0x1001 => t.map_or(0, |t| t.h as i32), 0x805C..=0x8060 => 8, _ => 0 }; } fn glIsTexture(t: u32) -> bool { nth(&mut g().tex, t as usize).is_some() }
    fn glPixelStorei(k: u32, v: i32) { match k { 0x0CF2 => g().row = v.max(0) as usize, 0x0CF5 => g().round = v.clamp(1, 8) as usize, _ => {} } }
    fn glTexImage2D(_k: u32, l: i32, _i: i32, w: i32, h: i32, _b: i32, form: u32, _t: u32, px: *const u8) { if l != 0 { return; } let (w, h) = (w.clamp(0, 16384) as usize, h.clamp(0, 16384) as usize); if let Some(t) = nth(&mut g().tex, bound()) { (t.w, t.h, t.n) = (w, h, bytes(form)); t.px.clear(); t.raw.clear(); if t.n == 4 { t.px.resize(w * h, 0) } else { t.raw.resize(w * h * t.n, 0) } } load(0, 0, w, h, form, px) }
    fn glTexSubImage2D(_k: u32, l: i32, x: i32, y: i32, w: i32, h: i32, form: u32, _t: u32, px: *const u8) { if l == 0 && x | y | w | h >= 0 { load(x as usize, y as usize, w as usize, h as usize, form, px) } }

    fn glGenBuffers(n: i32, o: *mut u32) { fresh(&mut g().bufs, n, o) } fn glDeleteBuffers(n: i32, o: *const u32) { free(&mut g().bufs, n, o) } fn glBindBuffer(k: u32, b: u32) { match k { 0x8892 => g().buf = b as usize, 0x8893 => g().list = b as usize, _ => {} } }
    fn glBufferData(k: u32, n: usize, p: *const u8, _u: u32) { if k | 1 == 0x8893 { if let Some(b) = nth(&mut g().bufs, if k == 0x8892 { g().buf } else { g().list }) { b.clear(); if p.is_null() { b.resize(n, 0) } else { b.extend_from_slice(core::slice::from_raw_parts(p, n)) } } } }
    fn glBufferSubData(k: u32, at: usize, n: usize, p: *const u8) { if k | 1 == 0x8893 { if let Some(t) = nth(&mut g().bufs, if k == 0x8892 { g().buf } else { g().list }).and_then(|b| b.get_mut(at..at.checked_add(n)?)) { t.copy_from_slice(core::slice::from_raw_parts(p, n)); } } }
    fn glVertexAttribPointer(i: u32, n: i32, _t: u32, _z: bool, step: i32, at: usize) { let buf = g().buf; if let Some(a) = g().attrs.get_mut(i as usize) { *a = Attr { at, n: n.max(0) as usize, step: if step == 0 { n * 4 } else { step } as usize, buf }; } }

    fn glCreateShader(k: u32) -> u32 { g().shaders.push(Shader { kind: (k == 0x8B30) as usize, ..Shader::default() }); g().shaders.len() as u32 }
    fn glShaderSource(s: u32, n: i32, p: *const *const u8, l: *const i32) { let Some(s) = nth(&mut g().shaders, s as usize) else { return }; s.code.clear(); for i in 0..n.max(0) as usize { let (p, l) = (*p.add(i), if l.is_null() { -1 } else { *l.add(i) }); if l < 0 { s.code.push_str(&text(p)) } else { s.code.push_str(&String::from_utf8_lossy(core::slice::from_raw_parts(p, l as usize))) } } }
    fn glCompileShader(s: u32) { if let Some(s) = nth(&mut g().shaders, s as usize) { s.ok = SHADERS[s.kind].iter().any(|k| s.code.contains(k)); #[cfg(feature = "spia")] say!("spia: programma {} {}\n{}\n", s.kind, s.ok, s.code); } }
    fn glGetShaderiv(s: u32, k: u32, v: *mut i32) { let ok = nth(&mut g().shaders, s as usize).is_some_and(|s| s.ok); *v = match k { 0x8B81 => ok as i32, 0x8B84 if !ok => ONLY.len() as i32, _ => 0 }; }
    fn glGetShaderInfoLog(s: u32, max: i32, n: *mut i32, out: *mut u8) { log(nth(&mut g().shaders, s as usize).is_some_and(|s| s.ok), max, n, out) }
    fn glCreateProgram() -> u32 { g().progs.push(Prog { parts: 0, ok: false, mats: [ONE; 6], units: [0; 3], swap: false, alpha: 1.0, coef: [[0.0; 4]; 4], takes: Vec::new() }); g().progs.len() as u32 }
    fn glAttachShader(p: u32, s: u32) { if let (Some(p), Some(s)) = (nth(&mut g().progs, p as usize), nth(&mut g().shaders, s as usize)) { if s.ok { p.parts |= 1 << s.kind; if s.kind == 1 { p.takes = takes(&s.code); } } } }
    fn glLinkProgram(p: u32) { if let Some(p) = nth(&mut g().progs, p as usize) { p.ok = p.parts == 3; } }
    fn glGetProgramiv(p: u32, k: u32, v: *mut i32) { let ok = nth(&mut g().progs, p as usize).is_some_and(|p| p.ok); *v = match k { 0x8B82 | 0x8B83 => ok as i32, 0x8B84 if !ok => ONLY.len() as i32, _ => 0 }; }
    fn glGetProgramInfoLog(p: u32, max: i32, n: *mut i32, out: *mut u8) { log(nth(&mut g().progs, p as usize).is_some_and(|p| p.ok), max, n, out) }
    fn glUseProgram(p: u32) { g().prog = p as usize; } fn glIsProgram(p: u32) -> bool { nth(&mut g().progs, p as usize).is_some() }
    fn glGetAttribLocation(p: u32, n: *const u8) -> i32 { place(p as usize, n, &EACH) } fn glGetUniformLocation(p: u32, n: *const u8) -> i32 { place(p as usize, n, &SAME) }
    fn glUniform1i(l: i32, v: i32) { if let Some(p) = now() { match l { 6..=8 => p.units[l as usize - 6] = v as usize, 9 => p.swap = v != 0, _ => {} } } } fn glUniform1f(l: i32, v: f32) { if let (10, Some(p)) = (l, now()) { p.alpha = v; } }
    fn glUniform4f(l: i32, _r: f32, _g: f32, _b: f32, a: f32) { if let (12, Some(p)) = (l, now()) { p.alpha = a; } } fn glUniform4fv(l: i32, n: i32, v: *const [f32; 4]) { if let (11, Some(p)) = (l, now()) { for i in 0..n.clamp(0, 4) as usize { p.coef[i] = *v.add(i); } } }
    fn glUniform2f(_l: i32, _a: f32, _b: f32) {} fn glUniform3f(_l: i32, _a: f32, _b: f32, _c: f32) {} fn glUniformMatrix2fv(_l: i32, _n: i32, _t: bool, _v: *const f32) {}
    fn glUniformMatrix4fv(l: i32, _n: i32, _t: bool, v: *const [f32; 16]) { if let (0..=5, Some(p)) = (l, now()) { p.mats[l as usize] = *v; } }
    fn glUniformMatrix3fv(l: i32, _n: i32, _t: bool, v: *const [f32; 9]) { if let (5, Some(p)) = (l, now()) { let m = *v; p.mats[5] = [m[0], m[1], 0.0, 0.0, m[3], m[4], 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, m[6], m[7], 0.0, 1.0]; } }
    fn glDrawArrays(k: u32, first: i32, n: i32) { if (4..=6).contains(&k) { copy((0..n.clamp(0, 6) as usize).map(|i| first.max(0) as usize + i)) } }
    // Più di due triangoli non sono un'immagine: è una scena.
    fn glDrawElements(k: u32, n: i32, t: u32, at: usize) {
        if k != 4 || n != 6 || !matches!(t, 0x1401 | 0x1403 | 0x1405) { return; }
        let size = match t { 0x1401 => 1, 0x1403 => 2, _ => 4 };
        let from = if g().list == 0 { at as *const u8 } else { match nth(&mut g().bufs, g().list).and_then(|b| b.get(at..at + 6 * size)) { Some(b) => b.as_ptr(), None => return } };
        copy((0..6).map(|i| { let mut v = [0u8; 4]; core::ptr::copy_nonoverlapping(from.add(i * size), v.as_mut_ptr(), size); u32::from_le_bytes(v) as usize }))
    }
    fn glReadPixels(x: i32, y: i32, w: i32, h: i32, form: u32, _t: u32, out: *mut u32) {
        let Some(s) = surface(field(g().now, 2)) else { return };
        for (j, i) in (0..h).flat_map(|j| (0..w).map(move |i| (j, i))) { let (a, b) = (x + i, s.h as i32 - 1 - y - j); if a >= 0 && b >= 0 && a < s.w as i32 && b < s.h as i32 { let c = *(s.at as *const u32).add(b as usize * s.step / 4 + a as usize); out.add((j * w + i) as usize).write_unaligned(if form == 0x1908 { turned(c) } else { c }); } }
    }
    // Disegnare fuori dalla finestra non si può, e lo si dice.
    fn glCheckFramebufferStatus(_k: u32) -> u32 { 0x8CDD }

    // I nomi in C degli stessi contesti.
    fn CGLLockContext(c: Ref) -> i32 { objc::objc_sync_enter(c); 0 } fn CGLUnlockContext(c: Ref) -> i32 { objc::objc_sync_exit(c); 0 }
    fn CGLSetParameter(_c: Ref, _k: u32, _v: *const i32) -> i32 { 0 } fn CGLGetParameter(_c: Ref, _k: u32, v: *mut i32) -> i32 { *v = 0; 0 }
    fn CGLGetCurrentContext() -> Ref { g().now } fn CGLSetCurrentContext(c: Ref) -> i32 { if c == 0 { g().now = 0; } else { send!(c, "makeCurrentContext" => ()); } 0 }
    // Da soli, senza una vista, non se ne fanno: il disegno va su una `NSOpenGLView`.
    fn CGLChoosePixelFormat(_a: *const u32, f: *mut usize, n: *mut i32) -> i32 { *f = 0; if !n.is_null() { *n = 0; } 10002 } fn CGLCreateContext(_f: usize, _s: usize, c: *mut usize) -> i32 { *c = 0; 10002 }
    fn CGLErrorString(_e: i32) -> *const u8 { ONLY.as_ptr() } fn CGLGetPixelFormat(_c: Ref) -> usize { 0 }
    fn CGLRetainContext(c: Ref) -> Ref { objc_retain(c) } fn CGLReleaseContext(c: Ref) { objc_release(c) } fn CGLRetainPixelFormat(f: Ref) -> Ref { f } fn CGLDestroyPixelFormat(_f: Ref) -> i32 { 0 }
    fn CGLFlushDrawable(c: Ref) -> i32 { send!(c, "flushBuffer" => ()); 0 }
}
