//! `ReBarWindow32`, le fasce che tengono barre e campi uno accanto all'altro, e `ComboBoxEx32`, il menu a tendina con le figure.
use crate::common::{give, given, notify, packet, thin};
use crate::ctl::*;
use crate::look::{BLUE, FACE, GREY, INK, PAPER};
use crate::msg::send;
use crate::wnd::*;
use crate::*;

// ---- Fasce ----

/// `REBARBANDINFO`
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Info { size: u32, mask: u32, style: u32, color: [u32; 2], text: usize, cap: u32, image: i32, child: Hwnd, min: [i32; 2], cx: i32, bmp: usize, id: u32, tall: [i32; 3], ideal: i32, data: isize, head: i32, more: [i32; 5] }

const BREAK: u32 = 1;
const HIDE: u32 = 8;
#[derive(Default)]
struct Band { i: Info, text: Vec<u16>, r: Rect }
#[derive(Default)]
struct Bar { v: Vec<Band>, rows: Vec<i32>, tall: i32, busy: bool }

/// Mette in fila le fasce: una va a capo se lo chiede, o se non ci sta. L'ultima di una riga prende lo spazio che resta.
unsafe fn lay(h: Hwnd) {
    if with(h, |_, b: &mut Bar| core::mem::replace(&mut b.busy, true)) != Some(false) {
        return;
    }
    let (all, f) = (area(h).w(), style(h));
    let t: Vec<Vec<u16>> = with(h, |_, b: &mut Bar| b.v.iter().map(|b| b.text.clone()).collect()).unwrap_or_default();
    let t: Vec<Rect> = sizing(h, |d| t.iter().map(|t| if t.is_empty() { Rect::default() } else { measure(d, t, 0, 0x20) }).collect());
    let gap = if f & 0x400 != 0 { 2 } else { 0 };
    let (kids, tall, changed) = with(h, |_, b: &mut Bar| {
        // Dove sta il testo, quanto è larga al minimo e quanto è alta una fascia.
        let head = |b: &Band, t: &Rect| if b.i.head > 0 { b.i.head } else if t.w() > 0 { t.w() + 12 } else { 4 };
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut used = 0;
        for i in (0..b.v.len()).filter(|&i| b.v[i].i.style & HIDE == 0) {
            let w = head(&b.v[i], &t[i]) + b.v[i].i.min[0] + 4;
            if rows.is_empty() || b.v[i].i.style & BREAK != 0 || used + w > all { rows.push(Vec::new()); used = 0; }
            rows.last_mut().unwrap().push(i);
            used += w;
        }
        let (mut y, mut kids) = (0, Vec::new());
        b.rows.clear();
        for row in &rows {
            let tall = row.iter().map(|&i| b.v[i].i.min[1].max(b.v[i].i.tall[0] * (b.v[i].i.style >> 6 & 1) as i32).max(t[i].h()).max(8)).max().unwrap_or(0) + 4;
            // Le altre hanno la misura chiesta, ma lasciano a chi viene dopo il suo minimo.
            let mut rest: i32 = row.iter().map(|&i| head(&b.v[i], &t[i]) + b.v[i].i.min[0] + 4).sum();
            let mut x = 0;
            for (k, &i) in row.iter().enumerate() {
                let n = head(&b.v[i], &t[i]);
                let min = n + b.v[i].i.min[0] + 4;
                rest -= min;
                let w = if k + 1 == row.len() { all - x } else { b.v[i].i.cx.max(min).min(all - x - rest).max(min) };
                b.v[i].r = Rect::size(w, tall).at(x, y);
                if b.v[i].i.child != 0 { kids.push((b.v[i].i.child, Rect::size((w - n - 4).max(0), tall - 4).at(x + n, y + 2), b.v[i].i.min[1])); }
                x += w;
            }
            b.rows.push(tall);
            y += tall + gap;
        }
        for x in &mut b.v { if x.i.style & HIDE != 0 { x.r = Rect::default(); kids.push((x.i.child, Rect::default(), 0)); } }
        let y = (y - gap).max(0);
        (kids, y, core::mem::replace(&mut b.tall, y) != y)
    }).unwrap_or_default();
    for (kid, r, own) in kids.into_iter().filter(|k| k.0 != 0) {
        let own = if own > 0 { own.min(r.h()) } else { r.h() };
        SetWindowPos(kid, 0, r.l, r.t + (r.h() - own) / 2, r.w(), own, if r.empty() { 0x97 } else { 0x54 });
    }
    // Alta quanto le sue righe, larga quanto chi la contiene.
    if f & 4 == 0 { stretch(h, tall); }
    let again = with(h, |_, b: &mut Bar| b.busy = false).is_some() && area(h).w() != all;
    if again { lay(h); }
    if changed { notify(h, -831, &[]); }
    repaint(h);
}

