//! Chrome del browser: striscia delle schede, barra con indietro/avanti/ricarica, indirizzo con
//! indicatore di sicurezza, segnalibro. Progettato a 480×272 (unità `u` = 1) e scalato per
//! 1280×800 (`u` = 2) e 1920×1080 (`u` = 3). Disegnato con i token della bibbia grafica.

use alloc::string::String;
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use haiku_gui::render::Canvas;
use haiku_gui::vfont;
use haiku_gui::Tok::{self, T0, T1, T2, T3};
use web::browser::{Browser, Security};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChromeLayout {
    pub u: i32,
    pub tab_strip: Rect,
    pub tabs: Vec<(Rect, Rect)>,
    pub new_tab: Rect,
    pub toolbar: Rect,
    pub back: Rect,
    pub forward: Rect,
    pub reload: Rect,
    pub address: Rect,
    pub bookmark: Rect,
    pub content: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Back,
    Forward,
    Reload,
    Address,
    Bookmark,
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    /// Clic nell'area della pagina (coordinate relative al contenuto, px dello schermo).
    Content(i32, i32),
}

/// Unità di scala: 1 a 480×272, poi intera verso l'alto.
pub fn unit(w: i32, h: i32) -> i32 {
    (w / 480).min(h / 272).max(1)
}

pub fn layout(w: i32, h: i32, ntabs: usize) -> ChromeLayout {
    let u = unit(w, h);
    let strip_h = 16 * u;
    let bar_h = 22 * u;
    let pad = 2 * u;
    let btn = bar_h - 2 * pad;
    let new_tab = Rect::new(w - 18 * u, 1 * u, 16 * u, strip_h - 2 * u);
    let n = ntabs.max(1) as i32;
    let tab_w = ((w - 20 * u) / n).min(120 * u).max(24 * u);
    let tabs = (0..n)
        .map(|i| {
            let r = Rect::new(i * tab_w + u, u, tab_w - u, strip_h - u);
            let close = Rect::new(r.x + r.w - 12 * u, r.y + (r.h - 10 * u) / 2, 10 * u, 10 * u);
            (r, close)
        })
        .collect();
    let y = strip_h + pad;
    let back = Rect::new(pad, y, btn, btn);
    let forward = Rect::new(back.x + btn + pad, y, btn, btn);
    let reload = Rect::new(forward.x + btn + pad, y, btn, btn);
    let bookmark = Rect::new(w - pad - btn, y, btn, btn);
    let ax = reload.x + btn + 2 * pad;
    let address = Rect::new(ax, y, bookmark.x - pad - ax, btn);
    let top = strip_h + bar_h;
    ChromeLayout {
        u,
        tab_strip: Rect::new(0, 0, w, strip_h),
        tabs,
        new_tab,
        toolbar: Rect::new(0, strip_h, w, bar_h),
        back,
        forward,
        reload,
        address,
        bookmark,
        content: Rect::new(0, top, w, (h - top).max(0)),
    }
}

pub fn hit(l: &ChromeLayout, x: i32, y: i32) -> Option<Action> {
    if l.content.contains(x, y) {
        return Some(Action::Content(x - l.content.x, y - l.content.y));
    }
    for (i, (tab, close)) in l.tabs.iter().enumerate() {
        if close.contains(x, y) {
            return Some(Action::CloseTab(i));
        }
        if tab.contains(x, y) {
            return Some(Action::SelectTab(i));
        }
    }
    [
        (l.new_tab, Action::NewTab),
        (l.back, Action::Back),
        (l.forward, Action::Forward),
        (l.reload, Action::Reload),
        (l.address, Action::Address),
        (l.bookmark, Action::Bookmark),
    ]
    .into_iter()
    .find(|(r, _)| r.contains(x, y))
    .map(|(_, a)| a)
}

/// Tronca `s` con "…" perché stia in `max_w` px a `size` px per em.
pub fn fit(s: &str, size: i32, max_w: i32) -> String {
    if vfont::advance(size, s) <= max_w {
        return String::from(s);
    }
    let mut out = String::new();
    for ch in s.chars() {
        out.push(ch);
        let mut probe = out.clone();
        probe.push('…');
        if vfont::advance(size, &probe) > max_w {
            out.pop();
            break;
        }
    }
    out.push('…');
    out
}

fn tri<C: Canvas>(c: &mut C, r: Rect, left: bool, t: Tok) {
    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
    let k = r.w / 4;
    let pts = if left {
        [(cx + k, cy - k - 1), (cx + k, cy + k + 1), (cx - k, cy)]
    } else {
        [(cx - k, cy - k - 1), (cx - k, cy + k + 1), (cx + k, cy)]
    };
    c.poly(&pts, t);
}

