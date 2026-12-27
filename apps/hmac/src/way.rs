//! Le finestre di un programma del Mac parlano con lo schermo come quelle di Linux: siamo un programma Wayland (protocollo libero), e chi
//! risponde è il cuscinetto (`cushion/src/wayland.rs`), o su Linux uno schermo vero. Qui ci sono solo messaggi e memoria: di AppKit
//! non si sa niente. Quello che succede diventa un `Ev`, che `app.rs` prende con `next`.
use crate::*;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;

pub enum Ev { Size(usize, i32, i32, u32), Close(usize), Enter(usize), Leave(usize), Move(f64, f64), Button(u32, bool), Wheel(f64, f64), Key(u32, bool), Mods(u32), Focus(usize, bool), Done(usize), Menus, Chosen(usize) }
#[derive(Clone, Copy, PartialEq)] enum Kind { Registry, Buffer(usize), Seat, Pointer, Keyboard, Base, Xdg(usize), Top(usize), Popup(usize), Output, Device, Source, Offer, Sync, Menus, Quiet }
struct Buf { id: u32, at: *mut u32, n: usize, w: i32, h: i32, busy: bool }
/// Una superficie: finestra o menu.
struct Pane { top: u32, xdg: u32, role: u32, popup: bool, ready: bool, bufs: Vec<Buf>, size: (i32, i32) }
#[derive(Default)] struct Way {
    fd: i32, last: u32, ids: BTreeMap<u32, Kind>, globals: Vec<(u32, String, u32)>, input: Vec<u8>, fds: VecDeque<i32>, out: Vec<u8>, send: Vec<i32>, panes: BTreeMap<usize, Pane>, made: usize, events: VecDeque<Ev>,
    comp: u32, shm: u32, seat: u32, base: u32, deco: u32, shapes: u32, data: u32, menus: u32, pointer: u32, keyboard: u32, shape: u32, device: u32, serial: u32, enter: u32, over: usize, front: usize, cursor: u32, done: u32,
    pub screen: (i32, i32), pub mods: u32, pub keys: BTreeMap<u32, Vec<char>>, pub repeat: (i32, i32), clip: String, source: u32, offers: Vec<(u32, bool)>, offer: u32,
}
static mut WAY: Option<Way> = None;
unsafe fn way() -> &'static mut Way { (*&raw mut WAY).get_or_insert_with(Way::default) }

struct Msg(Vec<u8>);
impl Msg {
    fn new(id: u32, op: u32) -> Msg { let mut m = Msg(Vec::new()); m.0.extend([id, op].iter().flat_map(|v| v.to_ne_bytes())); m }
    fn u(mut self, v: u32) -> Msg { self.0.extend(v.to_ne_bytes()); self }
    fn s(mut self, v: &str) -> Msg { self = self.u(v.len() as u32 + 1); self.0.extend(v.bytes().chain([0])); while self.0.len() % 4 != 0 { self.0.push(0); } self }
}
struct Args<'a>(&'a [u8]);
impl Args<'_> {
    fn u(&mut self) -> u32 { let Some((a, r)) = self.0.split_at_checked(4) else { return 0 }; self.0 = r; u32::from_ne_bytes([a[0], a[1], a[2], a[3]]) }
    fn f(&mut self) -> f64 { self.u() as i32 as f64 / 256.0 }
    fn b(&mut self) -> &[u8] { let n = self.u() as usize; let (a, r) = self.0.split_at(n.next_multiple_of(4).min(self.0.len())); self.0 = r; &a[..n.min(a.len())] }
    fn s(&mut self) -> String { let b = self.b(); String::from_utf8_lossy(b.strip_suffix(b"\0").unwrap_or(b)).into_owned() }
}

