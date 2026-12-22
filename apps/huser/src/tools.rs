//! `ToolbarWindow32`: la barra degli strumenti, coi suoi pulsanti da un elenco di immagini o fra quelli di sistema.
use crate::common::{given, notify};
use crate::ctl::*;
use crate::look::*;
use crate::msg::{modal, send};
use crate::raster::Mask;
use crate::wnd::*;
use crate::*;

/// `TBBUTTON`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Button { image: i32, id: i32, state: u8, kind: u8, _pad: [u8; 6], data: usize, text: isize }

const ON: u8 = 1;
const DOWN: u8 = 2;
const ENABLED: u8 = 4;
const HIDDEN: u8 = 8;
const WRAP: u8 = 0x20;

#[derive(Default)]
struct Tool { b: Button, text: Vec<u16>, w: i32, r: Rect }
#[derive(Default)]
struct Bar {
    v: Vec<Tool>,
    /// Testi aggiunti con `TB_ADDSTRING`.
    texts: Vec<Vec<u16>>,
    images: usize,
    /// Le immagini sono quelle di Windows (`HINST_COMMCTRL`), disegnate da noi: la prima, e quale serie.
    stock: Option<(i32, usize)>,
    /// L'elenco fatto da noi con `TB_ADDBITMAP`.
    own: usize,
    icon: (i32, i32),
    size: (i32, i32),
    hot: i32,
    tips: usize,
    ex: usize,
    rows: i32,
}

/// Le figure di sempre in un quadrato di 16: taglia, copia, incolla, annulla, ripeti, elimina, nuovo, apri, salva,
/// anteprima, proprietà, aiuto, trova, sostituisci, stampa.
const STOCK: [&[&[(i32, i32)]]; 15] = [
    &[&[(4, 2), (10, 11)], &[(12, 2), (6, 11)], &[(3, 11), (6, 11), (6, 14), (3, 14), (3, 11)], &[(10, 11), (13, 11), (13, 14), (10, 14), (10, 11)]],
    &[&[(6, 5), (13, 5), (13, 14), (6, 14), (6, 5)], &[(10, 5), (10, 2), (3, 2), (3, 11), (6, 11)]],
    &[&[(3, 3), (13, 3), (13, 14), (3, 14), (3, 3)], &[(6, 2), (10, 2), (10, 5), (6, 5), (6, 2)], &[(6, 9), (10, 9)], &[(6, 11), (10, 11)]],
    &[&[(6, 3), (3, 6), (6, 9)], &[(3, 6), (10, 6), (13, 8), (13, 11), (10, 13), (6, 13)]],
    &[&[(10, 3), (13, 6), (10, 9)], &[(13, 6), (6, 6), (3, 8), (3, 11), (6, 13), (10, 13)]],
    &[&[(4, 4), (12, 12)], &[(12, 4), (4, 12)]],
    &[&[(4, 2), (9, 2), (12, 5), (12, 14), (4, 14), (4, 2)], &[(9, 2), (9, 5), (12, 5)]],
    &[&[(2, 13), (2, 3), (6, 3), (8, 5), (13, 5), (13, 7)], &[(2, 13), (4, 7), (15, 7), (13, 13), (2, 13)]],
    &[&[(3, 3), (11, 3), (13, 5), (13, 13), (3, 13), (3, 3)], &[(5, 3), (5, 6), (10, 6), (10, 3)], &[(5, 13), (5, 9), (11, 9), (11, 13)]],
    &[&[(4, 2), (12, 2), (12, 7)], &[(4, 2), (4, 14), (7, 14)], &[(8, 9), (11, 8), (13, 10), (12, 13), (9, 13), (8, 11), (8, 9)], &[(13, 13), (15, 15)]],
    &[&[(3, 3), (13, 3), (13, 13), (3, 13), (3, 3)], &[(5, 6), (11, 6)], &[(5, 8), (11, 8)], &[(5, 10), (9, 10)]],
    &[&[(5, 5), (6, 3), (10, 3), (11, 5), (11, 7), (8, 8), (8, 10)], &[(8, 12), (8, 13)]],
    &[&[(4, 4), (7, 2), (10, 4), (11, 7), (9, 10), (6, 10), (4, 8), (4, 4)], &[(10, 10), (14, 14)]],
    &[&[(3, 5), (12, 5), (10, 3)], &[(12, 5), (10, 7)], &[(13, 11), (4, 11), (6, 9)], &[(4, 11), (6, 13)]],
    &[&[(4, 6), (4, 2), (12, 2), (12, 6)], &[(4, 11), (2, 11), (2, 6), (14, 6), (14, 11), (12, 11)], &[(4, 9), (12, 9), (12, 14), (4, 14), (4, 9)]],
];