/// Scrive in `b` quello che dice il programma.
unsafe fn take(b: &mut Band, p: *const u8, big: bool) {
    let mut n = Info::default();
    let size = (*(p as *const u32) as usize).min(size_of::<Info>());
    core::ptr::copy_nonoverlapping(p, &mut n as *mut Info as *mut u8, size);
    let (i, m) = (&mut b.i, n.mask);
    if m & 1 != 0 { i.style = n.style; }
    if m & 2 != 0 { i.color = n.color; }
    if m & 4 != 0 { b.text = given(n.text, big).unwrap_or_default(); }
    if m & 8 != 0 { i.image = n.image; }
    if m & 0x10 != 0 { i.child = n.child; }
    if m & 0x20 != 0 { (i.min, i.tall) = (n.min, n.tall); }
    if m & 0x40 != 0 { i.cx = n.cx; }
    if m & 0x100 != 0 { i.id = n.id; }
    if m & 0x200 != 0 { i.ideal = n.ideal; }
    if m & 0x400 != 0 { i.data = n.data; }
    if m & 0x800 != 0 { i.head = n.head; }
}

pub unsafe extern "system" fn rebar(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let get = |f: &dyn Fn(&mut Bar) -> isize| with(h, |_, b: &mut Bar| f(b)).unwrap_or(0);
    let own = |k: Hwnd| if k != 0 { SetParent(k, h); ShowWindow(k, 8); };
    match m {
        0x81 => { born(h, Bar::default()); return base(h, m, w, l) }
        5 => lay(h),
        // Quello che dicono i controlli è per chi contiene le fasce.
        0x4E | 0x111 | 0x2B | 0x2C | 0x132..=0x138 => return send(GetParent(h), m, w, l),
        0x55 => return 2 - thin(h) as isize,
        0x401 | 0x40A => {
            let mut b = Band::default();
            take(&mut b, l as *const u8, m == 0x40A);
            let kid = b.i.child;
            with(h, |_, x: &mut Bar| { let at = (w as u32 as usize).min(x.v.len()); x.v.insert(at, b) });
            own(kid);
            lay(h);
            return 1;
        }
        0x402 => {
            let Some(b) = with(h, |_, b: &mut Bar| (w < b.v.len()).then(|| b.v.remove(w))).flatten() else { return 0 };
            if b.i.child != 0 { ShowWindow(b.i.child, 0); }
            lay(h);
            return 1;
        }
        0x403 | 0x404 => return 1,
        0x406 | 0x40B => {
            let Some(mut b) = with(h, |_, b: &mut Bar| b.v.get_mut(w).map(core::mem::take)).flatten() else { return 0 };
            let was = b.i.child;
            take(&mut b, l as *const u8, m == 0x40B);
            let kid = b.i.child;
            with(h, |_, x: &mut Bar| if let Some(x) = x.v.get_mut(w) { *x = b });
            if kid != was { own(kid); }
            lay(h);
            return 1;
        }
        0x41C | 0x41D => {
            let p = l as *mut Info;
            let (size, mask, text, cap) = ((*p).size, (*p).mask, (*p).text, (*p).cap);
            let Some((mut i, t)) = with(h, |_, b: &mut Bar| b.v.get(w).map(|b| (Info { cx: b.r.w().max(b.i.cx), ..b.i }, b.text.clone()))).flatten() else { return 0 };
            (i.size, i.mask, i.text, i.cap) = (size, mask, text, cap);
            core::ptr::copy_nonoverlapping(&i as *const Info as *const u8, p as *mut u8, (size as usize).min(size_of::<Info>()));
            if mask & 4 != 0 && text != 0 { give(&t, text, cap as usize, m == 0x41C); }
            return 1;
        }
        0x409 => return get(&|b| b.v.get(w).map(|b| *(l as *mut Rect) = b.r).is_some() as isize),
        0x408 => return get(&|b| {
            let p = l as *mut i32;
            let i = b.v.iter().position(|b| b.r.has(*p, *p.add(1)));
            (*p.add(2), *p.add(3)) = (if i.is_some() { 3 } else { 1 }, i.map_or(-1, |i| i as i32));
            *p.add(3) as isize
        }),
        0x40C => return get(&|b| b.v.len() as isize),
        0x40D => return get(&|b| b.rows.len() as isize),
        0x40E => return get(&|b| b.rows.get(w).copied().unwrap_or(0) as isize),
        0x410 => return get(&|b| b.v.iter().position(|b| b.i.id as usize == w).map_or(-1, |i| i as isize)),
        0x417 => { lay(h); return 1 }
        0x41B => return get(&|b| b.tall as isize),
        0x422 => { *(l as *mut Rect) = Rect::new(4, 2, 4, 2); }
        0x423 => {
            let ok = get(&|b| b.v.get_mut(w).map(|b| b.i.style = if l != 0 { b.i.style & !HIDE } else { b.i.style | HIDE }).is_some() as isize);
            lay(h);
            return ok;
        }
        0x427 => {
            let ok = get(&|b| (w < b.v.len() && (l as usize) < b.v.len()).then(|| { let x = b.v.remove(w); b.v.insert(l as usize, x) }).is_some() as isize);
            lay(h);
            return ok;
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            look(d, c, |j, o| j.pen().fill(o, &draw::Ink::Solid(FACE)));
            color(d, INK);
            let t: Vec<(Rect, Vec<u16>)> = with(h, |_, b: &mut Bar| b.v.iter().filter(|b| !b.text.is_empty() && !b.r.empty()).map(|b| (b.r, b.text.clone())).collect()).unwrap_or_default();
            for (r, t) in t { write(d, &t, Rect { l: r.l + 6, ..r }, 0x24); }
        }),
        _ => return base(h, m, w, l),
    }
    0
}

