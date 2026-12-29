//! Quello che Windows disegna e fa da sé: cornici, barre, menu, comandi, dialoghi e mouse.
use super::*;
use res::*;
use user::*;
use gdi::{BLACK, BLUE, GREY, SILVER, WHITE};

pub(crate) const TITLE: u32 = 20;
pub(crate) const BAR: u32 = 16;
const T: i32 = TITLE as i32;
const B: i32 = BAR as i32;
const CAPTION: u32 = 0x00c0_0000;
const VSCROLL: u32 = 0x0020_0000;
const HSCROLL: u32 = 0x0010_0000;

#[derive(Default)]
pub(crate) struct Item { flags: u16, id: u16, text: Vec<u8>, sub: u16 }
pub(crate) type Menu = Vec<Item>;
pub(crate) struct Popup { pub hwnd: u16, menu: u16, at: (i32, i32) }
pub(crate) struct Modal { stub: u16, sp: u32, dialog: u16, owner: u16, end: Option<u16> }

/// L'area di disegno (x, y, larghezza, altezza) rispetto allo schermo per chi è di primo livello, se no al genitore.
pub(crate) fn client(w: &Window) -> [i32; 4] {
    let [mut x, mut y, mut cw, mut ch] = w.at;
    if w.parent != 0 { return [x, y, cw, ch]; }
    if w.style & CAPTION == CAPTION { y += T; ch -= T; }
    if w.style & (CAPTION | 0x0080_0000 | 0x0004_0000) != 0 { x += 1; y += 1; cw -= 2; ch -= 2; }
    if w.menu != 0 { y += T; ch -= T; }
    if w.style & VSCROLL != 0 { cw -= B; }
    if w.style & HSCROLL != 0 { ch -= B; }
    [x, y, cw.max(0), ch.max(0)]
}

fn bevel(s: &mut Surf, r: [i32; 4], down: bool) {
    let (light, dark) = if down { (BLACK, WHITE) } else { (WHITE, BLACK) };
    s.fill(r, SILVER);
    s.frame(r, dark);
    s.fill([r[0], r[1], r[2] - 1, r[1] + 1], light);
    s.fill([r[0], r[1], r[0] + 1, r[3] - 1], light);
}
/// Il testo di un comando senza i `&`.
fn plain(t: &[u8]) -> Vec<u8> { t.iter().copied().filter(|&c| c != b'&').take_while(|&c| c != b'\t').collect() }

/// Una barra di scorrimento: due frecce e il cursore.
fn scrollbar(s: &mut Surf, [l, t, r, b]: [i32; 4], vertical: bool, [min, max, pos]: [i32; 3]) {
    s.fill([l, t, r, b], GREY);
    let (from, len, side) = if vertical { (t, b - t, r - l) } else { (l, r - l, b - t) };
    let side = side.min(len / 2);
    let cell = |a: i32| if vertical { [l, a, r, a + side] } else { [a, t, a + side, b] };
    let thumb = from + side + (len - 3 * side).max(0) * (pos - min) / (max - min).max(1);
    for (at, c) in [(from, if vertical { b'^' } else { b'<' }), (from + len - side, if vertical { b'v' } else { b'>' }), (thumb, b' ')] {
        let cell = cell(at);
        bevel(s, cell, false);
        s.text((cell[0] + cell[2] - 8) / 2, (cell[1] + cell[3] - 16) / 2, &[c], BLACK, None);
    }
}
/// Che cosa si è toccato in una barra lunga `len`: i codici `SB_*`.
fn scroll_code(k: i32, len: i32, [min, max, pos]: [i32; 3]) -> u16 {
    let side = B.min(len / 2);
    let thumb = side + (len - 3 * side).max(0) * (pos - min) / (max - min).max(1);
    if k < side { 0 } else if k >= len - side { 1 } else if k < thumb { 2 } else { 3 }
}

fn inside([x, y, w, h]: [i32; 4], (px, py): (i32, i32)) -> bool { px >= x && py >= y && px < x + w && py < y + h }

impl Pc {
    pub(crate) fn visible(&self, h: u16) -> bool {
        self.win_ref(h).is_some_and(|w| w.shown && (w.parent == 0 || self.visible(w.parent)))
    }
    pub(crate) fn root(&self, mut h: u16) -> u16 {
        while let Some(p) = self.win_ref(h).map(|w| w.parent).filter(|&p| p != 0) { h = p; }
        h
    }
    /// Dove comincia sullo schermo l'area di disegno.
    pub(crate) fn origin(&self, h: u16) -> (i32, i32) {
        let Some(w) = self.win_ref(h) else { return (0, 0) };
        let [x, y, ..] = client(w);
        if w.parent == 0 { return (x, y); }
        let (px, py) = self.origin(w.parent);
        (px + x, py + y)
    }