/// Quelle per guardare le cartelle: icone grandi, piccole, elenco, dettagli, per nome, misura, data, tipo, cartella sopra,
/// collega e scollega dalla rete, cartella nuova.
const VIEW: [&[&[(i32, i32)]]; 12] = [
    &[&[(3, 3), (7, 3), (7, 7), (3, 7), (3, 3)], &[(9, 3), (13, 3), (13, 7), (9, 7), (9, 3)], &[(3, 9), (7, 9), (7, 13), (3, 13), (3, 9)], &[(9, 9), (13, 9), (13, 13), (9, 13), (9, 9)]],
    &[&[(3, 4), (4, 4)], &[(6, 4), (8, 4)], &[(10, 4), (13, 4)], &[(3, 8), (4, 8)], &[(6, 8), (8, 8)], &[(10, 8), (13, 8)], &[(3, 12), (4, 12)], &[(6, 12), (8, 12)], &[(10, 12), (13, 12)]],
    &[&[(3, 4), (4, 4)], &[(6, 4), (13, 4)], &[(3, 8), (4, 8)], &[(6, 8), (13, 8)], &[(3, 12), (4, 12)], &[(6, 12), (13, 12)]],
    &[&[(2, 3), (14, 3), (14, 13), (2, 13), (2, 3)], &[(2, 6), (14, 6)], &[(7, 6), (7, 13)]],
    ORDER, ORDER, ORDER, ORDER,
    &[&[(2, 13), (2, 3), (6, 3), (8, 5), (14, 5), (14, 13), (2, 13)], &[(8, 11), (8, 7)], &[(6, 9), (8, 7), (10, 9)]],
    &[&[(3, 8), (13, 8)], &[(8, 3), (8, 13)]],
    &[&[(3, 8), (13, 8)]],
    &[&[(2, 13), (2, 3), (6, 3), (8, 5), (14, 5), (14, 13), (2, 13)], &[(6, 9), (10, 9)], &[(8, 7), (8, 11)]],
];
const ORDER: &[&[(i32, i32)]] = &[&[(5, 3), (5, 13)], &[(3, 11), (5, 13), (7, 11)], &[(9, 4), (14, 4)], &[(9, 8), (13, 8)], &[(9, 12), (11, 12)]];
/// Quelle per andare avanti e indietro: indietro, avanti, preferiti, aggiungi ai preferiti, albero.
const HISTORY: [&[&[(i32, i32)]]; 5] = [
    &[&[(7, 3), (3, 8), (7, 13)], &[(3, 8), (13, 8)]],
    &[&[(9, 3), (13, 8), (9, 13)], &[(3, 8), (13, 8)]],
    STAR, STAR,
    &[&[(3, 3), (3, 12), (8, 12)], &[(3, 7), (8, 7)], &[(10, 7), (13, 7)], &[(10, 12), (13, 12)], &[(5, 3), (9, 3)]],
];
const STAR: &[&[(i32, i32)]] = &[&[(8, 2), (10, 6), (14, 6), (11, 9), (12, 14), (8, 11), (4, 14), (5, 9), (2, 6), (6, 6), (8, 2)]];