impl Way {
    fn id(&mut self, k: Kind) -> u32 { self.last += 1; self.ids.insert(self.last, k); self.last }
    fn put(&mut self, m: Msg) { let mut b = m.0; let v = (b.len() as u32) << 16 | u32::from_ne_bytes([b[4], b[5], b[6], b[7]]); b[4..8].copy_from_slice(&v.to_ne_bytes()); self.out.extend(b); }
    fn say(&mut self, id: u32, op: u32, v: &[u32]) { if id != 0 { self.put(v.iter().fold(Msg::new(id, op), |m, &x| m.u(x))); } }
    unsafe fn flush(&mut self) {
        let mut at = 0;
        while at < self.out.len() {
            let iov = [self.out.as_ptr().add(at) as usize, self.out.len() - at];
            // I file viaggiano insieme ai primi byte.
            let mut ctl = [0u32; 32];
            let n = self.send.len().min(28);
            ctl[0] = 16 + n as u32 * 4; ctl[2] = 1; ctl[3] = 1;
            for i in 0..n { ctl[4 + i] = self.send[i] as u32; }
            let h: [usize; 7] = [0, 0, iov.as_ptr() as usize, 1, if n > 0 { ctl.as_ptr() as usize } else { 0 }, if n > 0 { 16 + n * 4 } else { 0 }, 0];
            let k = raw!(46, self.fd, h.as_ptr(), 0x4000);
            if k == -4 { continue; }
            if k <= 0 { say!("hmac: lo schermo si è chiuso\n"); sys::quit(1); }
            for f in self.send.drain(..n) { raw!(3, f); }
            at += k as usize;
        }
        self.out.clear();
    }
    /// Prende quello che è arrivato; `wait`: aspetta almeno qualcosa.
    unsafe fn read(&mut self, wait: bool) {
        self.flush();
        if wait { raw!(7, &mut [self.fd, 1] as *mut [i32; 2], 1, 5000); }
        loop {
            let mut b = [0u8; 8192];
            let (iov, mut ctl) = ([b.as_mut_ptr() as usize, b.len()], [0u32; 64]);
            let mut h: [usize; 7] = [0, 0, iov.as_ptr() as usize, 1, ctl.as_mut_ptr() as usize, 256, 0];
            let k = raw!(47, self.fd, h.as_mut_ptr(), 0x4000_0040);
            if k == 0 || k < 0 && k != -11 && k != -4 { say!("hmac: lo schermo si è chiuso\n"); sys::quit(1); }
            if k < 0 { break; }
            if h[5] >= 16 && ctl[2] == 1 && ctl[3] == 1 { for i in 0..(ctl[0] as usize - 16) / 4 { self.fds.push_back(ctl[4 + i] as i32); } }
            self.input.extend_from_slice(&b[..k as usize]);
        }
        let input = core::mem::take(&mut self.input);
        let mut r = &input[..];
        while r.len() >= 8 {
            let mut a = Args(r);
            let (id, v) = (a.u(), a.u());
            let n = (v >> 16) as usize;
            if n < 8 || n > r.len() { break; }
            self.event(id, v & 0xFFFF, Args(&r[8..n]));
            r = &r[n..];
        }
        self.input = r.to_vec();
        self.flush();
    }
    unsafe fn event(&mut self, id: u32, op: u32, mut a: Args<'_>) {
        if id == 1 { if op == 0 { let (o, c) = (a.u(), a.u()); say!("hmac: lo schermo rifiuta: oggetto {o}, codice {c}, {}\n", a.s()); sys::quit(1); } let gone = a.u(); self.ids.remove(&gone); return; }
        let Some(&k) = self.ids.get(&id) else { return };
        let pane = |s: &Way, top: u32| s.panes.iter().find(|p| p.1.top == top).map_or(0, |p| *p.0);
        match (k, op) {
            (Kind::Registry, 0) => { let g = (a.u(), a.s(), a.u()); self.globals.push(g); }
            (Kind::Sync, 0) => self.done = id,
            (Kind::Buffer(p), 0) => if let Some(b) = self.panes.get_mut(&p).and_then(|p| p.bufs.iter_mut().find(|b| b.id == id)) { b.busy = false; },
            (Kind::Base, 0) => { let n = a.u(); self.say(id, 3, &[n]); }
            (Kind::Output, 1) => if a.u() & 1 != 0 { self.screen = (a.u() as i32, a.u() as i32); },
            (Kind::Seat, 0) => { let c = a.u(); if c & 1 != 0 && self.pointer == 0 { self.pointer = self.id(Kind::Pointer); let p = self.pointer; self.say(id, 0, &[p]); if self.shapes != 0 { self.shape = self.id(Kind::Quiet); let (m, n) = (self.shapes, self.shape); self.say(m, 1, &[n, p]); } } if c & 2 != 0 && self.keyboard == 0 { self.keyboard = self.id(Kind::Keyboard); let k = self.keyboard; self.say(id, 1, &[k]); } }
            (Kind::Pointer, 0) => { self.serial = a.u(); self.enter = self.serial; let p = pane(self, a.u()); self.over = p; self.events.extend([Ev::Enter(p), Ev::Move(a.f(), a.f())]); let c = core::mem::take(&mut self.cursor); self.cursor(c); }
            (Kind::Pointer, 1) => { a.u(); let p = pane(self, a.u()); self.over = 0; self.events.push_back(Ev::Leave(p)); }
            (Kind::Pointer, 2) => { a.u(); let e = Ev::Move(a.f(), a.f()); if let Some(l @ Ev::Move(..)) = self.events.back_mut() { *l = e; } else { self.events.push_back(e); } }
            (Kind::Pointer, 3) => { self.serial = a.u(); a.u(); let e = Ev::Button(a.u(), a.u() != 0); self.events.push_back(e); }
            (Kind::Pointer, 4) => { a.u(); let (side, v) = (a.u() == 1, a.f()); self.events.push_back(if side { Ev::Wheel(-v, 0.0) } else { Ev::Wheel(0.0, -v) }); }
            (Kind::Keyboard, 0) => { let (_, n) = (a.u(), a.u() as usize); if let Some(f) = self.fds.pop_front() { let mut b = alloc::vec![0u8; n]; let k = raw!(17, f, b.as_mut_ptr(), n, 0); raw!(3, f); b.truncate(k.max(0) as usize); self.keys = keymap(&String::from_utf8_lossy(&b)); } }
            (Kind::Keyboard, 1 | 2) => { self.serial = a.u(); let p = pane(self, a.u()); self.front = if op == 1 { p } else { 0 }; self.events.push_back(Ev::Focus(p, op == 1)); }
            (Kind::Keyboard, 3) => { self.serial = a.u(); a.u(); let e = Ev::Key(a.u(), a.u() != 0); self.events.push_back(e); }
            (Kind::Keyboard, 4) => { a.u(); let v = [a.u(), a.u(), a.u()]; self.mods = v[0] | v[1] | v[2]; self.events.push_back(Ev::Mods(self.mods)); }
            (Kind::Keyboard, 5) => self.repeat = (a.u() as i32, a.u() as i32),
            // Una finestra appena chiusa può ancora ricevere la sua misura: allo schermo non si risponde più.
            (Kind::Xdg(p), 0) => { let n = a.u(); if let Some(p) = self.panes.get_mut(&p) { p.ready = true; self.say(id, 4, &[n]); } }
            // Gli stati: 1 ingrandita, 2 schermo intero, 3 la si sta allargando, 4 davanti.
            (Kind::Top(p), 0) => { let (w, h) = (a.u() as i32, a.u() as i32); let s = a.b().chunks_exact(4).fold(0, |o, c| o | 1 << c[0]); self.events.push_back(Ev::Size(p, w, h, s)); }
            (Kind::Top(p), 1) => self.events.push_back(Ev::Close(p)),
            // I menu del programma stanno nella barra della scrivania: si sta per aprirli, o la persona ha scelto una voce.
            (Kind::Menus, 0) => self.events.push_back(Ev::Menus),
            (Kind::Menus, 1) => { let n = a.u() as usize; self.events.push_back(Ev::Chosen(n)); }
            (Kind::Popup(p), 1) => self.events.push_back(Ev::Done(p)),
            (Kind::Device, 0) => { let n = a.u(); self.ids.insert(n, Kind::Offer); self.offers.push((n, false)); }
            (Kind::Offer, 0) => { let t = a.s(); if t.starts_with("text/plain") || t == "UTF8_STRING" { if let Some(o) = self.offers.iter_mut().find(|o| o.0 == id) { o.1 = true; } } }
            (Kind::Device, 5) => { let n = a.u(); for (o, _) in self.offers.iter().filter(|o| o.0 != n).copied().collect::<Vec<_>>() { self.say(o, 2, &[]); self.ids.remove(&o); } self.offers.retain(|o| o.0 == n); self.offer = self.offers.first().filter(|o| o.1).map_or(0, |o| o.0); }
            (Kind::Source, 1) => { a.s(); if let Some(f) = self.fds.pop_front() { let t = self.clip.as_bytes(); let mut i = 0; while i < t.len() { let k = raw!(1, f, t[i..].as_ptr(), t.len() - i); if k <= 0 { break; } i += k as usize; } raw!(3, f); } }
            (Kind::Source, 2) => { self.say(id, 1, &[]); if self.source == id { self.source = 0; } }
            _ => {}
        }
    }
    fn cursor(&mut self, c: u32) { if c == self.cursor { return; } self.cursor = c; let (s, e, p) = (self.shape, self.enter, self.pointer); if c == 0 { self.say(p, 0, &[e, 0, 0, 0]); } else { self.say(s, 1, &[e, c]); } }
    unsafe fn turn(&mut self) { self.done = 0; let c = self.id(Kind::Sync); self.say(1, 0, &[c]); while self.done != c { self.read(true); } }
}
/// I tasti che scrivono, dalla descrizione `xkb`: numero del tasto (quello di Linux) e che cosa dà nei suoi livelli.
fn keymap(t: &str) -> BTreeMap<u32, Vec<char>> {
    let mut codes: BTreeMap<&str, u32> = BTreeMap::new();
    let (a, b) = t.split_once("xkb_symbols").unwrap_or((t, ""));
    for p in a.split(';') { if let Some((n, c)) = p.rsplit_once('<').and_then(|p| p.1.split_once('>')) { if let Ok(c) = c.trim().trim_start_matches('=').trim().parse::<u32>() { codes.insert(n, c.saturating_sub(8)); } } }
    let sym = |s: &str| { let s = s.trim(); let mut c = s.chars(); match (c.next(), c.as_str()) { (Some(c), "") => c, (Some('U'), h) => u32::from_str_radix(h, 16).ok().and_then(char::from_u32).unwrap_or('\0'), _ => [("space", ' '), ("comma", ','), ("period", '.'), ("minus", '-'), ("slash", '/'), ("equal", '='), ("plus", '+'), ("asterisk", '*'), ("colon", ':'), ("semicolon", ';'), ("underscore", '_'), ("parenleft", '('), ("parenright", ')')].iter().find(|e| e.0 == s).map_or('\0', |e| e.1) } };
    b.split("key ").skip(1).filter_map(|k| { let (n, r) = k.trim_start().strip_prefix('<')?.split_once('>')?; let r = &r[..r.find("};").unwrap_or(r.len())]; let l = &r[r.rfind('[')? + 1..r.rfind(']')?]; Some((*codes.get(n)?, l.split(',').map(sym).collect())) }).collect()
}