    /// Lo schermo 640×480 con la sua tavolozza.
    pub(crate) fn screen(&mut self) {
        self.hw.vga.set_vesa(0x101, true);
        for (i, c) in gdi::palette().into_iter().enumerate() { self.hw.vga.dac[3 * i..3 * i + 3].copy_from_slice(&c); }
        self.win.dirty = true;
    }

    /// L'area di disegno di una finestra con sopra i suoi figli.
    fn picture(&self, h: u16) -> Surf {
        let Some(w) = self.win_ref(h) else { return Surf::default() };
        let mut s = w.surf.clone();
        for c in self.children(h) {
            let Some(child) = self.win_ref(c).filter(|c| c.shown) else { continue };
            let p = match child.kind() {
                Proc::Far(_) | Proc::Dialog(_) => self.picture(c),
                _ => self.draw_control(child),
            };
            s.put(&p, child.at[0], child.at[1]);
        }
        s
    }
    fn draw_control(&self, w: &Window) -> Surf {
        let [_, _, cw, ch] = w.at;
        let back = self.win_ref(w.parent).and_then(|p| p.surf.get(w.at[0].max(0), w.at[1].max(0))).unwrap_or(SILVER);
        let mut s = Surf::new(cw, ch, back);
        let (all, text, ink) = ([0, 0, s.w, s.h], plain(&w.title), if w.style & WS_DISABLED != 0 { GREY } else { BLACK });
        let (n, mid) = (text.len() as i32 * 8, (s.h - 16) / 2);
        match w.kind() {
            // Spunte e bottoni tondi, riquadri, bottoni.
            Proc::Button => match w.style & 15 {
                k @ (2 | 3 | 4 | 5 | 6 | 9) => {
                    let y = (s.h - 13) / 2;
                    s.fill([0, y, 13, y + 13], WHITE);
                    s.frame([0, y, 13, y + 13], ink);
                    if w.checked != 0 { if matches!(k, 4 | 9) { s.fill([4, y + 4, 9, y + 9], ink); } else {
                        s.line((3, y + 3), (9, y + 9), ink, 2);
                        s.line((9, y + 3), (3, y + 9), ink, 2);
                    } }
                    s.text(18, mid, &text, ink, None);
                }
                7 => { s.frame([0, 8, s.w, s.h], GREY); s.text(8, 0, &text, ink, Some(back)); }
                k => {
                    bevel(&mut s, all, false);
                    if k == 1 { s.frame(all, BLACK); s.frame([1, 1, all[2] - 1, all[3] - 1], BLACK); }
                    s.text((all[2] - n) / 2, mid, &text, ink, None);
                }
            },
            Proc::Static => match w.style & 31 {
                // Icone e riquadri pieni.
                3 => if let Some(Obj::Bitmap(i, _)) = self.obj(w.icon) { s.put(i, 0, 0) },
                4..=6 => s.fill(all, [BLACK, GREY, WHITE][(w.style & 31) as usize - 4]),
                7..=9 => s.frame(all, [BLACK, GREY, WHITE][(w.style & 31) as usize - 7]),
                k => {
                    // Il carattere di Windows è più stretto del nostro: se serve si stringe fino a 6 punti.
                    let wide = (s.w / (text.len().max(1) as i32)).clamp(6, 8);
                    let room = (s.w / wide).max(1) as usize;
                    for (row, line) in text.split(|&c| c == b'\n').flat_map(|l| l.chunks(room)).enumerate() {
                        let n = line.len() as i32 * wide;
                        let x = match k { 1 => (s.w - n) / 2, 2 => s.w - n, _ => 0 };
                        s.text_sized(x, row as i32 * 16, line, ink, None, (wide, 16));
                    }
                }
            },
            Proc::Scroll => scrollbar(&mut s, all, w.style & 1 != 0, w.scroll[0]),
            _ => {
                s.fill(all, WHITE);
                s.frame(all, BLACK);
                s.text(3, mid.max(0), &w.title, ink, None);
            }
        }
        s
    }