impl Bar {
    /// Il testo di un pulsante, se si vede: a volte il programma lo vuole solo nel cartellino.
    fn label(&self, i: usize, style: u32) -> Vec<u16> {
        let t = &self.v[i];
        if self.ex & 8 != 0 && style & 0x1000 != 0 && t.b.kind & 0x40 == 0 { Vec::new() } else { t.text.clone() }
    }
}

/// Prende le misure e rimette in fila i pulsanti.
unsafe fn lay(h: Hwnd) {
    let (c, f) = (area(h), style(h));
    let t: Vec<Vec<u16>> = with(h, |_, x: &mut Bar| (0..x.v.len()).map(|i| x.label(i, f)).collect()).unwrap_or_default();
    let n: Vec<Rect> = sizing(h, |d| t.iter().map(|t| if t.is_empty() { Rect::default() } else { measure(d, t, 0, 0x20) }).collect());
    with(h, |s, x: &mut Bar| {
        if let Some(l) = s.lists.get(x.images) { x.icon = (l.w, l.h); }
        let side = f & 0x1000 != 0;
        let words = n.iter().map(|r| r.h()).max().unwrap_or(0);
        let tall = x.size.1.max(x.icon.1 + 10).max(if side { words + 8 } else if words > 0 { x.icon.1 + words + 10 } else { 0 });
        let (mut at, mut row) = (4, 0);
        let mut first = 0;
        for i in 0..x.v.len() {
            let (b, r) = (x.v[i].b, n[i]);
            let pic = if b.image == -2 { 0 } else { x.icon.0 };
            let w = if b.kind & 1 != 0 { if b.image > 0 { b.image } else { 8 } } else if x.v[i].w > 0 { x.v[i].w }
                else if side && r.w() > 0 { pic + r.w() + if pic > 0 { 16 } else { 12 } } else { x.size.0.max(pic + 10).max(r.w() + 12) } + if b.kind & 0x88 == 8 && x.ex & 1 != 0 { 14 } else { 0 };
            if b.state & HIDDEN != 0 { x.v[i].r = Rect::default(); continue; }
            if f & 0x200 != 0 && at + w > c.r && i > first { (at, row, first) = (4, row + 1, i); }
            x.v[i].r = Rect::size(w, tall).at(at, 3 + row * (tall + 2));
            at += w;
            if b.state & WRAP != 0 { (at, row, first) = (4, row + 1, i + 1); }
        }
        x.size.1 = x.size.1.min(tall);
        x.rows = row + 1;
    });
    // Un cartellino per ogni pulsante: il testo suo, o quello che il programma dà quando serve.
    if let Some((tip, v)) = with(h, |_, x: &mut Bar| (x.tips, x.v.iter().filter(|t| t.b.kind & 1 == 0).map(|t| (t.b.id as usize, t.r, t.text.clone())).collect())).filter(|x| x.0 != 0) {
        tips::tools(tip, h, v);
    }
    repaint(h);
}

/// Alta quanto serve, larga quanto chi la contiene, in cima (o in fondo).
unsafe fn fit(h: Hwnd) {
    lay(h);
    let f = style(h);
    // Dentro una fascia il posto lo dà lei.
    if f & 4 != 0 || is(GetParent(h), "rebarwindow32") {
        return;
    }
    let t = with(h, |_, x: &mut Bar| x.v.iter().map(|t| t.r.b).max().unwrap_or(x.icon.1 + 12)).unwrap_or(0) + 3;
    stretch(h, t);
}