// ---- Menu a tendina con le figure ----

/// Una voce: figura, figura quando è scelta, rientro.
#[derive(Clone, Copy, Default)]
struct Item { image: i32, sel: i32, indent: i32 }
#[derive(Default)]
struct Ex {
    v: Vec<Item>,
    /// La figura del campo dove si scrive.
    field: i32,
    images: usize,
    combo: Hwnd,
    edit: Hwnd,
    ex: usize,
    changed: bool,
}
/// `COMBOBOXEXITEM`
#[repr(C)]
struct Entry { mask: u32, at: isize, text: usize, cap: i32, image: i32, sel: i32, over: i32, indent: i32, data: isize }

/// Alto quanto il suo menu a tendina, e niente di più.
unsafe fn fit(h: Hwnd, combo: Hwnd) {
    let icon = with(h, |s, x: &mut Ex| s.lists.get(x.images).map_or(0, |l| if x.ex & 1 == 0 { l.w } else { 0 })).unwrap_or(0);
    combo::inset(combo, if icon > 0 { icon + 6 } else { 0 });
    let mut r = Rect::default();
    GetWindowRect(combo, &mut r);
    if style(combo) & 3 > 1 { SetWindowPos(h, 0, 0, 0, area(h).w(), r.h(), 0x16); }
}