    /// Rifà lo schermo: fondo, finestre dalla più sotto, menu aperto.
    pub(crate) fn compose(&mut self) {
        self.win.dirty = false;
        let mut screen = Surf::new(640, 480, gdi::colour(0x0080_8000));
        for &h in &self.win.order {
            let Some(w) = self.win_ref(h).filter(|w| w.shown) else { continue };
            let [x, y, ww, wh] = w.at;
            let outer = [x, y, x + ww, y + wh];
            let c = client(w);
            screen.fill(outer, SILVER);
            if w.style & CAPTION != 0 { screen.frame(outer, BLACK); }
            if w.style & CAPTION == CAPTION {
                screen.fill([x + 1, y + 1, x + ww - 1, y + T], BLUE);
                let room = ((ww - 2 * T - 8) / 8).max(0) as usize;
                let title = &w.title[..w.title.len().min(room)];
                screen.text(x + (ww - title.len() as i32 * 8) / 2, y + 3, title, WHITE, None);
                bevel(&mut screen, [x + ww - T, y + 2, x + ww - 3, y + T - 1], false);
                screen.text(x + ww - T + 5, y + 3, b"x", BLACK, None);
            }
            if w.menu != 0 {
                screen.fill([c[0], c[1] - T, c[0] + ww - 2, c[1]], SILVER);
                let mut at = c[0];
                for item in self.win.menus.get(w.menu as usize - 1).into_iter().flatten() {
                    let text = plain(&item.text);
                    screen.text(at + 8, c[1] - T + 2, &text, if item.flags & 3 != 0 { GREY } else { BLACK }, None);
                    at += text.len() as i32 * 8 + 16;
                }
            }
            screen.put(&self.picture(h), c[0], c[1]);
            if w.style & VSCROLL != 0 { scrollbar(&mut screen, [c[0] + c[2], c[1], c[0] + c[2] + B, c[1] + c[3]], true, w.scroll[1]); }
            if w.style & HSCROLL != 0 { scrollbar(&mut screen, [c[0], c[1] + c[3], c[0] + c[2], c[1] + c[3] + B], false, w.scroll[0]); }
        }
        if let Some((r, items)) = self.popup() {
            bevel(&mut screen, [r[0], r[1], r[0] + r[2], r[1] + r[3]], false);
            for (k, item) in items.iter().enumerate() {
                let y = r[1] + 2 + k as i32 * 18;
                if item.flags & 0x800 != 0 { screen.fill([r[0] + 4, y + 8, r[0] + r[2] - 4, y + 9], GREY); continue; }
                let ink = if item.flags & 3 != 0 { GREY } else { BLACK };
                if item.flags & 8 != 0 { screen.text(r[0] + 6, y + 1, b"\xfb", ink, None); }
                screen.text(r[0] + 20, y + 1, &plain(&item.text), ink, None);
                if item.sub != 0 { screen.text(r[0] + r[2] - 14, y + 1, b">", ink, None); }
            }
        }
        if let Some(mem) = self.hw.vga.svga.mem.get_mut(..screen.px.len()) { mem.copy_from_slice(&screen.px); }
    }
    fn popup(&self) -> Option<([i32; 4], &Menu)> {
        let p = self.win.open.as_ref()?;
        let items = self.win.menus.get((p.menu as usize).checked_sub(1)?)?;
        let w = items.iter().map(|i| plain(&i.text).len()).max().unwrap_or(0) as i32 * 8 + 40;
        let h = items.len() as i32 * 18 + 4;
        Some(([p.at.0.min(640 - w).max(0), p.at.1.min(480 - h).max(0), w, h], items))
    }