/// Si collega a una presa del sistema, per nome.
pub unsafe fn dial(p: &str) -> i32 {
    let mut a = [0u8; 110];
    a[0] = 1;
    if p.len() > 107 { return -1; }
    a[2..2 + p.len()].copy_from_slice(p.as_bytes());
    let fd = raw!(41, 1, 0x80001, 0) as i32;
    if fd >= 0 && raw!(42, fd, a.as_ptr(), 110) < 0 { raw!(3, fd); return -1; }
    fd
}
/// Si presenta allo schermo; falso se non c'è.
pub unsafe fn start() -> bool {
    let w = way();
    if w.fd != 0 { return w.fd > 0; }
    w.fd = -1;
    let var = |k: &core::ffi::CStr| proc::var(k).filter(|v| !v.is_empty());
    let name = var(c"WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    let p = if name.starts_with('/') { name } else { [&*var(c"XDG_RUNTIME_DIR").unwrap_or_else(|| "/run/user/1000".into()), "/", &name].concat() };
    let fd = dial(&p);
    if fd < 0 { return false; }
    (w.fd, w.last, w.screen, w.repeat) = (fd, 1, (1280, 800), (25, 400));
    let r = w.id(Kind::Registry);
    w.say(1, 1, &[r]);
    w.turn();
    for (n, i, v) in core::mem::take(&mut w.globals) {
        let (k, top) = match &*i { "wl_compositor" => (Kind::Quiet, 4), "wl_shm" => (Kind::Quiet, 1), "wl_seat" => (Kind::Seat, 5), "wl_output" => (Kind::Output, 2), "xdg_wm_base" => (Kind::Base, 3), "zxdg_decoration_manager_v1" | "wp_cursor_shape_manager_v1" => (Kind::Quiet, 1), "wl_data_device_manager" => (Kind::Quiet, 3), "haiku_menu_v1" => (Kind::Menus, 1), _ => continue };
        let v = v.min(top);
        let id = w.id(k);
        w.put(Msg::new(r, 0).u(n).s(&i).u(v).u(id));
        *match &*i { "wl_compositor" => &mut w.comp, "wl_shm" => &mut w.shm, "wl_seat" => &mut w.seat, "xdg_wm_base" => &mut w.base, "zxdg_decoration_manager_v1" => &mut w.deco, "wp_cursor_shape_manager_v1" => &mut w.shapes, "wl_data_device_manager" => &mut w.data, "haiku_menu_v1" => &mut w.menus, _ => continue } = id;
    }
    w.turn();
    if w.data != 0 && w.seat != 0 { w.device = w.id(Kind::Device); let (m, d, s) = (w.data, w.device, w.seat); w.say(m, 1, &[d, s]); }
    w.turn();
    (*&raw mut runloop::EXTRA).push((fd, came));
    w.base != 0
}
extern "C" fn came() { unsafe { way().read(false); } }
/// Il prossimo fatto, se ce n'è uno.
pub unsafe fn next() -> Option<Ev> { way().events.pop_front() }
pub unsafe fn screen() -> (i32, i32) { way().screen }
pub unsafe fn mods() -> u32 { way().mods }
pub unsafe fn repeat() -> (i32, i32) { way().repeat }
/// Il carattere del tasto `k` nel livello `l` (1 con Maiusc, 2 con AltGr).
pub unsafe fn letter(k: u32, l: usize) -> char { way().keys.get(&k).and_then(|v| v.get(l).or(v.first())).copied().unwrap_or('\0') }
pub unsafe fn flush() { if way().fd > 0 { way().flush(); } }

/// Apre una finestra, o un menu attaccato a `up` coll'angolo in alto a sinistra in `at` (punti di `up`).
pub unsafe fn open(title: &str, w: i32, h: i32, up: Option<(usize, i32, i32)>) -> usize {
    let y = way();
    y.made += 1;
    let me = y.made;
    let (top, xdg) = (y.id(Kind::Quiet), y.id(Kind::Xdg(me)));
    let (comp, base) = (y.comp, y.base);
    y.say(comp, 0, &[top]);
    y.say(base, 2, &[xdg, top]);
    let above = up.and_then(|u| y.panes.get(&u.0).map(|p| (p.xdg, u.1, u.2)));
    // I numeri nuovi vanno detti nell'ordine in cui si danno.
    let spot = if above.is_some() { let p = y.id(Kind::Quiet); y.say(base, 1, &[p]); p } else { 0 };
    let role = y.id(if above.is_some() { Kind::Popup(me) } else { Kind::Top(me) });
    if let Some((px, x, yy)) = above {
        let p = spot;
        y.say(p, 1, &[w.max(1) as u32, h.max(1) as u32]);
        y.say(p, 2, &[x as u32, yy as u32, 1, 1]);
        // Dall'angolo in alto a sinistra verso il basso a destra; se esce dallo schermo scivola dentro.
        y.say(p, 3, &[5]); y.say(p, 4, &[8]); y.say(p, 5, &[3]);
        y.say(xdg, 2, &[role, px, p]);
        y.say(p, 0, &[]);
    } else {
        y.say(xdg, 1, &[role]);
        y.put(Msg::new(role, 2).s(title));
        y.put(Msg::new(role, 3).s("hmac"));
        if y.deco != 0 { let d = y.id(Kind::Quiet); let m = y.deco; y.say(m, 1, &[d, role]); y.say(d, 1, &[2]); }
    }
    y.say(top, 6, &[]);
    y.panes.insert(me, Pane { top, xdg, role, popup: above.is_some(), ready: false, bufs: Vec::new(), size: (0, 0) });
    while !y.panes[&me].ready { y.read(true); }
    me
}
pub unsafe fn close(p: usize) {
    let y = way();
    let Some(p) = y.panes.remove(&p) else { return };
    for b in p.bufs { y.say(b.id, 0, &[]); raw!(11, b.at, b.n); }
    y.say(p.role, 0, &[]); y.say(p.xdg, 0, &[]); y.say(p.top, 0, &[]);
    y.flush();
}
/// Mostra dei punti (ARGB, già moltiplicati), grandi `w` per `h`; `r` è la parte cambiata.
pub unsafe fn show(p: usize, w: i32, h: i32, px: &[u32], r: [i32; 4]) {
    let y = way();
    let Some(q) = y.panes.get(&p) else { return };
    let n = (w * h) as usize * 4;
    if px.len() * 4 < n || n == 0 { return; }
    let (top, xdg, popup, was) = (q.top, q.xdg, q.popup, q.size);
    let i = match q.bufs.iter().position(|b| !b.busy && (b.w, b.h) == (w, h)) { Some(i) => i, None => {
        // Quelli della misura vecchia non servono più.
        let (old, keep): (Vec<Buf>, Vec<Buf>) = y.panes.get_mut(&p).map(|q| core::mem::take(&mut q.bufs)).unwrap_or_default().into_iter().partition(|b| !b.busy);
        for b in old { y.say(b.id, 0, &[]); raw!(11, b.at, b.n); }
        let f = raw!(319, c"finestra".as_ptr(), 1) as i32;
        raw!(77, f, n);
        let at = raw!(9, 0, n, 3, 1, f, 0) as isize;
        if at < 0 { return; }
        let (pool, id) = (y.id(Kind::Quiet), y.id(Kind::Buffer(p)));
        let shm = y.shm;
        y.say(shm, 0, &[pool, n as u32]);
        y.send.push(f);
        y.say(pool, 0, &[id, 0, w as u32, h as u32, w as u32 * 4, 0]);
        y.say(pool, 1, &[]);
        let Some(q) = y.panes.get_mut(&p) else { return };
        q.bufs = keep;
        q.bufs.push(Buf { id, at: at as *mut u32, n, w, h, busy: false });
        q.bufs.len() - 1
    } };
    let Some(q) = y.panes.get_mut(&p) else { return };
    let b = &mut q.bufs[i];
    core::ptr::copy_nonoverlapping(px.as_ptr(), b.at, n / 4);
    b.busy = true;
    let id = b.id;
    q.size = (w, h);
    if was != (w, h) && !popup { y.say(xdg, 3, &[0, 0, w as u32, h as u32]); }
    y.say(top, 1, &[id, 0, 0]);
    let r = if was == (w, h) { r } else { [0, 0, w, h] };
    y.say(top, 9, &r.map(|v| v as u32));
    y.say(top, 6, &[]);
    y.flush();
}
unsafe fn top(p: usize, op: u32, v: &[u32]) { let y = way(); if let Some(r) = y.panes.get(&p).filter(|p| !p.popup).map(|p| p.role) { y.say(r, op, v); y.flush(); } }
pub unsafe fn title(p: usize, t: &str) { let y = way(); if let Some(r) = y.panes.get(&p).filter(|p| !p.popup).map(|p| p.role) { let e = (0..=t.len().min(200)).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0); y.put(Msg::new(r, 2).s(&t[..e])); y.flush(); } }
pub unsafe fn limits(p: usize, min: (i32, i32), max: (i32, i32)) { top(p, 8, &[min.0 as u32, min.1 as u32]); top(p, 7, &[max.0 as u32, max.1 as u32]); }
pub unsafe fn above(p: usize, up: usize) { let r = way().panes.get(&up).filter(|p| !p.popup).map_or(0, |p| p.role); top(p, 1, &[r]); }
pub unsafe fn zoom(p: usize, on: bool) { top(p, if on { 9 } else { 10 }, &[]); }
pub unsafe fn full(p: usize, on: bool) { if on { top(p, 11, &[0]) } else { top(p, 12, &[]) } }
pub unsafe fn small(p: usize) { top(p, 13, &[]); }
pub unsafe fn drag(p: usize) { let (s, n) = (way().seat, way().serial); top(p, 5, &[s, n]); }
/// La scrivania mostra lei i menu; ed eccoli, una riga per voce (`screen::Item::all` nel cuscinetto).
pub unsafe fn bar() -> bool { way().menus != 0 }
pub unsafe fn menus(t: &str) {
    let y = way();
    let (m, mut t) = (y.menus, t);
    // Un messaggio di Wayland non supera i 64 KB.
    loop {
        let e = (0..=t.len().min(30000)).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0);
        let (a, b) = t.split_at(e);
        y.put(Msg::new(m, 1).u(!b.is_empty() as u32).s(a));
        t = b;
        if b.is_empty() { break; }
    }
    y.flush();
}
/// La forma del puntatore, coi numeri di `wp_cursor_shape`; 0 lo nasconde.
pub unsafe fn cursor(c: u32) { way().cursor(c); }

