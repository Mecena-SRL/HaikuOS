//! La casella ricca di Windows (`RichEdit`): la casella di testo, con il testo che arriva a pezzi, la ricerca e i colori.
//! Il carattere e il colore sono uno solo per tutto il testo; l'RTF non si interpreta. Dentro, un a capo è una lettera sola.
use crate::ctl::*;
use crate::edit::{is_word, replace, set_text, show, Edit};
use crate::msg::send;
use crate::sheet::at;
use crate::wnd::*;
use crate::*;

#[derive(Default)]
pub struct Rich {
    pub paper: Option<u32>,
    pub ink: Option<u32>,
    pub wrap: bool,
    /// Le barre che può mostrare: lo stile dice solo quali si vedono adesso.
    pub bars: u32,
    /// Che cosa vuole sapere il programma (`EM_SETEVENTMASK`).
    mask: isize,
    /// Altezza in ventesimi di punto, grassetto e simili (`CFE_…`), nome.
    tall: i32,
    how: u32,
    name: [u16; 32],
    font: usize,
}

const COLOR: u32 = 0x4000_0000;
const SIZE: u32 = 0x8000_0000;
const NAME: u32 = 0x2000_0000;

/// Ogni a capo diventa `\n`, contato una volta sola come vuole `RichEdit`.
pub fn single(t: &[u16]) -> Vec<u16> {
    t.iter().enumerate().filter(|&(i, &c)| c != 13 || t.get(i + 1) != Some(&10)).map(|(_, &c)| if c == 13 { 10 } else { c }).collect()
}
/// Per chi sta fuori: `\r\n`.
pub fn double(t: &[u16]) -> Vec<u16> {
    t.iter().flat_map(|&c| [(c == 10).then_some(13), Some(c)]).flatten().collect()
}

/// Cerca `what` da `a` a `b` (-1 è il fondo, o la cima andando indietro). `how`: 1 in avanti, 2 parola intera, 4 maiuscole.
fn find(t: &[u16], what: &[u16], a: i32, b: i32, how: u32) -> Option<usize> {
    let same = |x: &[u16]| if how & 4 != 0 { x == what } else { lower(x) == lower(what) };
    let (len, n) = (t.len(), what.len());
    let end = |i: usize| i == 0 || i >= len || !(is_word(t[i - 1]) && is_word(t[i]));
    let fits = |&i: &usize| i + n <= len && same(&t[i..i + n]) && (how & 2 == 0 || end(i) && end(i + n));
    let (a, far) = ((a.max(0) as usize).min(len), if b < 0 { None } else { Some(b as usize) });
    if n == 0 { return None; }
    if how & 1 != 0 { (a..(far.unwrap_or(len).min(len) + 1).saturating_sub(n)).find(fits) } else { (far.unwrap_or(0)..(a + 1).saturating_sub(n)).rev().find(fits) }
}