    /// Il mouse, in punti dello schermo 640×480.
    pub(crate) fn win_pointer(&mut self, x: i32, y: i32, down: bool) {
        let moved = self.win.at != (x, y);
        let changed = self.win.down != down;
        (self.win.at, self.win.down) = ((x, y), down);
        let mouse = if changed { if down { 0x201 } else { 0x202 } } else if moved { 0x200 } else { return };
        let click = mouse == 0x201;
        if self.win.open.is_some() {
            if !click { return; }
            return self.pick((x, y));
        }
        // La finestra sotto il puntatore; con un dialogo modale le altre non sentono.
        let held = self.win_ref(self.win.capture).is_some();
        let top = self.win.order.iter().rev().copied().find(|&h| self.win_ref(h).is_some_and(|w| w.shown && inside(w.at, (x, y))));
        let mut h = if held { self.win.capture } else { let Some(t) = top else { return }; t };
        if !held {
            let Some(w) = self.win_ref(h) else { return };
            if w.style & WS_DISABLED != 0 { return; }
            let c = client(w);
            if !inside(c, (x, y)) { if click { self.frame_click(h, (x, y)); } return; }
            loop {
                let (ox, oy) = self.origin(h);
                let child = self.children(h).into_iter().rev().find(|&c| self.win_ref(c).is_some_and(|w| {
                    w.shown && w.style & WS_DISABLED == 0 && inside(w.at, (x - ox, y - oy)) && !(w.kind() == Proc::Static) && !(w.kind() == Proc::Button && w.style & 15 == 7)
                }));
                match child { Some(c) => h = c, None => break }
            }
        }
        let (ox, oy) = self.origin(h);
        let at = (x - ox, y - oy);
        let lp = at.0 as u16 as u32 | (at.1 as u32) << 16;
        let Some(w) = self.win_ref(h) else { return };
        match w.kind() {
            Proc::Far(_) | Proc::Dialog(_) => {
                if click { let root = self.root(h); self.raise(root); }
                // Un movimento non ancora letto si aggiorna invece di accodarsi.
                if mouse == 0x200 && self.win.queue.back().is_some_and(|m| m[0] == h as u32 && m[1] == 0x200) { self.win.queue.pop_back(); }
                self.win.queue.push_back([h as u32, mouse, down as u32, lp]);
            }
            _ => if click { self.press(h, at) },
        }
    }
    /// Porta sopra la finestra e, sopra di lei, quelle che possiede.
    fn raise(&mut self, h: u16) {
        let owned = |pc: &Pc, o: u16| pc.win_ref(o).is_some_and(|w| w.owner == h);
        let top: Vec<u16> = core::iter::once(h).chain(self.win.order.iter().copied().filter(|&o| owned(self, o))).collect();
        if !self.win.order.contains(&h) || self.win.order.ends_with(&top) { return; }
        self.win.order.retain(|o| !top.contains(o));
        self.win.order.extend(top);
        self.win.dirty = true;
    }
    /// Un clic fuori dall'area di disegno: chiusura, menu, barre.
    fn frame_click(&mut self, h: u16, (x, y): (i32, i32)) {
        self.raise(h);
        let Some(w) = self.win_ref(h) else { return };
        let (c, [wx, wy, ww, _]) = (client(w), w.at);
        let (menu, scroll, style) = (w.menu, w.scroll, w.style);
        if style & CAPTION == CAPTION && x >= wx + ww - T && y < wy + T {
            self.win.queue.push_back([h as u32, 0x10, 0, 0]);
        } else if menu != 0 && y >= c[1] - T && y < c[1] {
            let mut at = c[0];
            let Some(items) = self.win.menus.get(menu as usize - 1) else { return };
            for item in items {
                let next = at + plain(&item.text).len() as i32 * 8 + 16;
                if x >= at && x < next && item.flags & 3 == 0 {
                    let (sub, id) = (item.sub, item.id);
                    if sub != 0 { self.win.open = Some(Popup { hwnd: h, menu: sub, at: (at, c[1]) }); }
                    else { self.win.queue.push_back([h as u32, WM_COMMAND as u32, id as u32, 0]); }
                    break;
                }
                at = next;
            }
            self.win.dirty = true;
        } else {
            let bar = if style & VSCROLL != 0 && x >= c[0] + c[2] && y >= c[1] && y < c[1] + c[3] { Some((1, y - c[1], c[3])) }
                else if style & HSCROLL != 0 && y >= c[1] + c[3] && x >= c[0] && x < c[0] + c[2] { Some((0, x - c[0], c[2])) }
                else { None };
            if let Some((bar, k, len)) = bar {
                let code = scroll_code(k, len, scroll[bar]);
                self.win.queue.push_back([h as u32, 0x114 + bar as u32, code as u32, (scroll[bar][2] as u16 as u32)]);
            }
        }
    }
    /// Un clic con il menu aperto.
    fn pick(&mut self, at: (i32, i32)) {
        self.win.dirty = true;
        let Some((r, items)) = self.popup() else { self.win.open = None; return };
        let item = inside(r, at).then(|| items.get(((at.1 - r[1] - 2) / 18) as usize)).flatten()
            .filter(|i| i.flags & 0x803 == 0).map(|i| (i.id, i.sub));
        let Some(p) = self.win.open.take() else { return };
        match item {
            Some((_, sub)) if sub != 0 => self.win.open = Some(Popup { hwnd: p.hwnd, menu: sub, at: (r[0] + 16, at.1) }),
            Some((id, _)) => self.win.queue.push_back([p.hwnd as u32, WM_COMMAND as u32, id as u32, 0]),
            None => {}
        }
    }
    /// Un clic su un comando di serie.
    fn press(&mut self, h: u16, at: (i32, i32)) {
        let Some(w) = self.win_ref(h) else { return };
        let (parent, id, proc, style, [_, _, cw, ch]) = (w.parent, w.id, w.kind(), w.style, w.at);
        match proc {
            Proc::Button => {
                if matches!(style & 15, 3 | 6 | 9) {
                    if style & 15 == 9 {
                        for c in self.children(parent) {
                            if let Some(w) = self.window(c).filter(|w| w.kind() == Proc::Button && w.style & 15 == 9) { w.checked = 0; }
                        }
                    }
                    if let Some(w) = self.window(h) { w.checked = if style & 15 == 9 { 1 } else { w.checked ^ 1 }; }
                    self.win.dirty = true;
                }
                self.win.queue.push_back([parent as u32, WM_COMMAND as u32, id as u32, h as u32]);
            }
            Proc::Scroll => {
                let (vertical, s) = (style & 1 != 0, w.scroll[0]);
                let code = if vertical { scroll_code(at.1, ch, s) } else { scroll_code(at.0, cw, s) };
                self.win.queue.push_back([parent as u32, 0x114 + vertical as u32, code as u32, (s[2] as u16 as u32) | (h as u32) << 16]);
            }
            _ => self.win.focus = h,
        }
    }
    /// I messaggi a un comando di serie.
    pub(crate) fn control(&mut self, h: u16, m: u16, wp: u16, lp: u32) -> u32 {
        match m {
            0x0c => { let t = self.string(lp); self.set_text(h, t); 1 }
            0x0d => { let t = self.win_ref(h).map(|w| w.title.clone()).unwrap_or_default(); self.put_string(lp, &t, wp as usize) }
            0x0e => self.win_ref(h).map_or(0, |w| w.title.len() as u32),
            // BM_GETCHECK, BM_SETCHECK.
            0x400 => self.win_ref(h).map_or(0, |w| w.checked as u32),
            0x401 => { if let Some(w) = self.window(h) { w.checked = wp; } self.win.dirty = true; 0 }
            0x102 => {
                if let Some(w) = self.window(h).filter(|w| w.kind() == Proc::Edit) {
                    match wp as u8 { 8 => { w.title.pop(); } c if c >= 32 && w.title.len() < 80 => w.title.push(c), _ => {} }
                    self.win.dirty = true;
                }
                0
            }
            _ => 0,
        }
    }
    pub(crate) fn item(&self, dialog: u16, id: u16) -> u16 {
        self.children(dialog).into_iter().find(|&c| self.win_ref(c).is_some_and(|w| w.id == id)).unwrap_or(0)
    }
    pub(crate) fn invert(&mut self, dc: u16, r: [i32; 4]) {
        let Some(h) = self.dc(dc).map(|d| d.win) else { return };
        self.win.dirty = true;
        let Some(w) = self.window(h) else { return };
        for y in r[1].max(0)..r[3].min(w.surf.h) {
            for x in r[0].max(0)..r[2].min(w.surf.w) { let v = w.surf.px[(y * w.surf.w + x) as usize]; w.surf.dot(x, y, !v); }
        }
    }