/// Il pulsante `i` è stato premuto fino in fondo.
unsafe fn click(h: Hwnd, i: usize) {
    let id = with(h, |_, x: &mut Bar| {
        let k = x.v[i].b.kind;
        if k & 6 == 6 {
            // Uno solo acceso nel suo gruppo.
            let group = |x: &Bar, j: usize| x.v[j].b.kind & 6 == 6;
            let (mut a, mut z) = (i, i);
            while a > 0 && group(x, a - 1) { a -= 1; }
            while z + 1 < x.v.len() && group(x, z + 1) { z += 1; }
            (a..=z).for_each(|j| x.v[j].b.state = x.v[j].b.state & !ON | (j == i) as u8);
        } else if k & 2 != 0 {
            x.v[i].b.state ^= ON;
        }
        x.v[i].b.id
    }).unwrap_or(0);
    repaint(h);
    send(GetParent(h), 0x111, id as usize & 0xFFFF, h as isize);
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let hit = |p: (i32, i32)| with(h, |_, x: &mut Bar| x.v.iter().position(|t| t.b.kind & 1 == 0 && t.r.has(p.0, p.1))).flatten();
    // Il pulsante che dà il comando `w`.
    let find = |x: &Bar| x.v.iter().position(|t| t.b.id == w as i32);
    let bit = |b: u8, on: bool| { let ok = with(h, |_, x: &mut Bar| find(x).map(|i| { let s = &mut x.v[i].b.state; *s = if on { *s | b } else { *s & !b } })).flatten().is_some(); if b == HIDDEN { lay(h) } else { repaint(h) } ok as isize };
    let has = |b: u8| with(h, |_, x: &mut Bar| find(x).map_or(-1, |i| (x.v[i].b.state & b != 0) as isize)).unwrap_or(-1);
    let set = |f: &dyn Fn(&mut Bar) -> usize| { let r = with(h, |_, x: &mut Bar| f(x)).unwrap_or(0); lay(h); r as isize };
    let get = |f: &dyn Fn(&mut Bar) -> isize| with(h, |_, x: &mut Bar| f(x)).unwrap_or(0);
    match m {
        0x81 => { born(h, Bar { icon: (16, 16), size: (23, 22), hot: -1, ..Bar::default() }); return base(h, m, w, l) }
        // Il testo di un cartellino lo dà il programma.
        0x4E => return send(GetParent(h), 0x4E, w, l),
        1 | 5 | 0x30 | 0x421 => {
            if m == 1 && style(h) & 0x100 != 0 {
                let n = wide(b"tooltips_class32");
                let t = CreateWindowExW(0, n.as_ptr(), core::ptr::null(), 0x8000_0000, 0, 0, 0, 0, h, 0, 0, 0);
                with(h, |_, x: &mut Bar| x.tips = t);
            } if m == 0x30 { base(h, m, w, l); } fit(h) }
        0x401..=0x406 => return bit([ENABLED, ON, DOWN, HIDDEN, 0x10, 0x80][m as usize - 0x401], l as u32 & 0xFFFF != 0),
        0x409..=0x40D => return has([ENABLED, ON, DOWN, HIDDEN, 0x10][m as usize - 0x409]),
        0x411 => { let ok = with(h, |_, x: &mut Bar| find(x).map(|i| x.v[i].b.state = l as u8)).flatten().is_some(); lay(h); return ok as isize }
        0x412 => return get(&|x| find(x).map_or(-1, |i| x.v[i].b.state as isize)),
        // `TBADDBITMAP`: di Windows, o del programma, che finiscono in un elenco nostro.
        0x413 => {
            let (inst, id) = *(l as *const (usize, usize));
            if inst == usize::MAX {
                return with(h, |_, x: &mut Bar| { x.stock = Some((0, id)); 0 }).unwrap_or(0);
            }
            let b = if inst == 0 { id } else { res::LoadBitmapW(inst, id) };
            let (list, size) = with(h, |_, x: &mut Bar| (x.own, x.icon)).unwrap_or((0, (16, 16)));
            let list = if list == 0 { common::ImageList_Create(size.0, size.1, 0, 0, 0) } else { list };
            let grey = 0xC0_C0C0;
            let at = common::ImageList_AddMasked(list, b, grey);
            if inst != 0 { dc::DeleteObject(b); }
            set(&|x| { x.own = list; if x.images == 0 { x.images = list } 0 });
            return at as isize;
        }
        0x414 | 0x415 | 0x443 | 0x444 => {
            let (many, big) = (matches!(m, 0x414 | 0x444), m > 0x440);
            let v = core::slice::from_raw_parts(l as *const Button, if many { w } else { 1 });
            for (k, b) in v.iter().enumerate() {
                let t = if b.text > 0 && b.kind & 1 == 0 && !is_num(b.text as usize) { given(b.text as usize, big).unwrap_or_default() } else { Vec::new() };
                with(h, |_, x: &mut Bar| {
                    let t = if b.text >= 0 && is_num(b.text as usize) { x.texts.get(b.text as usize).cloned().unwrap_or_default() } else { t };
                    let at = if many { x.v.len() } else { (w + k).min(x.v.len()) };
                    x.v.insert(at, Tool { b: *b, text: t, ..Tool::default() });
                });
            }
            fit(h);
            return 1;
        }
        0x416 => { set(&|x| { if w < x.v.len() { x.v.remove(w); } 0 }); return 1 }
        0x417 => return get(&|x| x.v.get(w).map(|t| *(l as *mut Button) = t.b).is_some() as isize),
        0x418 => return get(&|x| x.v.len() as isize),
        0x419 => return get(&|x| find(x).map_or(-1, |i| i as isize)),
        0x41C | 0x44D => {
            // Una risorsa, o testi uno dietro l'altro finché non ce n'è uno vuoto.
            let mut v = Vec::new();
            if w != 0 {
                let mut b = [0u16; 512];
                let n = res::LoadStringW(w, l as u32, b.as_mut_ptr(), 512).max(0) as usize;
                if n > 1 { v = b[1..n].split(|&c| c == b[0]).filter(|t| !t.is_empty()).map(|t| t.to_vec()).collect(); }
            } else {
                let mut p = l as usize;
                while v.len() < 1000 {
                    let (t, n) = if m == 0x44D { let u = units(p as *const u16); (u.to_vec(), 2 * u.len() + 2) } else { let b = bytes(p as *const u8); (given(p, false).unwrap_or_default(), b.len() + 1) };
                    if t.is_empty() { break; }
                    v.push(t);
                    p += n;
                }
            }
            return get(&|x| { let at = x.texts.len(); x.texts.extend(v.iter().cloned()); at as isize });
        }
        0x41D | 0x433 => return get(&|x| (if m == 0x433 { find(x) } else { Some(w) }).and_then(|i| x.v.get(i)).map(|t| *(l as *mut Rect) = t.r).is_some() as isize),
        0x41F => { set(&|x| { x.size = point(l); 0 }); return 1 }
        0x420 => { set(&|x| { x.icon = point(l); 0 }); return 1 }
        0x423 => return get(&|x| x.tips as isize),
        0x424 => { get(&|x| { x.tips = w; 0 }); }
        0x428 => return get(&|x| x.rows as isize),
        0x42A => { let ok = with(h, |_, x: &mut Bar| find(x).map(|i| x.v[i].b.id = l as i32)).flatten().is_some(); return ok as isize }
        0x42B => { let ok = with(h, |_, x: &mut Bar| find(x).map(|i| x.v[i].b.image = l as i32)).flatten().is_some(); repaint(h); return ok as isize }
        0x42C => return get(&|x| find(x).map_or(0, |i| x.v[i].b.image as isize)),
        0x430 => return set(&|x| core::mem::replace(&mut x.images, l as usize)),
        0x431 => return get(&|x| x.images as isize),
        // Immagini di Windows in un elenco che ha già il programma.
        0x432 => { set(&|x| { x.stock = Some((0, w)); 0 }); }
        0x43A => return get(&|x| { let t = x.v.iter().find(|t| t.b.kind & 1 == 0).map_or((x.size.0, x.size.1), |t| (t.r.w(), t.r.h())); (t.0 & 0xFFFF | t.1 << 16) as isize }),
        0x445 => return { let p = *(l as *const (i32, i32)); hit(p).map_or(-1, |i| i as isize) },
        0x453 => return get(&|x| { *(l as *mut (i32, i32)) = (x.v.iter().map(|t| t.r.r).max().unwrap_or(0), x.v.iter().map(|t| t.r.b).max().unwrap_or(0)); 1 }),
        0x454 => return set(&|x| { let old = x.ex; x.ex = if w == 0 { l as usize } else { old & !w | l as usize & w }; old }),
        0x455 => return get(&|x| x.ex as isize),
        // `TBBUTTONINFO`: misura, che cosa, comando, immagine, stato, stile, larghezza, dato, testo.
        0x440 | 0x442 => {
            let p = l as *const u32;
            let (mask, cx) = (*p.add(1), *(p.add(4) as *const u16).add(1) as i32);
            let t = if mask & 2 != 0 { Some(given(*(p.add(8) as *const usize), m == 0x440).unwrap_or_default()) } else { None };
            let ok = with(h, |_, x: &mut Bar| {
                let i = if mask & 0x8000_0000 != 0 { Some(w) } else { find(x) }?;
                let b = x.v.get_mut(i)?;
                if mask & 1 != 0 { b.b.image = *p.add(3) as i32; }
                if let Some(t) = t { b.text = t; }
                if mask & 4 != 0 { b.b.state = *p.add(4) as u8; }
                if mask & 8 != 0 { b.b.kind = (*p.add(4) >> 8) as u8; }
                if mask & 0x10 != 0 { b.b.data = *(p.add(6) as *const usize); }
                if mask & 0x20 != 0 { b.b.id = *p.add(2) as i32; }
                if mask & 0x40 != 0 { b.w = cx; }
                Some(())
            }).flatten().is_some();
            lay(h);
            return ok as isize;
        }
        0x200 => {
            let i = hit(point(l)).map_or(-1, |i| i as i32);
            if with(h, |_, x: &mut Bar| core::mem::replace(&mut x.hot, i)) != Some(i) { repaint(h); }
            wnd::TrackMouseEvent(&C4(24, 2, h, 0));
        }
        0x2A3 => { with(h, |_, x: &mut Bar| x.hot = -1); repaint(h) }
        0x201 | 0x203 => {
            let p = point(l);
            let Some(i) = hit(p) else { return 0 };
            let Some((b, r, ex)) = with(h, |_, x: &mut Bar| (x.v[i].b, x.v[i].r, x.ex)) else { return 0 };
            if b.state & ENABLED == 0 {
                return 0;
            }
            // La freccia di un pulsante con l'elenco: lo apre il programma.
            if b.kind & 0x80 != 0 || b.kind & 8 != 0 && (ex & 1 == 0 || p.0 >= r.r - 14) {
                notify(h, -710, &[b.id as u32 as usize, b.image as u32 as usize | (b.id as u32 as usize) << 32, b.state as usize | (b.kind as usize) << 8, b.data, b.text as usize, 0, 0, r.l as u32 as usize | (r.t as u32 as usize) << 32, r.r as u32 as usize | (r.b as u32 as usize) << 32]);
                return 0;
            }
            let press = |on: bool| { let c = with(h, |_, x: &mut Bar| x.v.get_mut(i).map(|t| { let old = t.b.state; t.b.state = if on { old | DOWN } else { old & !DOWN }; old != t.b.state })).flatten(); if c == Some(true) { repaint(h) } };
            SetCapture(h);
            press(true);
            let mut inside = true;
            modal(h, |m| {
                match m {
                    Some(m) if m.msg == 0x200 => { let p = point(m.l); inside = r.has(p.0, p.1); press(inside) }
                    Some(m) if m.msg == 0x202 => return false,
                    _ => {}
                }
                true
            });
            let done = inside && GetCapture() == h;
            press(false);
            if GetCapture() == h { ReleaseCapture(); }
            if done { click(h, i); }
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            look(d, c, |j, o| j.pen().fill(o, &draw::Ink::Solid(FACE)));
            let style_ = style(h);
            let side = style_ & 0x1000 != 0;
            let Some((v, images, stock, icon, hot, ex)) = with(h, |_, x: &mut Bar| ((0..x.v.len()).map(|i| (x.v[i].b, x.label(i, style_), x.v[i].r)).collect::<Vec<_>>(), x.images, x.stock, x.icon, x.hot, x.ex)) else { return };
            for (i, (b, t, r)) in v.into_iter().enumerate().filter(|x| !x.1 .2.empty()) {
                if b.kind & 1 != 0 {
                    let x = (r.l + r.r) / 2;
                    look(d, Rect::new(x, r.t + 4, x + 1, r.b - 4), |j, o| j.pen().fill(o, &draw::Ink::Solid(LINE)));
                    continue;
                }
                let off = b.state & ENABLED == 0;
                let fill = if b.state & (ON | DOWN) != 0 { Some(0xDD_E5FB) } else if hot == i as i32 && !off { Some(0xE3_E4E5) } else { None };
                if let Some(f) = fill { look(d, r.grow(-1, 0), |j, o| slab(&j.pen(), o, 6.0, f, f, 0.0)); }
                let mut q = r;
                if b.kind & 0x88 == 8 && ex & 1 != 0 { q.r -= 14; look(d, Rect { l: q.r - 2, ..r }, |j, o| arrow(j, o, 1, if off { GREY } else { INK })); }
                if b.image != -2 {
                    let (x, y) = if side && !t.is_empty() { (q.l + 6, q.t + (q.h() - icon.1) / 2) } else { (q.l + (q.w() - icon.0) / 2, if t.is_empty() { q.t + (q.h() - icon.1) / 2 } else { q.t + 4 }) };
                    if let (0, Some((_, id))) = (images, stock) {
                        let all: &[_] = match id { 4 | 5 | 12 => &VIEW, 8 | 9 | 13 => &HISTORY, _ => &STOCK };
                        if let Some(p) = all.get(b.image as usize) {
                            look(d, Rect::size(icon.0, icon.1).at(x, y), |j, o| {
                                let at = |p: &(i32, i32)| (o.l + p.0 * icon.0 / 16, o.t + p.1 * icon.1 / 16);
                                p.iter().for_each(|l| j.pen().thick(&l.iter().map(at).collect::<Vec<_>>(), false, 1, &draw::Ink::Solid(if off { LINE } else { INK })));
                            });
                        }
                    } else {
                        common::ImageList_Draw(images, b.image & 0xFFFF, d, x, y, 1);
                        // Spento: la figura resta, sbiadita dal fondo.
                        if off { look(d, Rect::size(icon.0, icon.1).at(x, y), |j, o| j.pen().mask(&Mask { ox: 0, oy: 0, w: o.w(), h: o.h(), a: alloc::vec![170; (o.w() * o.h()) as usize], ..Mask::default() }, o.l, o.t, &draw::Ink::Solid(FACE))); }
                    }
                    if side { q.l = x + icon.0 } else { q.t = y + icon.1 }
                }
                if !t.is_empty() {
                    color(d, if off { GREY } else { INK });
                    write(d, &t, q.grow(-2, 0), 0x4_0025);
                }
            }
        }),
        _ => return base(h, m, w, l),
    }
    0
}

w! {
    fn CreateToolbarEx(p: Hwnd, style: u32, id: u32, _n: i32, inst: usize, bmp: usize, v: *const Button, count: i32, bw: i32, bh: i32, iw: i32, ih: i32, _size: u32) -> Hwnd {
        let n = wide(b"ToolbarWindow32");
        let h = CreateWindowExW(0, n.as_ptr(), core::ptr::null(), style | 0x4000_0000, 0, 0, 0, 0, p, id as usize, inst, 0);
        if iw > 0 { send(h, 0x420, 0, (iw & 0xFFFF | ih << 16) as isize); }
        if bw > 0 { send(h, 0x41F, 0, (bw & 0xFFFF | bh << 16) as isize); }
        send(h, 0x413, 0, &(inst, bmp) as *const (usize, usize) as isize);
        send(h, 0x444, count as usize, v as isize);
        h
    }
}
