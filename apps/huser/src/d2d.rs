//! Direct2D quanto basta per scrivere su un contesto di GDI (`ID2D1DCRenderTarget`): ci passa il testo di LibreOffice quando stampa.
//! Finestre, curve e immagini mancano: chi le chiede sente di no e disegna in un altro modo.
use crate::com::{add, ask, release, Com, Id, Ref, Table, NOT_DONE};
use crate::draw::Ink;
use crate::dwrite::{ink, Point, Run, STILL};
use crate::sfnt::Matrix;
use crate::*;
use core::cell::Cell;

struct Target { dc: Cell<usize>, at: Cell<Rect>, turn: Cell<Matrix> }
/// Un colore solo: rosso, verde, blu e quanto copre.
struct Brush(Cell<[f32; 4]>);

const FACTORY: [Id; 1] = [(0x06152247, 0x07)];
const fn fine(n: usize) -> *const () { com::mute::<0>(n) }
const fn none(n: usize) -> *const () { com::mute::<NOT_DONE>(n) }
static FACTORY_T: Table<17> = table!(ask::<()> add::<()> release::<()> fine(1) dpi none(3) none(3) none(3) none(5) none(4) none(2) none(5) none(4) none(4) none(4) none(4) target);
static THE: Com<()> = Com::fixed(&FACTORY_T, &FACTORY, ());
static TARGET_T: Table<58> = table!(ask::<Target> add::<Target> release::<Target> factory none(7) none(4) none(5) none(5) brush none(6) none(5) none(5) none(6) none(3) none(2)
    fine(8) fine(5) fine(3) fine(5) fine(3) fine(5) fine(3) fine(5) fine(4) fine(3) fine(6) fine(6) fine(8) fine(6) run turn turned fine(2) fine(1) fine(2) fine(1) fine(2) fine(2) fine(5) fine(3) fine(3) fine(1) fine(3) fine(2) fine(2)
    fine(3) fine(1) fine(2) fine(1) fine(3) format fine(3) dpi size pixels most fine(2) bind);
static BRUSH_T: Table<10> = table!(ask::<Brush> add::<Brush> release::<Brush> factory fine(2) fine(2) full turned_0 color colored);

w! {
    fn D2D1CreateFactory(_how: u32, g: *const u8, _o: usize, o: *mut *mut Com<()>) -> u32 { ask(&THE as *const _ as *mut Com<()>, g, o) }
}

com! {
    fn factory(_t: usize, o: *mut *const Com<()>) { *o = &THE }
    fn dpi(_t: usize, x: *mut f32, y: *mut f32) { (*x, *y) = (96.0, 96.0) }
    fn target(_t: usize, _p: usize, o: *mut *mut Com<Target>) -> u32 {
        Ref::new(&TARGET_T, &[(0x1c51bc64, 0x50), (0x2cd90694, 0xf9)], Target { dc: Cell::new(0), at: Cell::new(Rect::size(0, 0)), turn: Cell::new(STILL) }).give(o)
    }
    fn bind(t: &Com<Target>, dc: usize, r: *const Rect) -> u32 { t.it.dc.set(dc); t.it.at.set(*r); 0 }
    fn brush(_t: usize, c: *const [f32; 4], _p: usize, o: *mut *mut Com<Brush>) -> u32 { Ref::new(&BRUSH_T, &[(0x2cd906a9, 0xf9)], Brush(Cell::new(*c))).give(o) }
    fn color(t: &Com<Brush>, c: *const [f32; 4]) { t.it.0.set(*c) }
    fn colored(t: &Com<Brush>, o: *mut [f32; 4]) -> *mut [f32; 4] { *o = t.it.0.get(); o }
    fn full(_t: usize) -> f32 { 1.0 }
    fn run(t: &Com<Target>, p: Point, r: *const Run, b: &Com<Brush>, _m: u32) {
        let (t, c) = (&t.it, b.it.0.get());
        let m = ink(r, 1.0, &t.turn.get(), p.0, p.1);
        let c = (0..3).fold(0, |v, i| v | ((c[i] * 255.0 + 0.5) as u32) << (16 - 8 * i));
        st(|s| {
            let (Some(mut j), Some(d)) = (s.job(t.dc.get()), s.dcs.get(t.dc.get())) else { return };
            let r = t.at.get();
            let r = d.r(r.l, r.t, r.r, r.b).at(j.org.0, j.org.1);
            j.clip.clip(&r);
            j.pen().mask(&m, r.l, r.t, &Ink::Solid(c));
        })
    }
    fn turn(t: &Com<Target>, m: *const Matrix) { t.it.turn.set(*m) }
    fn turned(t: &Com<Target>, o: *mut Matrix) { *o = t.it.turn.get() }
    fn turned_0(_t: usize, o: *mut Matrix) { *o = STILL }
    fn format(_t: usize, o: *mut [u32; 2]) -> *mut [u32; 2] { *o = [87, 1]; o }
    fn size(t: &Com<Target>, o: *mut [f32; 2]) -> *mut [f32; 2] { let r = t.it.at.get(); *o = [r.w() as f32, r.h() as f32]; o }
    fn pixels(t: &Com<Target>, o: *mut [i32; 2]) -> *mut [i32; 2] { let r = t.it.at.get(); *o = [r.w(), r.h()]; o }
    fn most(_t: usize) -> u32 { 16384 }
}