    /// Un'icona come immagine (la trasparenza diventa il grigio dei dialoghi).
    pub(crate) fn load_icon(&mut self, name: u32) -> u16 {
        let Some(group) = self.resource(GROUP_ICON, name) else { return 0 };
        let count = group.get(4).copied().unwrap_or(0) as usize;
        // Si preferisce quella a 16 colori di 32 punti.
        let entry = (0..count).filter_map(|i| group.get(6 + i * 14..20 + i * 14)).max_by_key(|e| (e[0] == 32, e[2] == 16));
        let Some(data) = entry.and_then(|e| self.resource_id(ICON, u16::from_le_bytes([e[12], e[13]]))) else { return 0 };
        let width = data.get(4).copied().unwrap_or(32) as i32;
        let Some((mut s, _)) = Pc::dib(&data, None, Some(width)) else { return 0 };
        // La maschera a un bit sta in fondo.
        let stride = (width as usize).div_ceil(32) * 4;
        if let Some(mask) = data.len().checked_sub(stride * width as usize).and_then(|at| data.get(at..)) {
            for y in 0..s.h {
                for x in 0..s.w {
                    if mask[(s.h - 1 - y) as usize * stride + x as usize / 8] >> (7 - x % 8) & 1 != 0 { s.dot(x, y, SILVER); }
                }
            }
        }
        self.new_obj(Obj::Bitmap(s, false))
    }
    pub(crate) fn draw_icon(&mut self, dc: u16, x: i32, y: i32, icon: u16) {
        let Some(Obj::Bitmap(i, _)) = self.obj(icon) else { return };
        let i = i.clone();
        let Some(h) = self.dc(dc).map(|d| d.win) else { return };
        self.win.dirty = true;
        if let Some(w) = self.window(h) { w.surf.put(&i, x, y); }
    }