/// Gli appunti di testo: che cosa ci mette il programma, e che cosa c'è.
pub unsafe fn copy(t: &str) { let y = way(); y.clip = t.into(); if y.device == 0 { return; } let s = y.id(Kind::Source); let (m, d, n) = (y.data, y.device, y.serial); y.say(m, 0, &[s]); for k in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] { y.put(Msg::new(s, 0).s(k)); } y.say(d, 1, &[s, n]); y.source = s; y.flush(); }
/// Il numero di quello che un altro programma ha copiato per ultimo; 0 se l'ultimo siamo noi.
pub unsafe fn offered() -> u32 { let y = way(); if y.source != 0 { 0 } else { y.offer } }
/// Il testo negli appunti: il nostro, se l'ultimo a copiare siamo stati noi.
pub unsafe fn paste() -> Option<String> {
    let y = way();
    if y.fd <= 0 || y.source != 0 { return Some(y.clip.clone()).filter(|c| !c.is_empty()); }
    if y.offer == 0 { return None; }
    let mut p = [0i32; 2];
    if raw!(293, p.as_mut_ptr(), 0x80000) < 0 { return None; }
    y.put(Msg::new(y.offer, 1).s("text/plain;charset=utf-8"));
    y.send.push(p[1]);
    y.flush();
    let mut v = Vec::new();
    // Chi risponde ha un secondo.
    while raw!(7, &mut [p[0], 1] as *mut [i32; 2], 1, 1000) > 0 { let mut b = [0u8; 4096]; let k = raw!(0, p[0], b.as_mut_ptr(), 4096); if k <= 0 { break; } v.extend_from_slice(&b[..k as usize]); }
    raw!(3, p[0]);
    Some(String::from_utf8_lossy(&v).into_owned())
}