/// La persona ha finito di scrivere: perché, e se c'è una voce uguale.
unsafe fn ended(h: Hwnd, why: u32) -> isize {
    let Some((combo, edit, changed)) = with(h, |_, x: &mut Ex| (x.combo, x.edit, core::mem::take(&mut x.changed))) else { return 0 };
    let mut t = alloc::vec![0u16; 260];
    send(edit, 0xD, 260, t.as_mut_ptr() as isize);
    let at = if changed { send(combo, 0x158, usize::MAX, t.as_ptr() as isize) } else { send(combo, 0x147, 0, 0) };
    let mut p = packet(h, 0, &pack(&[D(changed as u32), D(at as u32)]));
    let text = 3 * P + 8;
    p.resize(640 / P, 0);
    let (big, q) = (!thin(h), p.as_mut_ptr() as *mut u8);
    p[2] = if big { -806i32 } else { -805 } as u32 as usize;
    t.push(0);
    give(units(t.as_ptr()), q as usize + text, 260, big);
    *(q.add(text + if big { 520 } else { 260 }) as *mut u32) = why;
    send(GetParent(h), 0x4E, p[1], q as isize)
}
/// I tasti del campo: Invio e Esc sono la fine di quello che si scrive.
unsafe extern "system" fn typing(e: Hwnd, m: u32, w: usize, l: isize, _id: usize, h: usize) -> isize {
    if matches!(m, 0x100 | 0x102) && matches!(w, 13 | 27) && send(GetParent(e), 0x157, 0, 0) == 0 {
        if m == 0x100 { ended(h, if w == 13 { 2 } else { 3 }); }
        return 0;
    }
    common::DefSubclassProc(e, m, w, l)
}

/// Prende da `p` le figure di una voce.
unsafe fn pics(i: &mut Item, p: &Entry) {
    if p.mask & 2 != 0 { i.image = p.image; if p.mask & 4 == 0 { i.sel = p.image; } }
    if p.mask & 4 != 0 { i.sel = p.sel; }
    if p.mask & 0x10 != 0 { i.indent = p.indent; }
}