/// `CHARFORMAT`: colore, misura, nome e stile del carattere.
unsafe fn format(h: Hwnd, p: usize, wide: bool) {
    let u = |o| at::<u32>(p, o);
    let (mask, how) = (u(4), u(8));
    let name = if wide { units((p + 26) as *const u16).to_vec() } else { wide_ptr((p + 26) as *const u8) };
    let Some((old, new)) = with(h, |_, e: &mut Edit| {
        let r = e.rich.as_mut()?;
        if mask & COLOR != 0 { r.ink = (how & COLOR == 0).then(|| u(20)); }
        if mask & SIZE != 0 { r.tall = u(12) as i32; }
        r.how = r.how & !(mask & 15) | how & mask & 15;
        if mask & NAME != 0 { r.name = [0; 32]; name.iter().take(31).enumerate().for_each(|(i, &c)| r.name[i] = c); }
        Some((r.font, (r.tall, r.how, r.name)))
    }).flatten() else { return };
    if mask & (SIZE | NAME | 15) != 0 {
        let (tall, how, name) = new;
        let on = |b: u32| (how & b != 0) as u32;
        let f = text::CreateFontW(-(tall * 96 + 720) / 1440, 0, 0, 0, if how & 1 != 0 { 700 } else { 400 }, on(2), on(4), on(8), 1, 0, 0, 0, 0, name.as_ptr());
        with(h, |_, e: &mut Edit| if let Some(r) = &mut e.rich { r.font = f });
        send(h, 0x30, f, 0);
        if old != 0 { dc::DeleteObject(old); }
    }
    repaint(h);
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let p = l as usize;
    let text = |a: usize, b: usize| with(h, |_, e: &mut Edit| e.t[a.min(e.t.len())..b.min(e.t.len()).max(a.min(e.t.len()))].to_vec()).unwrap_or_default();
    let rich = |f: &mut dyn FnMut(&mut Rich) -> isize| with(h, |_, e: &mut Edit| e.rich.as_mut().map_or(0, f)).unwrap_or(0);
    let sel = || with(h, |_, e: &mut Edit| e.sel()).unwrap_or_default();
    // Il testo chiesto a pezzi ha `\r` per ogni a capo.
    let out = |t: Vec<u16>, to: usize| { let t: Vec<u16> = t.into_iter().map(|c| if c == 10 { 13 } else { c }).collect(); copy(&t, to as *mut u16, t.len() + 1) as isize };
    match m {
        0x81 => {
            let r = edit::proc(h, m, w, l);
            let bars = style(h);
            with(h, |_, e: &mut Edit| (e.rich, e.limit) = (Some(Rich { wrap: bars & 0x80 == 0, bars, tall: 195, ..Rich::default() }), 0x7FFF_FFFE));
            set_text(h, &text(0, usize::MAX));
            return r;
        }
        0xD => return copy(&double(&text(0, usize::MAX)), l as *mut u16, w) as isize,
        0xE => return double(&text(0, usize::MAX)).len() as isize,
        0x82 => { let f = with(h, |_, e: &mut Edit| e.rich.take().map_or(0, |r| r.font)).unwrap_or(0); if f != 0 { dc::DeleteObject(f); } }
        // `EM_CANPASTE`, `EM_EXGETSEL`, `EM_EXLIMITTEXT`, `EM_EXSETSEL`
        0x432 => return clip::text(h).is_some() as isize,
        0x434 => { let s = sel(); (l as *mut [i32; 2]).write_unaligned([s.0 as i32, s.1 as i32]); return 0 }
        0x435 => { edit::proc(h, 0xC5, p, 0); return 0 }
        0x437 => { let [a, b] = at::<[i32; 2]>(p, 0); edit::proc(h, 0xB1, a as usize, b as isize); return sel().1 as isize }
        // `EM_GETCHARFORMAT`
        0x43A => {
            rich(&mut |r| {
                for (o, v) in [(4, COLOR | SIZE | NAME | 15), (8, r.how | if r.ink.is_none() { COLOR } else { 0 }), (12, r.tall as u32), (16, 0), (20, r.ink.unwrap_or(0))] { ((p + o) as *mut u32).write_unaligned(v); }
                if at::<u32>(p, 0) >= 92 { copy(units(r.name.as_ptr()), (p + 26) as *mut u16, 32); }
                0
            });
            return (COLOR | SIZE | NAME | 15) as isize;
        }
        // `EM_GETSELTEXT`, `EM_GETTEXTRANGE`
        0x43E => { let s = sel(); return out(text(s.0, s.1), p) }
        0x44B => { let [a, b] = at::<[i32; 2]>(p, 0); return out(text(a.max(0) as usize, b as usize), at(p, 8)) }
        0x443 => { let old = rich(&mut |r| r.paper.replace(l as u32).map_or(0xFF_FFFF, |c| c as isize)); if w != 0 { rich(&mut |r| { r.paper = None; 0 }); } repaint(h); return old }
        // `EM_SETCHARFORMAT`: per una parte sola del testo ancora no.
        0x444 => { let s = sel(); let n = text(0, usize::MAX).len(); if w & 5 != 1 || s == (0, n) { format(h, p, at::<u32>(p, 0) >= 92); } return 1 }
        0x445 => return rich(&mut |r| core::mem::replace(&mut r.mask, l)),
        0x43B => return rich(&mut |r| r.mask),
        // `EM_SETTARGETDEVICE`: qui serve solo a dire se le righe lunghe vanno a capo.
        0x448 => {
            rich(&mut |r| { r.wrap = l == 0; 0 });
            edit::proc(h, 5, 0, 0);
            return 1;
        }
        // `EM_STREAMIN`: il testo lo dà il programma, un pezzo per volta.
        0x449 => {
            let more: unsafe extern "system" fn(usize, *mut u8, i32, *mut i32) -> u32 = at(p, P + 4);
            let (mut all, mut b) = (Vec::new(), alloc::vec![0u8; 0x4000]);
            loop {
                let mut n = 0;
                let e = more(at(p, 0), b.as_mut_ptr(), b.len() as i32, &mut n);
                ((p + P) as *mut u32).write_unaligned(e);
                if e != 0 || n <= 0 { break; }
                all.extend_from_slice(&b[..(n as usize).min(b.len())]);
            }
            let mut t: Vec<u16> = if w & 0x10 != 0 { all.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect() } else { wide(&all) };
            if w & 0x10 == 0 { t.pop(); }
            if w & 0x8000 != 0 { let s = sel(); replace(h, s.0, s.1, &t, true); } else { set_text(h, &t); }
            return t.len() as isize;
        }
        // `EM_SETOPTIONS`: gli stessi numeri degli stili.
        0x44D | 0x44E => {
            const ALL: u32 = 0x19C0;
            let (old, l) = (style(h), l as u32);
            let new = match (m, w) { (0x44E, _) => old, (_, 1) => l, (_, 2) => old | l, (_, 3) => old & l, _ => old ^ l } & ALL | old & !ALL;
            st(|s| if let Some(x) = s.wnds.get_mut(h) { x.style = new });
            repaint(h);
            return (new & ALL) as isize;
        }
        // `EM_FINDTEXT`, `EM_FINDTEXTEX`, e le stesse in largo
        0x438 | 0x44F | 0x47B | 0x47C => {
            let [a, b] = at::<[i32; 2]>(p, 0);
            let what = single(&if m > 0x450 { units(at(p, 8)).to_vec() } else { let mut t = wide_ptr(at(p, 8)); t.pop(); t });
            let r = find(&text(0, usize::MAX), &what, a, b, w as u32);
            if m & 0xF >= 0xC { let v = r.map_or([-1; 2], |i| [i as i32, (i + what.len()) as i32]); ((p + 8 + P) as *mut [i32; 2]).write_unaligned(v); }
            return r.map_or(-1, |i| i as isize);
        }
        0x45B => return 0,
        // `EM_GETTEXTLENGTHEX`, `EM_SETTEXTEX`
        0x45F => { let t = text(0, usize::MAX); let f = at::<[u32; 2]>(w, 0); let t = if f[0] & 1 != 0 { double(&t) } else { t }; return if f[1] == 1200 { t.len() * if f[0] & 16 != 0 { 2 } else { 1 } } else { narrow(&t).len() } as isize }
        0x461 => {
            let f = at::<[u32; 2]>(w, 0);
            let t = if f[1] == 1200 { units(l as *const u16).to_vec() } else { let mut t = wide_ptr(l as *const u8); t.pop(); t };
            if f[0] & 2 != 0 { let s = sel(); replace(h, s.0, s.1, &t, true); } else { set_text(h, &t); }
            return 1;
        }
        _ => {}
    }
    let r = edit::proc(h, m, w, l);
    // Le righe si contano, ma il cursore in vista lo decide chi scrive.
    if m == 0xB1 { show(h, true); }
    r
}