    // ---- Menu ----
    pub(crate) fn new_menu(&mut self) -> u16 {
        if self.win.menus.len() >= 1000 { return 0; }
        self.win.menus.push(Vec::new());
        self.win.menus.len() as u16
    }
    pub(crate) fn load_menu(&mut self, name: u32) -> u16 {
        let Some(data) = self.resource(MENU, name) else { return 0 };
        let mut at = 4;
        self.read_menu(&data, &mut at, 0)
    }
    fn read_menu(&mut self, data: &[u8], at: &mut usize, depth: u8) -> u16 {
        let menu = self.new_menu();
        while menu != 0 && depth < 6 {
            let Some(flags) = data.get(*at..*at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])) else { break };
            *at += 2;
            let mut item = Item { flags, ..Item::default() };
            if flags & 0x10 == 0 {
                item.id = data.get(*at..*at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                *at += 2;
            }
            item.text = data.get(*at..).unwrap_or_default().iter().copied().take_while(|&c| c != 0).collect();
            *at += item.text.len() + 1;
            if flags & 0x10 != 0 { item.sub = self.read_menu(data, at, depth + 1); }
            else if item.text.is_empty() && item.id == 0 { item.flags |= 0x800; }
            self.win.menus[menu as usize - 1].push(item);
            if flags & 0x80 != 0 { break; }
        }
        menu
    }
    /// La voce con quel numero (o posto, con `MF_BYPOSITION`), anche nei sottomenu.
    fn find_item(&mut self, menu: u16, id: u16, flags: u16, depth: u8) -> Option<&mut Item> {
        let i = (menu as usize).checked_sub(1)?;
        if flags & 0x400 != 0 { return self.win.menus.get_mut(i)?.get_mut(id as usize); }
        if let Some(k) = self.win.menus.get(i)?.iter().position(|x| x.sub == 0 && x.id == id) { return self.win.menus[i].get_mut(k); }
        if depth > 5 { return None; }
        let subs: Vec<u16> = self.win.menus[i].iter().map(|x| x.sub).filter(|&s| s != 0).collect();
        let sub = subs.into_iter().find(|&s| self.find_item(s, id, flags, depth + 1).is_some())?;
        self.find_item(sub, id, flags, depth + 1)
    }
    /// `CheckMenuItem` (maschera 8) ed `EnableMenuItem` (3): rende lo stato di prima.
    pub(crate) fn check_item(&mut self, menu: u16, id: u16, flags: u16, mask: u16) -> u16 {
        self.win.dirty = true;
        let Some(item) = self.find_item(menu, id, flags, 0) else { return 0xffff };
        let old = item.flags & mask;
        item.flags = item.flags & !mask | flags & mask;
        old
    }
    fn item_from(flags: u16, id: u16, text: Vec<u8>) -> Item {
        let popup = flags & 0x10 != 0;
        Item { flags: flags & !0x400, id: if popup { 0 } else { id }, sub: if popup { id } else { 0 }, text }
    }
    pub(crate) fn append_menu(&mut self, menu: u16, flags: u16, id: u16, text: Vec<u8>) -> bool {
        self.win.dirty = true;
        match self.win.menus.get_mut((menu as usize).wrapping_sub(1)) {
            Some(m) if m.len() < 100 => { m.push(Pc::item_from(flags, id, text)); true }
            _ => false,
        }
    }
    pub(crate) fn modify_menu(&mut self, menu: u16, at: u16, flags: u16, id: u16, text: Vec<u8>) -> bool {
        self.win.dirty = true;
        let Some(item) = self.find_item(menu, at, flags, 0) else { return false };
        *item = Pc::item_from(flags, id, text);
        true
    }

    /// `GetSubMenu`, `GetMenuItemCount`, `GetMenuItemID`, `GetMenuState`.
    pub(crate) fn menu_info(&mut self, n: u16, menu: u16, at: u16, flags: u16) -> u32 {
        if n == 250 { return self.find_item(menu, at, flags, 0).map_or(0xffff, |i| i.flags as u32); }
        let Some(m) = self.win.menus.get((menu as usize).wrapping_sub(1)) else { return 0xffff };
        match (n, m.get(at as usize)) {
            (263, _) => m.len() as u32,
            (159, Some(i)) => i.sub as u32,
            (264, Some(i)) if i.sub == 0 => i.id as u32,
            (159, None) => 0,
            _ => 0xffff,
        }
    }

    // ---- Dialoghi ----
    /// Crea un dialogo dal modello: rende la finestra e i passi (`WM_INITDIALOG`).
    pub(crate) fn create_dialog(&mut self, name: u32, owner: u16, proc: u32, param: u32) -> (u16, Vec<Step>) {
        let Some(data) = self.resource(DIALOG, name) else { return (0, Vec::new()) };
        self.dialog_from(&data, owner, proc, param)
    }
    pub(crate) fn dialog_from(&mut self, data: &[u8], owner: u16, proc: u32, param: u32) -> (u16, Vec<Step>) {
        let at = core::cell::Cell::new(0usize);
        let byte = || { let v = data.get(at.get()).copied().unwrap_or(0); at.set(at.get() + 1); v };
        let word = || byte() as u16 | (byte() as u16) << 8;
        let long = || word() as u32 | (word() as u32) << 16;
        // Una stringa, o `FF` e un numero.
        let text = |first: u8| { let mut s = Vec::new(); let mut c = first; while c != 0 && s.len() < 256 { s.push(c); c = byte(); } s };
        let name_or_number = || match byte() { 0xff => (word(), Vec::new()), c => (0, text(c)) };
        let style = long();
        let count = byte();
        let (x, y, cx, cy) = (word() as i16 as i32, word() as i16 as i32, word() as i32, word() as i32);
        let _menu = name_or_number();
        let _class = text(byte());
        let title = text(byte());
        if style & 0x40 != 0 { word(); text(byte()); }
        // Le unità dei dialoghi col carattere 8×16: due punti per unità.
        let child = style & WS_CHILD != 0;
        let (cw, ch) = ((cx * 2).clamp(8, 638), (cy * 2).clamp(8, 440));
        let extra = if style & 0x00c0_0000 == 0x00c0_0000 { T } else { 0 };
        let (ox, oy) = self.win_ref(owner).map_or((0, 0), |w| { let c = client(w); (c[0], c[1]) });
        let (px, py) = if style & 0x800 != 0 || child { (x * 2, y * 2) } else {
            ((ox + x * 2).clamp(0, 640 - cw - 2), (oy + y * 2).clamp(0, 480 - ch - extra - 2))
        };
        let outer = if child { [px, py, cw, ch] } else { [px, py, cw + 2, ch + extra + 2] };
        let far = (proc >> 16 != 0).then_some(((proc >> 16) as u16, proc as u16));
        let style_shown = if child || style & 0x00c0_0000 != 0 { style } else { style | 0x0080_0000 };
        let d = self.new_window(Proc::Dialog(far), outer, title, style_shown, if child { owner } else { 0 }, if child { 0 } else { owner }, 0);
        if d == 0 { return (0, Vec::new()); }
        if let Some(w) = self.window(d) { w.shown = true; }
        for _ in 0..count {
            let (x, y, cx, cy, id) = (word() as i16 as i32, word() as i16 as i32, word() as i32, word() as i32, word());
            let style = long();
            let class = match byte() {
                c @ 0x80.. => c,
                c => match &text(c).to_ascii_uppercase()[..] { b"BUTTON" => 0x80, b"EDIT" => 0x81, b"SCROLLBAR" => 0x84, _ => 0x82 },
            };
            let (number, label) = name_or_number();
            for _ in 0..byte() { byte(); }
            let proc = match class { 0x80 => Proc::Button, 0x81 => Proc::Edit, 0x84 => Proc::Scroll, _ => Proc::Static };
            let c = self.new_window(proc, [x * 2, y * 2, cx * 2, cy * 2], label, style, d, 0, id);
            if proc == Proc::Static && style & 31 == 3 && number != 0 {
                let icon = self.load_icon(number as u32);
                if let Some(w) = self.window(c) { (w.icon, w.at[2], w.at[3]) = (icon, 32, 32); }
            }
        }
        // Il nostro carattere è più largo di quello per cui il modello è disegnato: nessun comando resta tagliato.
        let bottom = self.children(d).iter().filter_map(|&c| self.win_ref(c)).map(|w| w.at[1] + w.at[3]).max().unwrap_or(0).min(440);
        let grow = bottom + 4 - ch;
        if let Some(w) = self.window(d).filter(|_| grow > 0) { w.at[3] += grow; }
        if grow > 0 { self.resize(d); }
        let first = self.children(d).into_iter().find(|&c| self.win_ref(c).is_some_and(|w| w.style & 0x0001_0000 != 0)).unwrap_or(d);
        let mut steps = self.hooked(d, 0x81, 0);
        steps.push(msg(d, WM_INITDIALOG, first, param));
        (d, steps)
    }
    pub(crate) fn end_dialog(&mut self, d: u16, result: u16) {
        if let Some(m) = self.win.modals.iter_mut().find(|m| m.dialog == d) { m.end = Some(result); }
        if let Some(w) = self.window(d) { w.shown = false; }
        self.win.dirty = true;
    }
    pub(crate) fn modal_entry(&self, stub: u16) -> Option<usize> {
        let sp = self.cpu.r[SP] & 0xffff;
        self.win.modals.iter().rposition(|m| m.stub == stub && m.sp == sp)
    }
    fn enable(&mut self, h: u16, on: bool) {
        if let Some(w) = self.window(h) { w.style = if on { w.style & !WS_DISABLED } else { w.style | WS_DISABLED }; }
    }
    /// Un giro di un dialogo modale: la funzione resta aperta finché non si chiude.
    pub(crate) fn modal(&mut self, i: usize) -> Out {
        let (d, owner, end) = { let m = &self.win.modals[i]; (m.dialog, m.owner, m.end) };
        if let Some(result) = end.or(self.win_ref(d).is_none().then_some(0)) {
            if self.win_ref(d).is_some() {
                let steps = self.destroy(d);
                return Out::Again(steps);
            }
            self.win.modals.remove(i);
            self.enable(owner, true);
            self.win.dirty = true;
            return Out::Ret(result as u32);
        }
        // Il messaggio di uscita resta per il giro principale.
        if self.win.quit.is_some() { self.win.modals[i].end = Some(0); return Out::Again(Vec::new()); }
        match self.next_message(true) {
            Some(m) => Out::Again(alloc::vec![Step::Msg(m)]),
            None => Out::Wait,
        }
    }
    pub(crate) fn open_modal(&mut self, d: u16, owner: u16, stub: u16) {
        self.enable(owner, false);
        self.win.focus = d;
        let sp = self.cpu.r[SP] & 0xffff;
        self.win.modals.push(Modal { stub, sp, dialog: d, owner, end: None });
    }
    pub(crate) fn dialog_box(&mut self, name: u32, owner: u16, proc: u32, param: u32, stub: u16) -> Out {
        if let Some(i) = self.modal_entry(stub) { return self.modal(i); }
        let (d, steps) = self.create_dialog(name, owner, proc, param);
        if d == 0 { return Out::Ret(0xffff); }
        self.open_modal(d, owner, stub);
        Out::Again(steps)
    }
    pub(crate) fn message_box(&mut self, owner: u16, text: &[u8], title: &[u8], kind: u16, stub: u16) -> Out {
        if let Some(i) = self.modal_entry(stub) { return self.modal(i); }
        let lines: Vec<&[u8]> = text.split(|&c| c == b'\n').flat_map(|l| if l.is_empty() { alloc::vec![l] } else { l.chunks(70).collect() }).collect();
        let buttons: &[(&str, u16)] = match kind & 7 {
            1 => &[("OK", 1), ("Annulla", 2)],
            2 => &[("Termina", 3), ("Riprova", 4), ("Ignora", 5)],
            3 => &[("Sì", 6), ("No", 7), ("Annulla", 2)],
            4 => &[("Sì", 6), ("No", 7)],
            5 => &[("Riprova", 4), ("Annulla", 2)],
            _ => &[("OK", 1)],
        };
        let row = buttons.len() as i32 * 88;
        let w = (lines.iter().map(|l| l.len()).max().unwrap_or(0).max(title.len()) as i32 * 8 + 48).max(row + 16).min(620);
        let h = lines.len() as i32 * 16 + 64;
        let d = self.new_window(Proc::Dialog(None), [(640 - w) / 2, (480 - h - T) / 2, w + 2, h + T + 2], title.to_vec(), 0x10c0_0000, 0, owner, 0);
        for (k, line) in lines.iter().enumerate() {
            self.new_window(Proc::Static, [16, 12 + k as i32 * 16, w - 24, 16], line.to_vec(), WS_VISIBLE, d, 0, 0xffff);
        }
        for (k, &(label, id)) in buttons.iter().enumerate() {
            // Il carattere è CP437: la `ì` è 0x8D.
            let label: Vec<u8> = label.chars().map(|c| if c == 'ì' { 0x8d } else { c as u8 }).collect();
            self.new_window(Proc::Button, [(w - row) / 2 + 4 + k as i32 * 88, h - 36, 80, 26], label, WS_VISIBLE | (k == 0) as u32, d, 0, id);
        }
        self.open_modal(d, owner, stub);
        Out::Again(Vec::new())
    }
}