pub unsafe extern "system" fn comboex(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let (combo, edit) = with(h, |_, x: &mut Ex| (x.combo, x.edit)).unwrap_or_default();
    match m {
        // La barra e il bordo sono del menu a tendina, non suoi.
        0x81 => { born(h, Ex { field: -1, ..Ex::default() }); st(|s| if let Some(w) = s.wnds.get_mut(h) { (w.style, w.ex) = (w.style & !(WS_VSCROLL | WS_BORDER), w.ex & !0x200) }); return base(h, m, w, l) }
        1 => {
            let c = &*(l as *const Create);
            // Le voci le disegniamo noi, ma i testi stanno nell'elenco.
            let s = style(h) & (3 | 0x40 | 0x80 | 0x400 | 0x800 | 0x2000 | 0x4000 | WS_DISABLED) | 0x210 | WS_CHILD | WS_VISIBLE;
            let k = CreateWindowExW(0, wide(b"combobox").as_ptr(), c.name as *const u16, s | WS_VSCROLL, 0, 0, c.w, c.h, h, c.menu & 0xFFFF, c.inst, 0);
            let mut b = [0usize; 13];
            send(k, 0x164, 0, b.as_mut_ptr() as isize);
            let e = b[off(6, 11)];
            with(h, |_, x: &mut Ex| (x.combo, x.edit) = (k, e));
            if e != 0 { common::SetWindowSubclass(e, typing as *const () as usize, 0, h); }
            fit(h, k);
        }
        5 => if combo != 0 {
            let r = area(h);
            SetWindowPos(combo, 0, 0, 0, r.w(), if style(combo) & 3 > 1 { area(combo).h() } else { r.h() }, 0x16);
            fit(h, combo);
        },
        7 => { SetFocus(combo); }
        0xA => { EnableWindow(combo, w as i32); }
        0x30 => { send(combo, m, w, l); fit(h, combo); }
        0x31 | 0xC | 0xD | 0xE => return send(combo, m, w, l),
        0x2C => {
            // `MEASUREITEMSTRUCT`: la riga tiene la figura e il testo.
            let t = sizing(h, |d| measure(d, &[b'A' as u16], 0, 0x20)).h();
            *(l as *mut u32).add(4) = (t + 4).max(20) as u32;
            return 1;
        }
        0x2B => {
            let d = &*(l as *const DrawItem);
            let Some((i, images, size)) = with(h, |s, x: &mut Ex| {
                let i = x.v.get(d.item as usize).copied().unwrap_or(Item { image: -1, sel: -1, indent: 0 });
                (i, if x.ex & 1 == 0 { x.images } else { 0 }, s.lists.get(x.images).map_or((0, 0), |l| (l.w, l.h)))
            }) else { return 0 };
            let (field, on) = (d.state & 0x1000 != 0, d.state & 1 != 0 && d.state & 0x1000 == 0);
            // Nel campo dove si scrive va solo la figura.
            let pic = if field && edit != 0 { with(h, |_, x: &mut Ex| x.field).unwrap_or(-1) } else if on || field { i.sel } else { i.image };
            look(d.dc, d.r, |j, o| j.pen().fill(o, &draw::Ink::Solid(if on { BLUE } else { PAPER })));
            let x = d.r.l + 4 + if field { 0 } else { i.indent * 10 };
            if images != 0 && pic >= 0 { common::ImageList_Draw(images, pic, d.dc, x, d.r.t + (d.r.h() - size.1) / 2, 1); }
            if !(field && edit != 0) && d.item as i32 >= 0 {
                let mut t = alloc::vec![0u16; send(combo, 0x149, d.item as usize, 0).max(0) as usize + 1];
                send(combo, 0x148, d.item as usize, t.as_mut_ptr() as isize);
                t.pop();
                color(d.dc, if on { PAPER } else if d.state & 4 != 0 { GREY } else { INK });
                write(d.dc, &t, Rect { l: x + if images != 0 { size.0 + 4 } else { 0 }, ..d.r }, 0x4_0824);
            }
            return 1;
        }
        // Gli avvisi del menu a tendina, a nome nostro.
        0x111 if l as usize == combo && combo != 0 => {
            let code = (w >> 16) as u32;
            match code {
                5 => { with(h, |_, x: &mut Ex| x.changed = true); }
                1 | 9 => {
                    let at = send(combo, 0x147, 0, 0) as usize;
                    with(h, |_, x: &mut Ex| if let Some(i) = x.v.get(at) { x.field = i.sel });
                    repaint(combo);
                }
                3 if edit != 0 => { notify(h, -804, &[]); }
                4 if edit != 0 => { ended(h, 1); }
                7 if edit != 0 && GetFocus() == edit => { ended(h, 4); }
                _ => {}
            }
            return tell(h, code);
        }
        // `CBEM_INSERTITEM`, `CBEM_SETITEM` (-1: il campo dove si scrive), `CBEM_GETITEM`.
        0x401 | 0x40B => {
            let p = &*(l as *const Entry);
            let mut t = if p.mask & 1 != 0 { given(p.text, m > 0x40A).unwrap_or_default() } else { Vec::new() };
            t.push(0);
            let mut i = Item { image: -1, sel: -1, indent: 0 };
            pics(&mut i, p);
            let at = with(h, |_, x: &mut Ex| { let at = (p.at as usize).min(x.v.len()); x.v.insert(at, i); at }).unwrap_or(0);
            let at = send(combo, 0x14A, at, t.as_ptr() as isize);
            if p.mask & 0x20 != 0 { send(combo, 0x151, at as usize, p.data); }
            return at;
        }
        0x405 | 0x40C => {
            let p = &*(l as *const Entry);
            let text = if p.mask & 1 != 0 { given(p.text, m == 0x40C) } else { None }.map(|mut t| { t.push(0); t });
            if p.at < 0 {
                let mut i = Item { sel: -2, ..Item::default() };
                pics(&mut i, p);
                with(h, |_, x: &mut Ex| if i.sel != -2 { x.field = i.sel });
                // Scritto dal programma: la persona non ha cambiato niente.
                if let Some(t) = text { send(combo, 0xC, 0, t.as_ptr() as isize); with(h, |_, x: &mut Ex| x.changed = false); }
                repaint(combo);
                return 1;
            }
            if with(h, |_, x: &mut Ex| x.v.get_mut(p.at as usize).map(|i| pics(i, p))).flatten().is_none() { return 0; }
            if let Some(t) = text {
                let (now, data) = (send(combo, 0x147, 0, 0), send(combo, 0x150, p.at as usize, 0));
                send(combo, 0x144, p.at as usize, 0);
                send(combo, 0x14A, p.at as usize, t.as_ptr() as isize);
                send(combo, 0x151, p.at as usize, data);
                if now == p.at { send(combo, 0x14E, now as usize, 0); }
            }
            if p.mask & 0x20 != 0 { send(combo, 0x151, p.at as usize, p.data); }
            repaint(combo);
            return 1;
        }
        0x404 | 0x40D => {
            let p = &mut *(l as *mut Entry);
            let Some(i) = with(h, |_, x: &mut Ex| if p.at < 0 { Some(Item { image: x.field, sel: x.field, indent: 0 }) } else { x.v.get(p.at as usize).copied() }).flatten() else { return 0 };
            if p.mask & 1 != 0 && p.text != 0 {
                let mut t = alloc::vec![0u16; if p.at < 0 { send(combo, 0xE, 0, 0) } else { send(combo, 0x149, p.at as usize, 0) }.max(0) as usize + 1];
                let n = t.len();
                send(combo, if p.at < 0 { 0xD } else { 0x148 }, if p.at < 0 { n } else { p.at as usize }, t.as_mut_ptr() as isize);
                t.pop();
                give(&t, p.text, p.cap.max(0) as usize, m == 0x40D);
            }
            (p.image, p.sel, p.indent) = (i.image, i.sel, i.indent);
            if p.mask & 0x20 != 0 && p.at >= 0 { p.data = send(combo, 0x150, p.at as usize, 0); }
            return 1;
        }
        0x402 => { let old = with(h, |_, x: &mut Ex| core::mem::replace(&mut x.images, l as usize)).unwrap_or(0); fit(h, combo); return old as isize }
        0x403 => return with(h, |_, x: &mut Ex| x.images).unwrap_or(0) as isize,
        0x406 => return combo as isize,
        0x407 => return edit as isize,
        0x408 | 0x40E => { let old = with(h, |_, x: &mut Ex| { let old = x.ex; x.ex = if w == 0 { l as usize } else { old & !w | l as usize & w }; old }).unwrap_or(0); fit(h, combo); return old as isize }
        0x409 => return with(h, |_, x: &mut Ex| x.ex).unwrap_or(0) as isize,
        0x40A => return with(h, |_, x: &mut Ex| x.changed).unwrap_or(false) as isize,
        0x144 => { with(h, |_, x: &mut Ex| if w < x.v.len() { x.v.remove(w); }); return send(combo, m, w, l) }
        0x14B => { with(h, |_, x: &mut Ex| x.v.clear()); return send(combo, m, w, l) }
        0x14E => {
            with(h, |_, x: &mut Ex| x.field = x.v.get(w).map_or(-1, |i| i.sel));
            return send(combo, m, w, l);
        }
        0x140..=0x164 => return send(combo, m, w, l),
        0xF | 0x318 => painting(h, w, |d, c| _ = look(d, c, |j, o| j.pen().fill(o, &draw::Ink::Solid(FACE)))),
        _ => return base(h, m, w, l),
    }
    0
}