/// Disegna il chrome. `editing` e `cursor_on` governano la barra in modifica.
pub fn draw<C: Canvas>(c: &mut C, l: &ChromeLayout, b: &Browser, editing: bool) {
    let u = l.u;
    let fs = 10 * u;
    c.fill(l.tab_strip, T0);
    for (i, (r, close)) in l.tabs.iter().enumerate() {
        let active = i == b.active;
        c.rect_rounded(*r, 3 * u, if active { T1 } else { T3 });
        let title = b.tabs.get(i).map(|t| t.title()).unwrap_or("");
        let label = fit(title, fs, r.w - 18 * u);
        c.vtext(r.x + 4 * u, r.y + (r.h - fs) / 2, fs, &label, T0);
        // × di chiusura.
        let k = close.w / 4;
        let (x0, y0, x1, y1) = (close.x + k, close.y + k, close.x + close.w - k, close.y + close.h - k);
        c.line(x0, y0, x1, y1, u, T0);
        c.line(x0, y1, x1, y0, u, T0);
    }
    // + nuova scheda.
    let nt = l.new_tab;
    c.fill(Rect::new(nt.x + nt.w / 2 - u / 2, nt.y + 3 * u, u.max(1), nt.h - 6 * u), T1);
    c.fill(Rect::new(nt.x + 3 * u, nt.y + nt.h / 2 - u / 2, nt.w - 6 * u, u.max(1)), T1);

    c.fill(l.toolbar, T1);
    c.fill(Rect::new(0, l.toolbar.y + l.toolbar.h - u, l.toolbar.w, u), T3);
    let tab = b.tab();
    tri(c, l.back, true, if tab.can_back() { T0 } else { T3 });
    tri(c, l.forward, false, if tab.can_forward() { T0 } else { T3 });
    // Ricarica: arco aperto con punta.
    let r = l.reload;
    let (cx, cy, rad) = (r.x + r.w / 2, r.y + r.h / 2, r.w / 3);
    let pts: [(i32, i32); 7] = [(rad, 0), (rad * 7 / 10, rad * 7 / 10), (0, rad), (-rad * 7 / 10, rad * 7 / 10), (-rad, 0), (-rad * 7 / 10, -rad * 7 / 10), (0, -rad)];
    for w in pts.windows(2) {
        c.line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, u, T0);
    }
    c.poly(&[(cx, cy - rad - 2 * u), (cx + 3 * u, cy - rad), (cx, cy - rad + 2 * u)], T0);

    // Barra degli indirizzi.
    let a = l.address;
    c.rect_rounded(a, 4 * u, T3);
    let sec = tab.current().map(|e| e.security).unwrap_or(Security::Internal);
    let mut tx = a.x + 4 * u;
    let ty = a.y + (a.h - fs) / 2;
    if !editing {
        match sec {
            Security::Secure => {
                // Lucchetto: arco e corpo.
                let (lx, ly) = (tx, a.y + a.h / 2 - 4 * u);
                c.fill(Rect::new(lx, ly + 3 * u, 7 * u, 5 * u), T0);
                c.fill(Rect::new(lx + u, ly, u, 3 * u), T0);
                c.fill(Rect::new(lx + 5 * u, ly, u, 3 * u), T0);
                c.fill(Rect::new(lx + u, ly - u, 5 * u, u), T0);
                tx += 10 * u;
            }
            s if s.warn() => {
                let label = s.label();
                let w = vfont::advance(fs, label);
                c.rect_rounded(Rect::new(tx - 2 * u, a.y + 2 * u, w + 4 * u, a.h - 4 * u), 3 * u, T2);
                c.vtext(tx, ty, fs, label, T1);
                tx += w + 6 * u;
            }
            _ => {}
        }
    }
    let text = if editing { tab.address.as_str() } else { display_url(&tab.address) };
    let max_w = a.x + a.w - tx - 4 * u;
    let shown = if editing {
        // In modifica si vede la coda del testo (dove c'è il cursore).
        let mut s: &str = text;
        while vfont::advance(fs, s) > max_w && !s.is_empty() {
            let mut it = s.char_indices();
            it.next();
            s = it.next().map_or("", |(i, _)| &s[i..]);
        }
        String::from(s)
    } else {
        fit(text, fs, max_w)
    };
    let w = c.vtext(tx, ty, fs, &shown, T0);
    if editing {
        c.fill(Rect::new(tx + w + u, a.y + 3 * u, u.max(1), a.h - 6 * u), T0);
    }
    // Segnalibro: stella piena se la pagina è tra i segnalibri.
    let r = l.bookmark;
    let (cx, cy, ro) = (r.x + r.w / 2, r.y + r.h / 2, r.w * 2 / 5);
    let ri = ro * 2 / 5;
    let star: [(i32, i32); 10] = [
        (0, -100), (22, -31), (95, -31), (36, 12), (59, 81), (0, 38), (-59, 81), (-36, 12), (-95, -31), (-22, -31),
    ];
    let pts: Vec<(i32, i32)> = star
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let k = if i % 2 == 0 { ro } else { ri * 100 / 38 };
            let k = if i % 2 == 0 { k } else { k.min(ro) };
            (cx + x * k / 100, cy + y * k / 100)
        })
        .collect();
    c.poly(&pts, if b.is_bookmarked() { T2 } else { T3 });
}

/// URL da mostrare: senza `https://` (il lucchetto lo dice già) e senza barra finale.
pub fn display_url(u: &str) -> &str {
    let s = u.strip_prefix("https://").unwrap_or(u);
    s.strip_suffix('/').filter(|x| !x.contains('/')).unwrap_or(s)
}
