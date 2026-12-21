//! Moviola Pro: le pagine in basso alla maniera di Resolve (Media, Montaggio, Colore, Audio,
//! Esporta), scure e fitte come Final Cut e Resolve. Il modello è sempre `suite::moviola`:
//! la trama resta magnetica e le tracce V1.., A1.. ne sono un'altra vista.
//!
//! - **Media**: raccoglitori, preferiti e scartati, parole chiave, metadati, proxy, visore
//!   sorgente con entrata e uscita.
//! - **Montaggio**: browser, visore sorgente e visore della linea del tempo (due monitor),
//!   ispettore con fotogrammi chiave, strumenti Selezione/Ritaglio/Slip/Slide/Lama, montaggio
//!   a tre e quattro punti, J K L, codice di tempo, marcatori, tracce con blocco/muto/solo.
//! - **Colore**: nodi in serie, ruote lift/gamma/gain, curva, qualificatore HSL, LUT 3D,
//!   strumenti di misura calcolati dal fotogramma.
//! - **Audio**: mixer a bus con livelli veri, EQ, compressore, riduzione rumore, loudness.
//! - **Esporta**: preimpostazioni e coda di esportazione con avanzamento.
use super::*;
use suite::moviola::{grade, mixer, pro as mp};

const BG0: u32 = 0x131315;
const BG1: u32 = 0x1B1B1E;
const BG2: u32 = 0x232327;
const BG3: u32 = 0x2D2D32;
const RED: u32 = 0xFF453A;
const VCLIP: u32 = 0x35589A;
const VOVER: u32 = 0x5A4AA0;
const ACLIP: u32 = 0x2C7A57;
const SND: u32 = 0x2D6E86;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    Media,
    #[default]
    Edit,
    Color,
    Audio,
    Deliver,
}
const PAGES: [(Page, &str, Sym); 5] = [(Page::Media, "Media", Sym::Folder), (Page::Edit, "Montaggio", Sym::Film), (Page::Color, "Colore", Sym::Circles), (Page::Audio, "Audio", Sym::Mixer), (Page::Deliver, "Esporta", Sym::Share)];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PTool {
    #[default]
    Select,
    Trim,
    Slip,
    Slide,
    Blade,
}
const PTOOLS: [(PTool, &str, &str); 5] = [(PTool::Select, "Selezione", "A"), (PTool::Trim, "Ritaglio", "T"), (PTool::Slip, "Slip", "Y"), (PTool::Slide, "Slide", "U"), (PTool::Blade, "Lama", "B")];

/// Monitor attivo: sorgente o linea del tempo.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mon {
    Source,
    #[default]
    Program,
}

/// Raccolta del catalogo dei media.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Bin {
    #[default]
    All,
    Fav,
    Rejected,
    Movies,
    Photos,
    Audio,
    Named(String),
    Keyword(String),
}

/// Valori che si trascinano.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Val {
    /// Parametro animabile della selezione, alla testina.
    Key(u8),
    Speed,
    Ramp,
    Ain,
    Aout,
    /// Ruota (0 lift, 1 gamma, 2 gain), canale 3 = generale.
    Master(u8),
    Sat,
    Q(u8),
    /// Bus (4 = master), campo: 0 volume, 1 pan, 2..=4 EQ, 5 compressore, 6 rumore.
    Bus(u8, u8),
    Duck,
}

#[derive(Clone, PartialEq, Debug)]
pub enum PHit {
    Page(Page),
    Tool(PTool),
    /// 0 vista a tracce, 1 aggancio, 2 selezione collegata, 3 proxy, 4 mascherino.
    Toggle(u8),
    Mon(Mon),
    SrcBar,
    /// Trasporto: -2 inizio, -1 fotogramma indietro, 0 riproduci, 1 avanti, 2 fine.
    Transport(Mon, i8),
    /// Entrata (false) o uscita (true) del monitor; `Clear` le toglie.
    Mark(Mon, bool),
    Clear(Mon),
    Edit(u8),
    Marker,
    Tc,
    Track(String, u8),
    Edge(usize, bool),
    Junction(usize),
    Val(Val, i32, i32),
    Key(u8),
    KeyNav(u8, bool),
    Angle(u8),
    Pool(usize),
    Fav(i8),
    Bin(Bin),
    NewBin,
    Assign(String),
    DropKw(String),
    KwField,
    Proxy(String),
    Node(usize),
    NodeAdd,
    NodeDel,
    NodeOff,
    NodeReset,
    Lut(String),
    CTab(u8),
    Scope(u8),
    Wheel(u8),
    Curve,
    BusFlag(u8, bool),
    Target(i8),
    Preset(usize),
    Range(bool),
    Enqueue,
    Start,
    JobDel(usize),
    Compound,
    Enter(usize),
    Exit,
    Browser(Tab),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PDrag {
    Val(Val, Rect, i32, i32, bool),
    Wheel(u8, Rect),
    Curve(usize, Rect),
    SrcScrub(Rect),
    /// Ritocco: 0 ripple fine, 1 ripple inizio, 2 roll, 3 slip, 4 slide; clip; x di partenza.
    Op(u8, usize, i32),
}

/// Un lavoro della coda di esportazione.
pub struct Job {
    pub name: String,
    pub label: String,
    pub doc: Project,
    pub ex: Option<alloc::boxed::Box<export::Exporter>>,
    /// 0 in coda, 1 in corso, 2 fatto, 3 errore.
    pub state: u8,
    pub msg: String,
    pub proxy: bool,
}

#[derive(Default)]
pub struct State {
    pub page: Page,
    pub tool: PTool,
    /// Vista a tracce invece della trama magnetica.
    pub tracks: bool,
    pub snap: bool,
    pub linked: bool,
    pub proxy: bool,
    pub mon: Mon,
    pub src: Option<String>,
    pub src_len: u32,
    pub src_head: u32,
    pub src_in: Option<u32>,
    pub src_out: Option<u32>,
    pub rec_in: Option<u32>,
    pub rec_out: Option<u32>,
    /// J K L: velocità di riproduzione (negativa all'indietro).
    pub shuttle: i32,
    pub bin: Bin,
    pub pool: Option<String>,
    pub node: usize,
    pub ctab: u8,
    pub scope: u8,
    pub matte: bool,
    pub preset: usize,
    pub io: bool,
    pub queue: Vec<Job>,
    pub running: bool,
    /// Sequenze aperte dentro altre: (nome, progetto che la contiene).
    pub stack: Vec<(String, Project)>,
    pub recent: Vec<((u32, u32, i32, i32), Bitmap)>,
    srcf: Option<((u64, u32, i32, i32), Bitmap)>,
    scopes: Option<((u32, u32, u8, i32, i32), Bitmap)>,
    pub mix: Option<(u32, mixer::Mix)>,
    wheel: Option<(i32, Bitmap)>,
    base: Option<Project>,
    pscroll: i32,
    tlh: i32,
}

impl State {
    /// Aggancio e selezione collegata accesi, come si aspetta chi monta.
    pub fn new() -> State {
        State { snap: true, linked: true, ..Default::default() }
    }
}

/// Tema scuro per le pagine Pro, dal tema della scrivania (accento e misure restano).
pub fn dark(th: &Theme) -> Theme {
    Theme {
        dark: true,
        window: rgb(BG1),
        sidebar: rgb(0x18181B),
        toolbar: rgb(0x19191C),
        text: rgb(0xE8E8EC),
        text2: rgb(0xA2A2AA),
        text3: rgb(0x6C6C74),
        sep: rgba(0xFFFFFF, 20),
        control: rgb(BG3),
        control_hi: rgb(0x3A3A40),
        field: rgb(0x111113),
        sel_soft: rgba(0xFFFFFF, 24),
        hover: rgba(0xFFFFFF, 16),
        ..*th
    }
}

/// Lo stesso contesto, col tema scuro.
pub fn with_dark<R>(cx: &mut Ctx, th: &Theme, f: impl FnOnce(&mut Ctx) -> R) -> R {
    let mut c = Ctx {
        fs: &mut *cx.fs,
        media: &mut *cx.media,
        th,
        cfg: &mut *cx.cfg,
        icons: &mut *cx.icons,
        thumbs: &mut *cx.thumbs,
        reqs: &mut *cx.reqs,
        now_ms: cx.now_ms,
        now_min: cx.now_min,
        screen: cx.screen,
        has_password: cx.has_password,
        time: cx.time,
    };
    f(&mut c)
}

fn hsh(s: &str) -> u64 {
    hash(s.as_bytes())
}

/// Bottone piccolo e piatto; ritorna la sua larghezza.
fn tbtn(p: &mut Painter, x: i32, y: i32, h: i32, s: &str, on: bool, th: &Theme) -> Rect {
    let w = p.text_w_ex(th.fs_small, s, Face::Ui, Weight::Medium) + 16;
    let r = Rect::new(x, y, w, h);
    p.rrect(r, 5, if on { th.accent } else { rgb(BG3) });
    p.text_center(r, th.fs_small, s, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
    r
}

/// Intestazione di un pannello.
fn head(p: &mut Painter, r: Rect, s: &str, th: &Theme) -> Rect {
    let h = th.fs_small + 12;
    p.fill(Rect::new(r.x, r.y, r.w, h), rgb(BG2));
    p.fill(Rect::new(r.x, r.y + h - 1, r.w, 1), rgba(0, 120));
    p.text_ex(r.x + 10, r.y + 6, th.fs_small, s, th.text2, Face::Ui, Weight::Bold);
    Rect::new(r.x, r.y + h, r.w, r.h - h)
}

/// Barretta orizzontale col valore al centro (pan, volume...): `v` 0..=1000.
fn bar(p: &mut Painter, r: Rect, v: i32, bipolar: bool, label: &str, th: &Theme) {
    p.rrect(r, 3, rgb(0x0E0E10));
    let v = v.clamp(0, 1000);
    let (a, b) = if bipolar { (500.min(v), 500.max(v)) } else { (0, v) };
    let f = Rect::new(r.x + r.w * a / 1000, r.y, r.w * (b - a) / 1000, r.h);
    if f.w > 0 {
        p.rrect(f, 3, fade(th.accent, 170));
    }
    if bipolar {
        let c = rgba(0xFFFFFF, 90);
        p.fill(Rect::new(r.x + r.w / 2, r.y, 1, 3), c);
        p.fill(Rect::new(r.x + r.w / 2, r.b() - 3, 1, 3), c);
    }
    p.text_center(r, th.fs_small * 9 / 10, label, rgb(0xFFFFFF), Weight::Medium);
}

fn tc(ms: u32) -> String {
    mp::tc(ms)
}

impl Moviola {
    /// Il progetto intero, anche quando si sta montando dentro una sequenza annidata.
    pub(super) fn root(&self) -> Project {
        let mut cur = self.doc.clone();
        for (name, parent) in self.ps.stack.iter().rev() {
            let mut p = parent.clone();
            let src = format!("seq:{name}");
            for c in p.clips.iter_mut().filter(|c| c.src == src) {
                c.to = c.from + cur.ms().max(1).saturating_sub(c.from).max(1);
            }
            cur.hist = Default::default();
            if let Some(s) = p.seqs.iter_mut().find(|s| s.0 == *name) {
                s.1 = cur;
            }
            cur = p;
        }
        cur
    }

    /// La selezione come elemento con chiavi: (è un over, indice).
    fn keyed(&self) -> Option<(bool, usize)> {
        match self.sel {
            Sel::Clip(i) => Some((false, i)),
            Sel::Over(i) => Some((true, i)),
            _ => None,
        }
    }
    /// Inizio sulla linea del tempo e chiavi della selezione.
    fn keys_of(&self) -> Option<(u32, &Vec<mp::Keyf>)> {
        let d = &self.doc;
        match self.keyed()? {
            (false, i) => Some((d.starts()[i], &d.clips[i].keys)),
            (true, i) => Some((d.abs(d.overs[i].anchor, d.overs[i].off), &d.overs[i].keys)),
        }
    }
    fn keys_mut(&mut self) -> Option<&mut Vec<mp::Keyf>> {
        match self.keyed()? {
            (false, i) => Some(&mut self.doc.clips[i].keys),
            (true, i) => Some(&mut self.doc.overs[i].keys),
        }
    }

    fn node_mut(&mut self) -> Option<&mut grade::Node> {
        let Sel::Clip(i) = self.sel else { return None };
        let c = &mut self.doc.clips[i];
        if c.grade.is_empty() {
            c.grade.push(grade::Node::default());
        }
        let k = self.ps.node.min(c.grade.len() - 1);
        Some(&mut c.grade[k])
    }
    fn node(&self) -> Option<&grade::Node> {
        let Sel::Clip(i) = self.sel else { return None };
        self.doc.clips[i].grade.get(self.ps.node)
    }

    /// Impostazioni Pro passate come `Hit::Set`: curva della chiave alla testina, qualificatore.
    pub(super) fn pset_str(&mut self, k: &str, v: &str) -> bool {
        match k {
            "curve" => {
                let Some((t0, _)) = self.keys_of() else { return false };
                let local = self.head.saturating_sub(t0);
                let c: u8 = v.parse().unwrap_or(0);
                let Some(keys) = self.keys_mut() else { return false };
                let Some(kf) = keys.iter_mut().rev().find(|k| k.t <= local) else { return false };
                kf.curve = c;
                true
            }
            "qual" => {
                let Some(n) = self.node_mut() else { return false };
                n.qual = None;
                true
            }
            _ => false,
        }
    }

    /// Valore attuale di un `Val`.
    fn pget(&self, v: Val) -> i32 {
        let d = &self.doc;
        let clip = match self.sel {
            Sel::Clip(i) => d.clips.get(i),
            _ => None,
        };
        match v {
            Val::Key(p) => self.keys_of().map_or(mp::PARAMS[p as usize].2, |(at, k)| mp::value(k, p, self.head.saturating_sub(at))),
            Val::Speed => clip.map_or(100, |c| c.speed as i32),
            Val::Ramp => clip.map_or(0, |c| c.ramp as i32),
            Val::Ain => clip.map_or(0, |c| c.ain as i32),
            Val::Aout => clip.map_or(0, |c| c.aout as i32),
            Val::Master(k) => self.node().map_or(0, |n| [n.lift, n.gamma, n.gain][k as usize][3] as i32),
            Val::Sat => self.node().map_or(0, |n| n.sat as i32),
            Val::Q(f) => self.node().and_then(|n| n.qual).map_or(0, |q| [q.hue as i32, q.width as i32, q.sat as i32, q.lo as i32, q.hi as i32, q.soft as i32, q.dhue as i32, q.dsat as i32, q.dexp as i32][f as usize]),
            Val::Bus(4, 0) => d.mixer.gain as i32,
            Val::Bus(b, f) => {
                let x = d.mixer.bus[b as usize];
                [x.gain as i32, x.pan as i32, x.eq[0] as i32, x.eq[1] as i32, x.eq[2] as i32, x.comp as i32, x.nr as i32][f as usize]
            }
            Val::Duck => d.duck as i32,
        }
    }
    /// Cambia un `Val` (senza istantanea d'annulla: la fa chi comincia il gesto).
    fn pset(&mut self, v: Val, x: i32) {
        let head = self.head;
        match v {
            Val::Key(p) => {
                let Some((at, keys)) = self.keys_of() else { return };
                let has = keys.iter().any(|k| k.p == p);
                let t = if has { head.saturating_sub(at) } else { 0 };
                let curve = keys.iter().rev().find(|k| k.p == p && k.t <= t).map_or(0, |k| k.curve);
                if let Some(k) = self.keys_mut() {
                    // senza chiavi il valore vale per tutta la clip; con le chiavi si anima
                    if has && !k.iter().any(|q| q.p == p && q.t == t) && !k.iter().any(|q| q.p == p) {
                        k.clear();
                    }
                    mp::set_key(k, mp::Keyf { p, t, v: x, curve });
                }
            }
            Val::Speed | Val::Ramp | Val::Ain | Val::Aout => {
                let k = match v {
                    Val::Speed => "speed",
                    Val::Ramp => "ramp",
                    Val::Ain => "ain",
                    _ => "aout",
                };
                self.set(k, &format!("{x}"));
            }
            Val::Master(k) => {
                if let Some(n) = self.node_mut() {
                    [&mut n.lift, &mut n.gamma, &mut n.gain][k as usize][3] = x as i16;
                }
            }
            Val::Sat => {
                if let Some(n) = self.node_mut() {
                    n.sat = x as i16;
                }
            }
            Val::Q(f) => {
                if let Some(n) = self.node_mut() {
                    let mut q = n.qual.unwrap_or_default();
                    match f {
                        0 => q.hue = x.rem_euclid(360) as u16,
                        1 => q.width = x.clamp(1, 180) as u16,
                        2 => q.sat = x as u8,
                        3 => q.lo = x as u8,
                        4 => q.hi = x as u8,
                        5 => q.soft = x as u8,
                        6 => q.dhue = x as i16,
                        7 => q.dsat = x as i16,
                        _ => q.dexp = x as i16,
                    }
                    n.qual = Some(q);
                }
            }
            Val::Bus(4, _) => self.doc.mixer.gain = x as i16,
            Val::Bus(b, f) => {
                let k = ["gain", "pan", "eq", "eq", "eq", "comp", "nr"][f as usize];
                let mut bus = self.doc.mixer.bus[b as usize];
                if (2..=4).contains(&f) {
                    bus.eq[f as usize - 2] = x as i8;
                } else {
                    _ = bus.set(k, &format!("{x}"));
                }
                self.doc.mixer.bus[b as usize] = bus;
            }
            Val::Duck => self.doc.duck = x as u16,
        }
        self.rev = self.rev.wrapping_add(1);
    }

    // ------------------------------------------------------------ disegno

    pub(super) fn draw_pro(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(BG0));
        let compact = r.w < 760 || r.h < 420;
        let bh = if compact { 26 } else { 34 };
        let body = Rect::new(r.x, r.y, r.w, r.h - bh);
        match self.ps.page {
            Page::Media => self.page_media(cx, p, body),
            Page::Edit => self.page_edit(cx, p, body),
            Page::Color => self.page_color(cx, p, body),
            Page::Audio => self.page_audio(cx, p, body),
            Page::Deliver => self.page_deliver(cx, p, body),
        }
        // barra delle pagine
        let pb = Rect::new(r.x, body.b(), r.w, bh);
        p.fill(pb, rgb(0x0F0F11));
        p.fill(Rect::new(pb.x, pb.y, pb.w, 1), rgba(0xFFFFFF, 16));
        let n = PAGES.len() as i32;
        let bw = if compact { (r.w / n).min(70) } else { 116 };
        let x0 = pb.x + (pb.w - n * bw) / 2;
        for (k, &(pg, l, s)) in PAGES.iter().enumerate() {
            let br = Rect::new(x0 + k as i32 * bw, pb.y + 3, bw, bh - 6);
            let on = self.ps.page == pg;
            if on {
                p.rrect(br.inset_xy(4, 0), 6, rgba(0xFFFFFF, 22));
            }
            let col = if on { th.accent } else { th.text2 };
            let ic = (bh - 14).min(16);
            if compact {
                draw_sym(p, cx.icons, s, br.centered(ic, ic), col);
            } else {
                let tw = p.text_w_ex(th.fs_small, l, Face::Ui, Weight::Medium);
                let x = br.x + (br.w - tw - ic - 6) / 2;
                draw_sym(p, cx.icons, s, Rect::new(x, br.cy() - ic / 2, ic, ic), col);
                p.text_ex(x + ic + 6, br.y + (br.h - th.fs_small * 5 / 4) / 2, th.fs_small, l, if on { th.text } else { th.text2 }, Face::Ui, Weight::Medium);
            }
            self.hits.push((br, Hit::P(PHit::Page(pg))));
        }
        if !compact && !self.ps.stack.is_empty() {
            let s = format!("‹ {}", self.ps.stack.last().map_or("", |s| s.1.name.as_str()));
            let b = tbtn(p, pb.x + 10, pb.y + 6, bh - 12, &s, false, &th);
            self.hits.push((b, Hit::P(PHit::Exit)));
        }
        if !compact {
            let s = format!("{} · {}", if self.doc.name.is_empty() { "Senza titolo" } else { &self.doc.name }, tc(self.doc.ms()));
            let w = p.text_w(th.fs_small, &s);
            p.text(pb.r() - w - 14, pb.y + (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &s, th.text3);
        }
    }

    /// Barra degli strumenti Pro nella barra del titolo.
    pub(super) fn pro_toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = dark(cx.th);
        let b = (th.title_h * 7 / 10).max(18);
        let cy = r.y + (r.h - b) / 2;
        let back = Rect::new(r.x + 8, cy, b + 4, b);
        draw_sym(p, cx.icons, Sym::Back, back.centered(12, 12), th.text);
        self.hits.push((back, Hit::Back));
        let name = if self.doc.name.is_empty() { "Senza titolo" } else { &self.doc.name };
        p.text_ex(back.r() + 8, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, name, th.text, Face::Ui, Weight::Bold);
        let eb = Rect::new(r.r() - b - 10, cy, b, b);
        ui::icon_button(p, cx.icons, eb, Sym::Share, false, &th);
        self.hits.push((eb, Hit::P(PHit::Page(Page::Deliver))));
        self.mode_switch(p, Rect::new(eb.x - 160, cy, 148, b), &th);
    }

    /// «Semplice | Pro».
    pub(super) fn mode_switch(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        ui::segmented_text(p, r, &["Semplice", "Pro"], self.pro as usize, th);
        self.hits.push((ui::seg_rect(r, 2, 0), Hit::Mode(false)));
        self.hits.push((ui::seg_rect(r, 2, 1), Hit::Mode(true)));
    }

    // ------------------------------------------------------------ Montaggio

    fn page_edit(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = r.w < 760 || r.h < 380;
        let tiny = r.h < 220;
        let top_h = if tiny { r.h * 60 / 100 } else if compact { r.h * 50 / 100 } else { (r.h * 52 / 100).max(220) };
        let top = Rect::new(r.x, r.y, r.w, top_h);
        if compact {
            // un monitor solo, quello attivo, e la barra per scegliere
            self.monitor(cx, p, top, self.ps.mon, true);
        } else {
            let lw = (r.w * 22 / 100).clamp(220, 320);
            let iw = if r.w >= 1100 { (r.w * 20 / 100).clamp(220, 290) } else { 0 };
            self.side_browser(cx, p, Rect::new(top.x, top.y, lw, top_h));
            let mw = (top.w - lw - iw - 2) / 2;
            let sr = Rect::new(top.x + lw + 1, top.y, mw, top_h);
            // sopra una clip multicamera il visore sorgente mostra gli angoli
            match self.doc.at(self.head.min(self.doc.ms().saturating_sub(1))).filter(|&(i, _)| self.doc.clips[i].mc > 0 && self.ps.src.is_none()) {
                Some((i, l)) => self.angles(cx, p, sr, i, l),
                None => self.monitor(cx, p, sr, Mon::Source, false),
            }
            self.monitor(cx, p, Rect::new(top.x + lw + 2 + mw, top.y, top.w - lw - iw - 2 - mw, top_h), Mon::Program, false);
            if iw > 0 {
                self.inspector(cx, p, Rect::new(top.r() - iw, top.y, iw, top_h));
            }
        }
        let tb = Rect::new(r.x, top.b(), r.w, if tiny { 0 } else if compact { 26 } else { 32 });
        if !tiny {
            self.edit_bar(cx, p, tb, compact);
        }
        let tl = Rect::new(r.x, tb.b(), r.w, r.b() - tb.b());
        if self.ps.tracks || compact {
            self.draw_tracks(cx, p, tl);
        } else {
            self.draw_timeline(cx, p, tl);
            self.draw_markers(p, &th);
        }
    }

    /// Browser con le sue schede (icone) sopra.
    fn side_browser(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(BG1));
        let sr = Rect::new(r.x + 8, r.y + 6, r.w - 16, th.fs + 8);
        let cur = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
        ui::segmented(p, cx.icons, sr, &TABS.map(|t| t.2), cur, &th);
        for (k, t) in TABS.iter().enumerate() {
            self.hits.push((ui::seg_rect(sr, TABS.len(), k), Hit::P(PHit::Browser(t.0))));
        }
        self.draw_browser(cx, p, Rect::new(r.x, sr.b() + 6, r.w, r.b() - sr.b() - 6));
    }

    /// Immagine della sorgente nel visore (cache dell'ultimo fotogramma).
    fn src_picture(&mut self, cx: &mut Ctx, src: &str, ms: u32, w: i32, h: i32) -> Bitmap {
        let key = (hsh(src), ms / 40, w, h);
        if let Some((k, b)) = &self.ps.srcf {
            if *k == key {
                return b.clone();
            }
        }
        let b = render::source(&mut self.src(cx.fs), src, ms, w as u32, h as u32).map_or_else(|| Bitmap::new(w, h, 0xFF202024), |i| bmp(render::fit(&i, FULL, w as u32, h as u32)));
        self.ps.srcf = Some((key, b.clone()));
        b
    }

    /// Un monitor: titolo, immagine, barra con entrata/uscita, trasporto.
    fn monitor(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, mon: Mon, switch: bool) {
        let th = *cx.th;
        p.fill(r, rgb(BG0));
        let active = self.ps.mon == mon;
        // finestra bassissima: niente testata, la scelta del monitor va nel trasporto
        let tiny = r.h < 150;
        let hh = if tiny { 0 } else { th.fs_small + 12 };
        p.fill(Rect::new(r.x, r.y, r.w, hh), rgb(BG2));
        let (name, len, now, mi, mo) = match mon {
            Mon::Source => (self.ps.src.as_deref().map_or_else(|| String::from("Nessuna sorgente"), label), self.ps.src_len, self.ps.src_head, self.ps.src_in, self.ps.src_out),
            Mon::Program => (if self.ps.stack.is_empty() { String::from("Linea del tempo") } else { format!("Sequenza «{}»", self.doc.name) }, self.doc.ms(), if self.playing.is_none() { self.skim.unwrap_or(self.head) } else { self.head }, self.ps.rec_in, self.ps.rec_out),
        };
        if tiny {
        } else if switch {
            let sr = Rect::new(r.x + 6, r.y + 2, 190.min(r.w / 2), hh - 4);
            ui::segmented_text(p, sr, &["Sorgente", "Timeline"], (mon == Mon::Program) as usize, &th);
            self.hits.push((ui::seg_rect(sr, 2, 0), Hit::P(PHit::Mon(Mon::Source))));
            self.hits.push((ui::seg_rect(sr, 2, 1), Hit::P(PHit::Mon(Mon::Program))));
            p.text_fit(sr.r() + 8, r.y + 6, th.fs_small, &name, th.text2, r.r() - sr.r() - 14, Weight::Medium);
        } else {
            p.text_fit(r.x + 10, r.y + 6, th.fs_small, &name, if active { th.text } else { th.text2 }, r.w - 20, Weight::Bold);
            self.hits.push((Rect::new(r.x, r.y, r.w, hh), Hit::P(PHit::Mon(mon))));
        }
        if active && !tiny {
            p.fill(Rect::new(r.x, r.y + hh - 2, r.w, 2), th.accent);
        }
        let trh = if tiny { th.fs + 6 } else { th.fs + 12 };
        let barh = if tiny { 6 } else { 14 };
        let gap = if tiny { 2 } else { 6 };
        let area = Rect::new(r.x + 6, r.y + hh + gap, r.w - 12, r.h - hh - trh - barh - gap - 10);
        if area.h > 16 {
            let k = (area.w * 1024 / 16).min(area.h * 1024 / 9);
            let (w, h) = ((16 * k / 1024).max(16), (9 * k / 1024).max(9));
            let vr = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
            let d = p.dev(vr);
            let (dw, dh) = (d.w.min(640), d.h.min(360));
            match mon {
                Mon::Source => match self.ps.src.clone() {
                    Some(s) => {
                        let b = self.src_picture(cx, &s, now, dw, dh);
                        p.image(&b, vr, 0);
                    }
                    None => {
                        p.fill(vr, rgb(0x0A0A0B));
                        p.text_center(vr, th.fs_small, "Doppio clic su un filmato del browser", th.text3, Weight::Regular);
                    }
                },
                Mon::Program => {
                    if self.doc.clips.is_empty() {
                        p.fill(vr, rgb(0x0A0A0B));
                    } else {
                        let b = self.picture(cx, now.min(self.doc.ms().saturating_sub(1)), dw, dh);
                        p.image(b, vr, 0);
                    }
                    if mon == Mon::Program {
                        self.viewer = vr;
                    }
                }
            }
            if mon == Mon::Source {
                self.hits.push((vr, Hit::P(PHit::Mon(Mon::Source))));
            }
        }
        // barra del tempo con entrata e uscita
        let br = Rect::new(r.x + 10, r.b() - trh - barh - 4, r.w - 20, barh);
        p.rrect(br, 3, rgb(0x0E0E10));
        let x_of = |t: u32| br.x + (br.w as i64 * t as i64 / len.max(1) as i64) as i32;
        if mi.is_some() || mo.is_some() {
            let (a, b) = (x_of(mi.unwrap_or(0)), x_of(mo.unwrap_or(len)));
            p.fill(Rect::new(a, br.y, (b - a).max(2), br.h), fade(th.accent, 110));
            for (t, l) in [(mi, "I"), (mo, "O")] {
                if let Some(t) = t {
                    p.fill(Rect::new(x_of(t) - 1, br.y - 2, 2, br.h + 4), th.accent);
                    p.text(x_of(t) + 3, br.y, th.fs_small * 8 / 10, l, rgb(0xFFFFFF));
                }
            }
        }
        if mon == Mon::Program {
            for m in &self.doc.markers {
                p.fill(Rect::new(x_of(m.t) - 1, br.y, 3, br.h), rgb(mp::COLORS[m.color as usize].2));
            }
        }
        p.fill(Rect::new(x_of(now) - 1, br.y - 2, 2, br.h + 4), rgb(RED));
        self.hits.push((br.inset_xy(0, -3), if mon == Mon::Source { Hit::P(PHit::SrcBar) } else { Hit::Ruler }));
        // trasporto
        let ty = r.b() - trh - 2;
        let tcs = tc(now);
        let tw = if tiny && switch {
            let sr = Rect::new(r.x + 6, ty + 3, 120.min(r.w / 3), trh - 6);
            ui::segmented_text(p, sr, &["Sorg.", "Timeline"], (mon == Mon::Program) as usize, &th);
            self.hits.push((ui::seg_rect(sr, 2, 0), Hit::P(PHit::Mon(Mon::Source))));
            self.hits.push((ui::seg_rect(sr, 2, 1), Hit::P(PHit::Mon(Mon::Program))));
            sr.w + 16
        } else {
            p.text_ex(r.x + 10, ty + (trh - th.fs * 5 / 4) / 2, th.fs, &tcs, if active { th.text } else { th.text2 }, Face::Mono, Weight::Medium);
            p.text_w_ex(th.fs, &tcs, Face::Mono, Weight::Medium) + 20
        };
        let b = trh - 6;
        let mut x = r.cx() - (5 * (b + 4)) / 2;
        x = x.max(r.x + tw);
        let playing = self.playing.is_some() && self.ps.mon == mon;
        for (k, s) in [(-2i8, Sym::Prev), (-1, Sym::Back), (0, if playing { Sym::Pause } else { Sym::Play }), (1, Sym::Forward), (2, Sym::Next)] {
            let br = Rect::new(x, ty + 3, b, b);
            if br.r() > r.r() - 70 {
                break;
            }
            if br.contains(self.mouse.0, self.mouse.1) {
                p.rrect(br, 4, th.hover);
            }
            draw_sym(p, cx.icons, s, br.centered(b * 55 / 100, b * 55 / 100), th.text);
            self.hits.push((br, Hit::P(PHit::Transport(mon, k))));
            x += b + 4;
        }
        // entrata / uscita
        let mut x = r.r() - 10;
        for (out, l) in [(true, "O"), (false, "I")] {
            let br = Rect::new(x - b, ty + 3, b, b);
            let on = if out { mo.is_some() } else { mi.is_some() };
            p.rrect(br, 4, if on { fade(th.accent, 200) } else { rgb(BG3) });
            p.text_center(br, th.fs_small, l, rgb(0xFFFFFF), Weight::Bold);
            self.hits.push((br, Hit::P(PHit::Mark(mon, out))));
            x -= b + 4;
        }
        if let (Some(a), Some(b2)) = (mi, mo) {
            let s = format!("Durata {}", tc(b2.saturating_sub(a)));
            let w = p.text_w(th.fs_small, &s);
            if x - w - 8 > r.x + tw + 5 * (b + 4) {
                p.text(x - w - 6, ty + 7, th.fs_small, &s, th.text3);
            }
        }
    }

    /// Visore degli angoli della multicamera: tutti allo stesso istante, clic (o 1–9) per
    /// tagliare su quell'angolo alla testina.
    fn angles(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize, local: u32) {
        let th = *cx.th;
        p.fill(r, rgb(BG0));
        let hh = th.fs_small + 12;
        p.fill(Rect::new(r.x, r.y, r.w, hh), rgb(BG2));
        let c = self.doc.clips[i].clone();
        let Some((name, srcs)) = self.doc.multicams.get(c.mc as usize - 1).cloned() else { return };
        p.text_fit(r.x + 10, r.y + 6, th.fs_small, &format!("Multicamera «{name}» · angolo {}", c.angle + 1), th.text, r.w - 20, Weight::Bold);
        let n = srcs.len() as i32;
        let cols = if n <= 4 { 2 } else { 3 };
        let rows = (n + cols - 1) / cols;
        let area = Rect::new(r.x + 6, r.y + hh + 6, r.w - 12, r.h - hh - 12);
        let cw = area.w / cols;
        let ch = (area.h / rows.max(1)).min(cw * 9 / 16 + th.fs_small + 6);
        let ms = c.src_ms(local);
        for (k, s) in srcs.iter().enumerate() {
            let (cx_, cy_) = (k as i32 % cols, k as i32 / cols);
            let cell = Rect::new(area.x + cx_ * cw, area.y + cy_ * ch, cw - 4, ch - 4);
            let ih = (cell.h - th.fs_small - 6).min(cell.w * 9 / 16);
            let ir = Rect::new(cell.x + (cell.w - ih * 16 / 9) / 2, cell.y, ih * 16 / 9, ih);
            let d = p.dev(ir);
            let b = self.thumb(cx, s, ms, d.w.min(320), d.h.min(180));
            p.image(&b, ir, 3);
            let on = c.angle as usize == k;
            p.stroke(ir, 3, if on { 2 } else { 1 }, if on { rgb(RED) } else { rgba(0xFFFFFF, 30) });
            p.text_fit(ir.x, ir.b() + 3, th.fs_small, &format!("{} · {}", k + 1, label(s)), if on { th.text } else { th.text2 }, ir.w, Weight::Medium);
            self.hits.push((ir, Hit::P(PHit::Angle(k as u8))));
        }
    }

    /// Strumenti, montaggio dal sorgente, viste, marcatori, codice di tempo.
    fn edit_bar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, compact: bool) {
        let th = *cx.th;
        p.fill(r, rgb(BG2));
        p.fill(Rect::new(r.x, r.y, r.w, 1), rgba(0, 160));
        let h = r.h - 8;
        let mut x = r.x + 8;
        for &(t, l, k) in PTOOLS.iter() {
            let s = if compact { String::from(k) } else { format!("{l} {k}") };
            let b = tbtn(p, x, r.y + 4, h, &s, self.ps.tool == t, &th);
            self.hits.push((b, Hit::P(PHit::Tool(t))));
            x = b.r() + 3;
        }
        x += 10;
        let edits: [(&str, &str); 4] = [("Inserisci", "F9"), ("Sovrascrivi", "F10"), ("Sostituisci", "F11"), ("Accoda", "F12")];
        for (k, (l, f)) in edits.iter().enumerate() {
            if compact && k > 1 {
                break;
            }
            let s = if compact { String::from(&l[..3]) } else { format!("{l} {f}") };
            let b = tbtn(p, x, r.y + 4, h, &s, false, &th);
            self.hits.push((b, Hit::P(PHit::Edit(k as u8))));
            x = b.r() + 3;
        }
        if compact {
            return;
        }
        x += 10;
        for (k, l, on) in [(0u8, "Tracce", self.ps.tracks), (1, "Aggancio", self.ps.snap), (2, "Collegata", self.ps.linked)] {
            let b = tbtn(p, x, r.y + 4, h, l, on, &th);
            self.hits.push((b, Hit::P(PHit::Toggle(k))));
            x = b.r() + 3;
        }
        let b = tbtn(p, x + 10, r.y + 4, h, "◆ Marcatore M", false, &th);
        self.hits.push((b, Hit::P(PHit::Marker)));
        x = b.r();
        // codice di tempo: clic per scriverne uno e saltarci
        let tw = p.text_w_ex(th.fs, "00:00:00:00", Face::Mono, Weight::Medium) + 20;
        let tr = Rect::new(r.r() - tw - 8, r.y + 3, tw, r.h - 6);
        if tr.x > x + 10 {
            let on = self.focus == Some(50);
            p.rrect(tr, 5, rgb(0x0C0C0E));
            p.stroke(tr, 5, 1, if on { th.accent } else { rgba(0xFFFFFF, 30) });
            let s = if on { self.field.text.clone() } else { tc(self.head) };
            p.text_ex(tr.x + 10, tr.y + (tr.h - th.fs * 5 / 4) / 2, th.fs, &s, if on { th.accent } else { rgb(0xFFB340) }, Face::Mono, Weight::Medium);
            self.hits.push((tr, Hit::P(PHit::Tc)));
        }
    }

    /// Marcatori sopra la linea del tempo magnetica.
    fn draw_markers(&mut self, p: &mut Painter, th: &Theme) {
        let tl = self.tl;
        let old = p.clip_to(tl);
        for m in self.doc.markers.clone() {
            let x = self.tx(m.t);
            let c = rgb(mp::COLORS[m.color as usize].2);
            p.rrect(Rect::new(x - 4, tl.y + 1, 8, 9), 2, c);
            p.fill(Rect::new(x, tl.y, 1, tl.h), fade(c, 90));
            if !m.note.is_empty() {
                // etichetta su una pastiglia scura: resta leggibile sopra il righello
                let fs = th.fs_small * 9 / 10;
                let w = p.text_w(fs, &m.note) + 10;
                p.rrect(Rect::new(x + 6, tl.y, w, fs + 6), 4, rgba(0x101012, 230));
                p.text(x + 11, tl.y + 2, fs, &m.note, c);
            }
        }
        if let (Some(a), Some(b)) = (self.ps.rec_in, self.ps.rec_out) {
            p.fill(Rect::new(self.tx(a), tl.y, self.tx(b) - self.tx(a), tl.h), fade(th.accent, 26));
        }
        p.restore(old);
    }

    /// Linea del tempo a tracce: T, V2.., V1, A1, A2.., M, con le testate.
    fn draw_tracks(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(BG0));
        let hw = if r.w < 600 { 64 } else { 124 };
        let ruler = 20;
        let d = &self.doc;
        let vl = d.overs.iter().map(|o| o.lane + 1).max().unwrap_or(0).max(1);
        let al = d.sounds.iter().map(|o| o.lane + 1).max().unwrap_or(0).max(1);
        // righe: (nome, altezza naturale)
        let mut rows: Vec<(String, i32)> = vec![(String::from("T"), 20)];
        for l in (0..vl).rev() {
            rows.push((mp::vtrack(l), 30));
        }
        rows.push((String::from("V1"), 52));
        rows.push((String::from("A1"), 34));
        for l in 0..al {
            rows.push((mp::atrack(l), 28));
        }
        rows.push((String::from("M"), 22));
        let natural: i32 = rows.iter().map(|x| x.1 + 2).sum();
        let avail = r.h - ruler - 4;
        let k = (avail * 100 / natural.max(1)).clamp(45, 140);
        let body = Rect::new(r.x + hw, r.y, r.w - hw, r.h);
        // geometria condivisa con la linea magnetica (testina, trascinamenti dal browser)
        let total = self.doc.ms().max(1000);
        let fit = ((body.w - 40) as i64 * 1000 / total as i64).max(1) as i32;
        self.pps = if self.zoom == 0 { fit } else { self.zoom.max(fit) };
        let view_ms = ((body.w - 32) as i64 * 1000 / self.pps as i64) as u32;
        if self.playing.is_some() && (self.head < self.scroll || self.head > self.scroll + view_ms * 9 / 10) {
            self.scroll = self.head.saturating_sub(view_ms / 10);
        }
        self.scroll = self.scroll.min(self.doc.ms().saturating_sub(view_ms));
        self.x0 = body.x + 16 - (self.scroll as i64 * self.pps as i64 / 1000) as i32;
        self.tl = body;
        // righello in codice di tempo, marcatori, entrata/uscita
        p.fill(Rect::new(r.x, r.y, r.w, ruler), rgb(BG2));
        let old = p.clip_to(Rect::new(body.x, r.y, body.w, r.h));
        let step = [40u32, 200, 1000, 2000, 5000, 10_000, 30_000, 60_000].into_iter().find(|s| (*s as i64 * self.pps as i64 / 1000) >= 90).unwrap_or(60_000);
        let mut t = self.scroll / step * step;
        while self.tx(t) < body.r() {
            let x = self.tx(t);
            p.fill(Rect::new(x, r.y + ruler - 6, 1, 6), th.text3);
            p.text_ex(x + 3, r.y + 3, th.fs_small * 9 / 10, &tc(t), th.text2, Face::Mono, Weight::Regular);
            t += step;
        }
        if let (Some(a), Some(b)) = (self.ps.rec_in, self.ps.rec_out) {
            p.fill(Rect::new(self.tx(a), r.y, self.tx(b) - self.tx(a), r.h), fade(th.accent, 26));
        }
        for m in &self.doc.markers {
            let x = self.tx(m.t);
            p.rrect(Rect::new(x - 4, r.y + ruler - 10, 8, 9), 2, rgb(mp::COLORS[m.color as usize].2));
        }
        p.restore(old);
        self.hits.push((Rect::new(body.x, r.y, body.w, ruler), Hit::Ruler));
        // righe
        let mut y = r.y + ruler + 2;
        let mut lanes = [Rect::default(); 5];
        let mut geo: Vec<(String, Rect)> = Vec::new();
        for (name, h) in &rows {
            let h = (h * k / 100).max(12);
            let row = Rect::new(r.x, y, r.w, h);
            p.fill(Rect::new(body.x, y, body.w, h), if name == "V1" || name == "A1" { rgb(0x18181B) } else { rgb(0x151517) });
            // testata
            let hr = Rect::new(r.x, y, hw - 1, h);
            p.fill(hr, rgb(BG2));
            let f = self.doc.flags(name);
            let tname = match name.as_str() {
                "T" => "Titoli",
                "M" => "Musica",
                n => n,
            };
            let room = if hw > 80 && h >= 16 { hw - 14 - 3 * ((h - 6).min(18) + 3) } else { hw - 12 };
            p.text_fit(hr.x + 8, hr.y + (h - th.fs_small * 5 / 4) / 2, th.fs_small, tname, if f & mp::MUTE != 0 { th.text3 } else { th.text }, room, Weight::Bold);
            if hw > 80 && h >= 16 {
                let bs = (h - 6).min(18);
                let mut bx = hr.r() - 4;
                let video = name.starts_with('V') || name == "T";
                for (bit, l) in [(mp::SOLO, "S"), (mp::MUTE, "M"), (mp::LOCK, "L")] {
                    let br = Rect::new(bx - bs, hr.y + (h - bs) / 2, bs, bs);
                    let on = f & bit != 0;
                    let col = match bit {
                        mp::SOLO => 0xFFD60A,
                        mp::MUTE => 0xFF6961,
                        _ => 0x8E8E93,
                    };
                    p.rrect(br, 3, if on { rgb(col) } else { rgb(BG3) });
                    if bit == mp::LOCK {
                        draw_sym(p, cx.icons, Sym::Lock, br.inset(bs / 5), if on { rgb(0x111111) } else { th.text2 });
                    } else if bit == mp::MUTE && video {
                        draw_sym(p, cx.icons, if on { Sym::EyeSlash } else { Sym::Eye }, br.inset(bs / 6), if on { rgb(0x111111) } else { th.text2 });
                    } else {
                        p.text_center(br, th.fs_small * 8 / 10, l, if on { rgb(0x111111) } else { th.text2 }, Weight::Bold);
                    }
                    self.hits.push((br, Hit::P(PHit::Track(name.clone(), bit))));
                    bx -= bs + 3;
                }
            }
            if f & mp::LOCK != 0 {
                p.fill(Rect::new(body.x, y, body.w, h), rgba(0x000000, 90));
            }
            geo.push((name.clone(), Rect::new(body.x, y, body.w, h)));
            match name.as_str() {
                "T" => lanes[0] = row,
                "V2" => lanes[1] = row,
                "V1" => lanes[2] = row,
                "A2" => lanes[3] = row,
                "M" => lanes[4] = row,
                _ => {}
            }
            y += h + 2;
        }
        self.ps.tlh = y - r.y;
        self.lanes = lanes;
        self.hits.push((Rect::new(body.x, r.y + ruler, body.w, r.h - ruler), Hit::Lane));
        let old = p.clip_to(body);
        let row = |n: &str| geo.iter().find(|g| g.0 == n).map(|g| g.1);
        let s = self.doc.starts();
        let locked = |me: &Moviola, n: &str| me.doc.flags(n) & mp::LOCK != 0;
        // V1 e A1: la trama
        if let (Some(v1), Some(a1)) = (row("V1"), row("A1")) {
            for i in 0..self.doc.clips.len() {
                let c = self.doc.clips[i].clone();
                let (xa, xb) = (self.tx(s[i]), self.tx(s[i + 1]));
                if xb < body.x || xa > body.r() {
                    continue;
                }
                let cr = Rect::new(xa, v1.y + 1, (xb - xa - 1).max(2), v1.h - 2);
                let sel = self.sel == Sel::Clip(i);
                let gap = c.src == "gap";
                p.rrect(cr, 3, if gap { rgb(0x1E1E22) } else { rgb(VCLIP) });
                if !gap && cr.w > 20 {
                    // prima e ultima immagine, come in Premiere
                    let tw = (cr.h * 16 / 9).min(cr.w / 2);
                    let dd = p.dev(Rect::new(0, 0, tw, cr.h));
                    let b = self.thumb(cx, &c.src, c.src_ms(0), dd.w, dd.h);
                    p.image(&b, Rect::new(cr.x, cr.y, tw, cr.h), 3);
                    if cr.w > tw * 3 {
                        let b = self.thumb(cx, &c.src, c.src_ms(c.dur().saturating_sub(1)), dd.w, dd.h);
                        p.image(&b, Rect::new(cr.r() - tw, cr.y, tw, cr.h), 3);
                    }
                }
                let mut lab = label(&c.src);
                if c.mc > 0 {
                    lab = format!("{lab} · angolo {}", c.angle + 1);
                }
                if c.speed != 100 || c.ramp > 0 {
                    lab = format!("{lab} · {}%{}", c.speed, if c.ramp > 0 { format!("→{}%", c.ramp) } else { String::new() });
                }
                if cr.w > 30 {
                    chip(p, cr.x + 3 + if cr.w > (cr.h * 16 / 9) * 2 { cr.h * 16 / 9 } else { 0 }, cr.y + 3, &lab, cr.w - 6, &th);
                }
                if !c.grade.is_empty() || !c.look.is_neutral() {
                    p.circle(cr.r() - 7, cr.b() - 7, 3, rgb(0xFF9F0A));
                }
                if c.tr > 0 && i > 0 {
                    let tr = Rect::new(xa - 7, cr.y + cr.h / 2 - 7, 14, 14);
                    p.rrect(tr, 3, rgb(0xDADADF));
                    draw_sym(p, cx.icons, Sym::Bowtie, tr.inset(3), rgb(0x1C1C1E));
                    self.hits.push((tr, Hit::Cut(i)));
                }
                // fotogrammi chiave della selezione
                if sel {
                    for kf in &c.keys {
                        let kx = self.tx(s[i] + kf.t);
                        let kr = Rect::new(kx - 4, cr.b() - 10, 8, 8);
                        p.rrect(kr, 1, rgb(0xFFD60A));
                    }
                }
                p.stroke(cr, 3, if sel { 2 } else { 1 }, if sel { rgb(0xFFD60A) } else { rgba(0, 140) });
                if !locked(self, "V1") {
                    self.hits.push((cr, Hit::Clip(i)));
                    self.hits.push((Rect::new(cr.x - 2, cr.y, 7, cr.h), Hit::P(PHit::Edge(i, false))));
                    self.hits.push((Rect::new(cr.r() - 5, cr.y, 7, cr.h), Hit::P(PHit::Edge(i, true))));
                    if i > 0 && self.ps.tool == PTool::Trim {
                        self.hits.push((Rect::new(xa - 3, cr.y, 6, cr.h), Hit::P(PHit::Junction(i))));
                    }
                }
                // audio della clip, con tagli J e L
                let has = !c.mute && !c.is_photo() && !c.src.starts_with("gen:") && !c.src.starts_with("shot:") && !gap && c.speed > 0;
                if has {
                    let (ja, la) = (self.tx(s[i].saturating_sub(c.ain as u32)), self.tx(s[i + 1] + c.aout as u32));
                    let ar = Rect::new(ja, a1.y + 1, (la - ja - 1).max(2), a1.h - 2);
                    let (f0, t0) = (c.from.saturating_sub(c.ain as u32), c.to + c.aout as u32);
                    self.draw_wave(cx, p, ar, &c.src, f0, t0, c.vol, rgb(ACLIP), sel);
                    p.stroke(ar, 3, 1, rgba(0, 140));
                    if !locked(self, "A1") {
                        self.hits.push((ar, Hit::Clip(i)));
                    }
                }
            }
        }
        // video collegati per corsia
        for i in 0..self.doc.overs.len() {
            let o = self.doc.overs[i].clone();
            let Some(rr) = row(&mp::vtrack(o.lane)) else { continue };
            let a = self.doc.abs(o.anchor, o.off);
            let orr = Rect::new(self.tx(a), rr.y + 1, (self.tx(a + o.dur()) - self.tx(a)).max(4), rr.h - 2);
            p.rrect(orr, 3, rgb(VOVER));
            let tw = (orr.h * 16 / 9).min(orr.w);
            let dd = p.dev(Rect::new(0, 0, tw, orr.h));
            let b = self.thumb(cx, &o.src, o.from, dd.w, dd.h);
            p.image(&b, Rect::new(orr.x, orr.y, tw, orr.h), 3);
            chip(p, orr.x + tw + 3, orr.y + 3, &format!("{} · {}", label(&o.src), mv::MODES[o.mode as usize].1), orr.w - tw - 6, &th);
            let sel = self.sel == Sel::Over(i);
            p.stroke(orr, 3, if sel { 2 } else { 1 }, if sel { rgb(0xFFD60A) } else { rgba(0, 140) });
            // il filo che la collega alla trama
            p.fill(Rect::new(orr.x, orr.b(), 1, row("V1").map_or(0, |v| v.y) - orr.b()), fade(rgb(VOVER), 200));
            if !locked(self, &mp::vtrack(o.lane)) {
                self.hits.push((orr, Hit::Over(i)));
            }
        }
        if let Some(rt) = row("T") {
            for i in 0..self.doc.titles.len() {
                let t = self.doc.titles[i].clone();
                let a = self.doc.abs(t.anchor, t.off);
                let tr = Rect::new(self.tx(a), rt.y + 1, (self.tx(a + t.len) - self.tx(a)).max(4), rt.h - 2);
                p.rrect(tr, 3, rgb(PURPLE));
                p.text_fit(tr.x + 5, tr.y + (tr.h - th.fs_small * 5 / 4) / 2, th.fs_small, &self.doc.fill(&t.text), rgb(0xFFFFFF), tr.w - 8, Weight::Medium);
                if self.sel == Sel::Title(i) {
                    p.stroke(tr, 3, 2, rgb(0xFFD60A));
                }
                if !locked(self, "T") {
                    self.hits.push((tr, Hit::Title(i)));
                }
            }
        }
        for i in 0..self.doc.sounds.len() {
            let snd = self.doc.sounds[i].clone();
            let Some(rr) = row(&mp::atrack(snd.lane)) else { continue };
            let a = self.doc.abs(snd.anchor, snd.off);
            let sr = Rect::new(self.tx(a), rr.y + 1, (self.tx(a + snd.dur()) - self.tx(a)).max(10), rr.h - 2);
            self.draw_wave(cx, p, sr, &snd.src, snd.from, snd.to, snd.vol, rgb(SND), self.sel == Sel::Sound(i));
            p.text_fit(sr.x + 4, sr.y + 2, th.fs_small * 9 / 10, &label(&snd.src), rgb(0xFFFFFF), sr.w - 8, Weight::Medium);
            if !locked(self, &mp::atrack(snd.lane)) {
                self.hits.push((sr, Hit::Sound(i)));
            }
        }
        if let (Some(rm), false) = (row("M"), self.doc.music.is_empty()) {
            let mr = Rect::new(self.tx(0), rm.y + 1, self.tx(self.doc.ms()) - self.tx(0), rm.h - 2);
            p.rrect(mr, 3, rgb(0x1F6B4A));
            p.text_fit(mr.x + 6, mr.y + (mr.h - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("{} · {}%", label(&self.doc.music), self.doc.music_vol), rgb(0xFFFFFF), mr.w - 12, Weight::Medium);
            if self.sel == Sel::Music {
                p.stroke(mr, 3, 2, rgb(0xFFD60A));
            }
            if !locked(self, "M") {
                self.hits.push((mr, Hit::Music));
            }
        }
        // testina
        let hx = self.tx(self.head);
        p.fill(Rect::new(hx, r.y, 1, r.h), rgb(RED));
        p.rrect(Rect::new(hx - 5, r.y, 11, 9), 2, rgb(RED));
        p.restore(old);
        p.fill(Rect::new(body.x - 1, r.y, 1, r.h), rgba(0, 200));
    }

    /// Ispettore: trasformazione con fotogrammi chiave, velocità e rampa, audio J/L, angoli.
    fn inspector(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(BG1));
        p.fill(Rect::new(r.x, r.y, 1, r.h), rgba(0, 160));
        let r = head(p, r, "ISPETTORE", &th);
        let old = p.clip_to(r);
        let mut y = r.y + 8;
        let x = r.x + 10;
        let w = r.w - 20;
        let Some((is_over, i)) = self.keyed() else {
            let msg = match self.sel {
                Sel::Title(_) => "Titolo: modificalo nella vista Semplice o con doppio clic",
                Sel::Sound(_) | Sel::Music => "Suono: volume e bus nella pagina Audio",
                _ => "Seleziona una clip nella linea del tempo",
            };
            for (k, l) in ui::wrap(p, msg, th.fs_small, w).iter().enumerate() {
                p.text(x, y + k as i32 * (th.fs_small + 4), th.fs_small, l, th.text3);
            }
            p.restore(old);
            return;
        };
        let (src, dur) = if is_over { (self.doc.overs[i].src.clone(), self.doc.overs[i].dur()) } else { (self.doc.clips[i].src.clone(), self.doc.clips[i].dur()) };
        p.text_fit(x, y, th.fs, &label(&src), th.text, w, Weight::Bold);
        y += th.fs + 4;
        p.text_ex(x, y, th.fs_small, &format!("Durata {}", tc(dur)), th.text2, Face::Mono, Weight::Regular);
        y += th.fs_small + 10;
        let rh = th.fs_small + 10;
        let sec = |p: &mut Painter, y: &mut i32, s: &str| {
            p.text_ex(x, *y, th.fs_small * 9 / 10, s, th.text3, Face::Ui, Weight::Bold);
            *y += th.fs_small + 4;
        };
        sec(p, &mut y, "TRASFORMAZIONE");
        let at = self.keys_of().map_or(0, |k| k.0);
        let local = self.head.saturating_sub(at);
        let ranges = [(0, 100, "%"), (-1000, 1000, ""), (-1000, 1000, ""), (10, 400, "%"), (-180, 180, "°"), (0, 200, "%")];
        for p_ in 0..6u8 {
            if p_ == 5 && is_over {
                continue;
            }
            let (lo, hi, u) = ranges[p_ as usize];
            let v = self.pget(Val::Key(p_));
            let lw = w * 36 / 100;
            p.text_fit(x, y + 3, th.fs_small, mp::PARAMS[p_ as usize].1, th.text2, lw - 4, Weight::Regular);
            let br = Rect::new(x + lw, y, w - lw - 46, rh - 2);
            bar(p, br, (v - lo) * 1000 / (hi - lo), lo < 0, &format!("{v}{u}"), &th);
            self.hits.push((br, Hit::P(PHit::Val(Val::Key(p_), lo, hi))));
            // ◆ chiave alla testina; ‹ › chiave precedente e seguente
            let keys = self.keys_of().map(|k| k.1.clone()).unwrap_or_default();
            let here = keys.iter().any(|k| k.p == p_ && k.t == local);
            let any = keys.iter().any(|k| k.p == p_);
            let kr = Rect::new(br.r() + 16, y + 1, rh - 4, rh - 4);
            p.rrect(kr, 2, if here { rgb(0xFFD60A) } else if any { rgba(0xFFD60A, 90) } else { rgb(BG3) });
            p.text_center(kr, th.fs_small * 8 / 10, "◆", if here { rgb(0x111111) } else { th.text2 }, Weight::Bold);
            self.hits.push((kr, Hit::P(PHit::Key(p_))));
            for (dx, next, s) in [(4, false, "‹"), (kr.r() + 2, true, "›")] {
                let nr = Rect::new(if next { dx } else { br.r() + dx }, y + 1, 10, rh - 4);
                if any {
                    p.text_center(nr, th.fs_small, s, th.text2, Weight::Bold);
                    self.hits.push((nr, Hit::P(PHit::KeyNav(p_, next))));
                }
            }
            y += rh + 3;
        }
        // curva della chiave alla testina
        let cur = self.keys_of().and_then(|(_, k)| k.iter().rev().find(|k| k.t <= local).map(|k| k.curve));
        if let Some(c) = cur {
            let mut bx = x;
            for (k, (_, l)) in mp::CURVES.iter().enumerate() {
                let b = tbtn(p, bx, y, rh - 2, l, c as usize == k, &th);
                self.hits.push((b, Hit::Set("curve", format!("{k}"))));
                bx = b.r() + 3;
            }
            y += rh + 4;
        }
        if !is_over {
            y += 4;
            sec(p, &mut y, "VELOCITÀ E AUDIO");
            for (v, l, lo, hi, u) in [(Val::Speed, "Velocità", 10, 800, "%"), (Val::Ramp, "Rampa fino a", 0, 800, "%"), (Val::Ain, "Taglio J", 0, 3000, " ms"), (Val::Aout, "Taglio L", 0, 3000, " ms")] {
                let lw = w * 36 / 100;
                let val = self.pget(v);
                p.text_fit(x, y + 3, th.fs_small, l, th.text2, lw - 4, Weight::Regular);
                let br = Rect::new(x + lw, y, w - lw, rh - 2);
                let show = if v == Val::Ramp && val == 0 { String::from("costante") } else { format!("{val}{u}") };
                bar(p, br, (val - lo) * 1000 / (hi - lo), false, &show, &th);
                self.hits.push((br, Hit::P(PHit::Val(v, lo, hi))));
                y += rh + 3;
            }
            let c = self.doc.clips[i].clone();
            if c.mc > 0 {
                y += 4;
                sec(p, &mut y, "MULTICAMERA");
                let n = self.doc.multicams.get(c.mc as usize - 1).map_or(0, |m| m.1.len());
                let mut bx = x;
                for a in 0..n {
                    let b = tbtn(p, bx, y, rh, &format!("{}", a + 1), c.angle as usize == a, &th);
                    self.hits.push((b, Hit::P(PHit::Angle(a as u8))));
                    bx = b.r() + 3;
                }
                y += rh + 6;
            }
            if c.src.starts_with("seq:") {
                let b = tbtn(p, x, y, rh, "Apri la sequenza annidata", false, &th);
                self.hits.push((b, Hit::P(PHit::Enter(i))));
            }
        }
        p.restore(old);
    }

    // ------------------------------------------------------------ Media

    /// Tutti i media del catalogo: filmati, foto, audio, clip generate.
    fn pool(&mut self, fs: &Fs) -> Vec<Item> {
        let mut v = Vec::new();
        let (tab, lib, q) = (self.tab, self.lib, core::mem::take(&mut self.query.text));
        for (t, l) in [(Tab::Media, Lib::Movies), (Tab::Media, Lib::Photos), (Tab::Audio, Lib::Music), (Tab::Media, Lib::Generated)] {
            (self.tab, self.lib) = (t, l);
            v.extend(self.list(fs).into_iter().filter(|i| !i.src.contains(".proxy.")));
        }
        (self.tab, self.lib, self.query.text) = (tab, lib, q);
        let d = &self.doc;
        let keep = |it: &Item| {
            let a = d.asset(&it.src);
            match &self.ps.bin {
                Bin::All => a.is_none_or(|a| a.fav >= 0),
                Bin::Fav => a.is_some_and(|a| a.fav > 0),
                Bin::Rejected => a.is_some_and(|a| a.fav < 0),
                Bin::Movies => it.k == IK::Video,
                Bin::Photos => it.k == IK::Photo,
                Bin::Audio => it.k == IK::Audio,
                Bin::Named(b) => a.is_some_and(|a| a.bin == *b),
                Bin::Keyword(k) => a.is_some_and(|a| a.kw.contains(k)),
            }
        };
        v.retain(keep);
        v
    }

    /// Carica una sorgente nel visore sorgente, con i segni salvati nel catalogo.
    pub(super) fn load_source(&mut self, cx: &mut Ctx, src: &str) {
        let len = self.src(cx.fs).info_of(src).unwrap_or(0);
        let a = self.doc.asset(src).cloned().unwrap_or_default();
        self.ps.src = Some(src.into());
        self.ps.src_len = if len == 0 { 4000 } else { len };
        self.ps.src_head = a.inp;
        self.ps.src_in = (a.inp > 0).then_some(a.inp);
        self.ps.src_out = (a.out > 0).then_some(a.out);
        self.ps.mon = Mon::Source;
        self.ps.pool = Some(src.into());
    }

    fn page_media(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = r.w < 760;
        let sw = if compact { 0 } else { 200 };
        let vw = if compact { 0 } else { (r.w * 36 / 100).clamp(320, 520) };
        if sw > 0 {
            let sr = Rect::new(r.x, r.y, sw, r.h);
            p.fill(sr, rgb(0x18181B));
            let mut y = sr.y + 10;
            let row = |me: &mut Moviola, cx: &mut Ctx, p: &mut Painter, y: &mut i32, s: Sym, l: &str, b: Bin| {
                let rr = Rect::new(sr.x + 6, *y, sw - 12, th.row_h);
                ui::sidebar_item(p, cx.icons, rr, s, l, me.ps.bin == b, &th);
                me.hits.push((rr, Hit::P(PHit::Bin(b))));
                *y += th.row_h + 1;
            };
            ui::sidebar_header(p, sr.x + 12, y, "Libreria", &th);
            y += th.fs_small + 6;
            for (s, l, b) in [(Sym::Grid, "Tutti i media", Bin::All), (Sym::Star, "Preferiti", Bin::Fav), (Sym::Close, "Scartati", Bin::Rejected), (Sym::Film, "Filmati", Bin::Movies), (Sym::Photo, "Foto", Bin::Photos), (Sym::Music, "Audio", Bin::Audio)] {
                row(self, cx, p, &mut y, s, l, b);
            }
            y += 8;
            ui::sidebar_header(p, sr.x + 12, y, "Raccoglitori", &th);
            let nb = Rect::new(sr.r() - 26, y - 3, 18, 18);
            draw_sym(p, cx.icons, Sym::Plus, nb.inset(3), th.text2);
            self.hits.push((nb, Hit::P(PHit::NewBin)));
            y += th.fs_small + 6;
            for b in self.doc.bins.clone() {
                row(self, cx, p, &mut y, Sym::Folder, &b.clone(), Bin::Named(b));
            }
            y += 8;
            ui::sidebar_header(p, sr.x + 12, y, "Parole chiave", &th);
            y += th.fs_small + 6;
            for k in self.doc.keywords() {
                if y > sr.b() - th.row_h {
                    break;
                }
                row(self, cx, p, &mut y, Sym::Tag, &k.clone(), Bin::Keyword(k));
            }
            p.fill(Rect::new(sr.r(), sr.y, 1, sr.h), rgba(0, 160));
        }
        // elenco con i metadati
        let lr = Rect::new(r.x + sw + 1, r.y, r.w - sw - vw - 2, r.h);
        p.fill(lr, rgb(BG1));
        let items = self.pool(cx.fs);
        self.items = items.clone();
        let hh = th.fs_small + 12;
        p.fill(Rect::new(lr.x, lr.y, lr.w, hh), rgb(BG2));
        let cols: [(&str, i32); 5] = [("Nome", 0), ("Durata", 96), ("Tipo", 80), ("Parole chiave", 150), ("", 30)];
        let fixed: i32 = cols.iter().map(|c| c.1).sum();
        let tw = 72;
        let namew = (lr.w - fixed - tw - 16).max(60);
        let colx = |k: usize| lr.x + 8 + tw + 8 + if k == 0 { 0 } else { namew + cols[1..k].iter().map(|c| c.1).sum::<i32>() };
        let wide = lr.w > 520;
        for (k, (l, _)) in cols.iter().enumerate() {
            if k >= 3 && !wide {
                break;
            }
            p.text_ex(colx(k), lr.y + 6, th.fs_small * 9 / 10, l, th.text3, Face::Ui, Weight::Bold);
        }
        let rh = 44;
        let old = p.clip_to(Rect::new(lr.x, lr.y + hh, lr.w, lr.h - hh));
        for (i, it) in items.iter().enumerate() {
            let rr = Rect::new(lr.x, lr.y + hh + i as i32 * rh - self.ps.pscroll, lr.w, rh);
            if rr.y > lr.b() {
                break;
            }
            let on = self.ps.pool.as_deref() == Some(it.src.as_str());
            p.fill(rr, if on { fade(th.accent, 120) } else if i % 2 == 1 { rgb(0x1E1E21) } else { rgb(BG1) });
            let tr = Rect::new(rr.x + 8, rr.y + 4, tw, rh - 8);
            if matches!(it.k, IK::Audio) {
                p.rrect(tr, 3, rgb(0x2C5A46));
                draw_sym(p, cx.icons, Sym::Music, tr.centered(16, 16), rgb(0xFFFFFF));
            } else {
                let dd = p.dev(tr);
                let b = self.thumb(cx, &it.src, 0, dd.w, dd.h);
                p.image(&b, tr, 3);
            }
            let ty = rr.y + (rh - th.fs_small * 5 / 4) / 2;
            p.text_fit(colx(0), ty, th.fs_small, &it.label, th.text, namew - 8, Weight::Medium);
            let dur_s = if it.ms > 0 { tc(it.ms) } else { String::from("—") };
            p.text_ex(colx(1), ty, th.fs_small, &dur_s, th.text2, Face::Mono, Weight::Regular);
            if wide {
                let kind = match it.k {
                    IK::Video => "Filmato",
                    IK::Photo => "Foto",
                    IK::Audio => "Audio",
                    _ => "Generata",
                };
                p.text(colx(2), ty, th.fs_small, kind, th.text2);
                let a = self.doc.asset(&it.src).cloned().unwrap_or_default();
                p.text_fit(colx(3), ty, th.fs_small, &a.kw.join(", "), rgb(0x64D2FF), 144, Weight::Regular);
                let star = match a.fav {
                    1 => "★",
                    -1 => "×",
                    _ => "",
                };
                p.text(colx(4), ty, th.fs_small, star, if a.fav > 0 { rgb(0xFFD60A) } else { rgb(RED) });
                if self.names.contains_key(&export::proxy_name(&it.src)) {
                    p.text(colx(4) + 14, ty, th.fs_small * 8 / 10, "P", rgb(0x30D158));
                }
            }
            self.hits.push((rr, Hit::P(PHit::Pool(i))));
        }
        p.restore(old);
        if items.is_empty() {
            p.text_center(Rect::new(lr.x, lr.y + hh, lr.w, 60), th.fs_small, "Nessun media in questa raccolta", th.text3, Weight::Regular);
        }
        if vw == 0 {
            return;
        }
        // visore sorgente e scheda dei metadati
        let vr = Rect::new(r.r() - vw, r.y, vw, r.h);
        p.fill(Rect::new(vr.x - 1, vr.y, 1, vr.h), rgba(0, 160));
        let mh = (vw * 9 / 16 + 110).min(r.h * 62 / 100);
        self.monitor(cx, p, Rect::new(vr.x, vr.y, vr.w, mh), Mon::Source, false);
        let ir = head(p, Rect::new(vr.x, vr.y + mh, vr.w, vr.h - mh), "METADATI", &th);
        p.fill(ir, rgb(BG1));
        let Some(src) = self.ps.pool.clone() else {
            p.text(ir.x + 10, ir.y + 10, th.fs_small, "Scegli un media dall'elenco", th.text3);
            return;
        };
        let a = self.doc.asset(&src).cloned().unwrap_or_default();
        let (x, w) = (ir.x + 10, ir.w - 20);
        let mut y = ir.y + 8;
        p.text_fit(x, y, th.fs, &label(&src), th.text, w, Weight::Bold);
        y += th.fs + 8;
        let rh = th.fs_small + 10;
        // preferito / scartato
        let mut bx = x;
        for (v, l) in [(1i8, "★ Preferito"), (0, "Nessuna"), (-1, "× Scartato")] {
            let b = tbtn(p, bx, y, rh, l, a.fav == v, &th);
            self.hits.push((b, Hit::P(PHit::Fav(v))));
            bx = b.r() + 4;
        }
        y += rh + 8;
        p.text(x, y + 3, th.fs_small, "Raccoglitore", th.text2);
        let mut bx = x + 96;
        for b in self.doc.bins.clone() {
            let bb = tbtn(p, bx, y, rh, &b, a.bin == b, &th);
            if bb.r() > ir.r() - 8 {
                break;
            }
            self.hits.push((bb, Hit::P(PHit::Assign(b))));
            bx = bb.r() + 4;
        }
        y += rh + 8;
        p.text(x, y + 3, th.fs_small, "Parole chiave", th.text2);
        let mut bx = x + 96;
        for k in &a.kw {
            let bb = tbtn(p, bx, y, rh, &format!("{k} ×"), false, &th);
            if bb.r() > ir.r() - 80 {
                break;
            }
            self.hits.push((bb, Hit::P(PHit::DropKw(k.clone()))));
            bx = bb.r() + 4;
        }
        let fr = Rect::new(bx, y, (ir.r() - bx - 4).min(140), rh);
        if fr.w > 40 {
            let on = self.focus == Some(51);
            p.rrect(fr, 4, rgb(0x0E0E10));
            p.stroke(fr, 4, 1, if on { th.accent } else { rgba(0xFFFFFF, 30) });
            let s = if on { self.field.text.clone() } else { String::from("+ aggiungi") };
            p.text_fit(fr.x + 6, fr.y + 4, th.fs_small, &s, if on { th.text } else { th.text3 }, fr.w - 10, Weight::Regular);
            self.hits.push((fr, Hit::P(PHit::KwField)));
        }
        y += rh + 8;
        let io = format!("Entrata {}   Uscita {}", if a.inp > 0 { tc(a.inp) } else { String::from("—") }, if a.out > 0 { tc(a.out) } else { String::from("—") });
        p.text_ex(x, y, th.fs_small, &io, th.text2, Face::Mono, Weight::Regular);
        y += th.fs_small + 10;
        let has_proxy = self.names.contains_key(&export::proxy_name(&src));
        let making = self.ps.queue.iter().any(|j| j.proxy && j.name == export::proxy_name(&src) && j.state < 2);
        let s = if has_proxy {
            "Proxy pronto (480×270)"
        } else if making {
            "Proxy in coda…"
        } else {
            "Crea proxy 480×270"
        };
        let b = tbtn(p, x, y, rh + 2, s, has_proxy, &th);
        if !has_proxy && !making && matches!(self.items.iter().find(|i| i.src == src).map(|i| i.k), Some(IK::Video)) {
            self.hits.push((b, Hit::P(PHit::Proxy(src.clone()))));
        }
        let b2 = tbtn(p, b.r() + 8, y, rh + 2, if self.ps.proxy { "Usa i proxy: sì" } else { "Usa i proxy: no" }, self.ps.proxy, &th);
        self.hits.push((b2, Hit::P(PHit::Toggle(3))));
    }

    // ------------------------------------------------------------ Colore

    fn page_color(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = r.w < 760 || r.h < 400;
        if !matches!(self.sel, Sel::Clip(_)) && !self.doc.clips.is_empty() {
            let i = self.doc.at(self.head).map_or(0, |x| x.0);
            self.sel = Sel::Clip(i);
        }
        // il visore mostra sempre la clip che si sta correggendo
        if let Sel::Clip(i) = self.sel {
            if let Some(c) = self.doc.clips.get(i) {
                let s0 = self.doc.starts()[i];
                if self.head < s0 || self.head >= s0 + c.dur() {
                    self.head = s0 + c.dur() / 3;
                }
            }
        }
        // striscia delle clip
        let sh = if compact { 0 } else { 58 };
        if sh > 0 {
            let sr = Rect::new(r.x, r.y, r.w, sh);
            p.fill(sr, rgb(0x161618));
            let tw = 72;
            let n = self.doc.clips.len();
            let old = p.clip_to(sr);
            let cur = match self.sel {
                Sel::Clip(i) => i,
                _ => usize::MAX,
            };
            let x0 = sr.x + 10 - (cur.min(n) as i32 * (tw + 8) - sr.w / 2 + tw).max(0);
            for i in 0..n {
                let cr = Rect::new(x0 + i as i32 * (tw + 8), sr.y + 6, tw, tw * 9 / 16);
                if cr.r() < sr.x || cr.x > sr.r() {
                    continue;
                }
                let c = self.doc.clips[i].clone();
                let dd = p.dev(cr);
                let b = self.thumb(cx, &c.src, c.src_ms(c.dur() / 2), dd.w, dd.h);
                p.image(&b, cr, 3);
                p.stroke(cr, 3, if cur == i { 2 } else { 1 }, if cur == i { th.accent } else { rgba(0xFFFFFF, 30) });
                p.text_ex(cr.x + 2, cr.b() + 1, th.fs_small * 8 / 10, &format!("{:02}", i + 1), if c.grade.is_empty() { th.text3 } else { rgb(0xFF9F0A) }, Face::Mono, Weight::Medium);
                self.hits.push((cr, Hit::Clip(i)));
            }
            p.restore(old);
        }
        let body = Rect::new(r.x, r.y + sh, r.w, r.h - sh);
        let bot_h = if compact { body.h * 46 / 100 } else { (body.h * 44 / 100).max(200) };
        let top = Rect::new(body.x, body.y, body.w, body.h - bot_h);
        let nw = if compact { 0 } else { (r.w * 24 / 100).clamp(220, 320) };
        // visore
        let vr0 = Rect::new(top.x, top.y, top.w - nw, top.h);
        p.fill(vr0, rgb(BG0));
        let area = vr0.inset(8);
        let k = (area.w * 1024 / 16).min(area.h * 1024 / 9);
        let (w, h) = ((16 * k / 1024).max(16), (9 * k / 1024).max(9));
        let vr = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
        let d = p.dev(vr);
        let (dw, dh) = (d.w.min(640), d.h.min(360));
        // il fotogramma resta nella cache del visore: niente copie a ogni disegno
        let empty = self.doc.clips.is_empty();
        if !empty {
            self.picture(cx, self.head.min(self.doc.ms().saturating_sub(1)), dw, dh);
        }
        let q = self.node().and_then(|n| n.qual);
        match (self.frame.as_ref().filter(|_| !empty), self.ps.matte, q) {
            (Some(f), true, Some(q)) => p.image(&bmp(grade::matte(&img(f.1.clone()), &q)), vr, 0),
            (Some(f), _, _) => p.image(&f.1, vr, 0),
            _ => p.fill(vr, rgb(0)),
        }
        self.viewer = vr;
        p.text_ex(vr.x + 6, vr.b() - th.fs_small - 8, th.fs_small, &tc(self.head), rgb(0xFFB340), Face::Mono, Weight::Medium);
        // nodi e LUT
        if nw > 0 {
            let nr = Rect::new(top.r() - nw, top.y, nw, top.h);
            p.fill(nr, rgb(BG1));
            p.fill(Rect::new(nr.x, nr.y, 1, nr.h), rgba(0, 160));
            let inner = head(p, nr, "NODI", &th);
            let nodes = match self.sel {
                Sel::Clip(i) => self.doc.clips[i].grade.clone(),
                _ => Vec::new(),
            };
            let n = nodes.len().max(1);
            self.ps.node = self.ps.node.min(n - 1);
            let bw = 64;
            let mut x = inner.x + 12;
            let y = inner.y + 12;
            for k in 0..n {
                let nb = Rect::new(x, y, bw, 40);
                let on = self.ps.node == k;
                let nd = nodes.get(k);
                p.rrect(nb, 6, if on { rgb(0x3B3B42) } else { rgb(BG3) });
                p.stroke(nb, 6, if on { 2 } else { 1 }, if on { th.accent } else { rgba(0xFFFFFF, 40) });
                p.text_ex(nb.x + 6, nb.y + 4, th.fs_small, &format!("{:02}", k + 1), th.text, Face::Mono, Weight::Bold);
                let tags: String = [(nd.is_some_and(|n| !n.lut.is_empty()), "LUT "), (nd.is_some_and(|n| n.qual.is_some()), "HSL "), (nd.is_some_and(|n| n.off), "off")].iter().filter(|t| t.0).map(|t| t.1).collect();
                p.text_fit(nb.x + 6, nb.b() - th.fs_small - 4, th.fs_small * 8 / 10, &tags, rgb(0xFF9F0A), bw - 10, Weight::Medium);
                // ingresso e uscita
                p.circle(nb.x, nb.cy(), 3, rgb(0x30D158));
                p.circle(nb.r(), nb.cy(), 3, rgb(0x64D2FF));
                if k + 1 < n {
                    p.line(nb.r() + 3, nb.cy(), nb.r() + 13, nb.cy(), 24, rgba(0xFFFFFF, 120));
                }
                self.hits.push((nb, Hit::P(PHit::Node(k))));
                x += bw + 16;
                if x + bw > nr.r() {
                    break;
                }
            }
            let mut bx = inner.x + 12;
            let by = y + 52;
            for (l, h) in [("+ Nodo", PHit::NodeAdd), ("− Nodo", PHit::NodeDel), ("Spegni", PHit::NodeOff), ("Azzera", PHit::NodeReset)] {
                let b = tbtn(p, bx, by, th.fs_small + 10, l, false, &th);
                self.hits.push((b, Hit::P(h)));
                bx = b.r() + 4;
            }
            let lr = head(p, Rect::new(nr.x, by + th.fs_small + 22, nr.w, nr.b() - by - th.fs_small - 22), "LUT 3D", &th);
            let cur = self.node().map(|n| n.lut.clone()).unwrap_or_default();
            let mut luts: Vec<(String, String)> = vec![(String::new(), String::from("Nessuna"))];
            luts.extend(grade::BUILTIN.iter().map(|(k, l)| (format!("builtin:{k}"), String::from(*l))));
            for id in cx.fs.all_of(cx.fs.home, |k| matches!(k, Kind::Blob(_))) {
                let n = &cx.fs.node(id).name;
                if n.to_lowercase().ends_with(".cube") {
                    luts.push((n.clone(), format!("{} (.cube)", stem(n))));
                }
            }
            let rh = th.fs_small + 8;
            for (k, (key, l)) in luts.iter().enumerate() {
                let rr = Rect::new(lr.x + 6, lr.y + 4 + k as i32 * (rh + 1), lr.w - 12, rh);
                if rr.b() > lr.b() {
                    break;
                }
                let on = *key == cur;
                if on {
                    p.rrect(rr, 4, fade(th.accent, 150));
                } else if rr.contains(self.mouse.0, self.mouse.1) {
                    p.rrect(rr, 4, th.hover);
                }
                p.text_fit(rr.x + 8, rr.y + 3, th.fs_small, l, if on { rgb(0xFFFFFF) } else { th.text }, rr.w - 12, Weight::Regular);
                self.hits.push((rr, Hit::P(PHit::Lut(key.clone()))));
            }
        }
        // pannello in basso: correzioni a sinistra, strumenti di misura a destra
        let bot = Rect::new(body.x, top.b(), body.w, bot_h);
        p.fill(Rect::new(bot.x, bot.y, bot.w, 1), rgba(0, 200));
        let scw = if compact { bot.w * 40 / 100 } else { (bot.w * 34 / 100).clamp(260, 460) };
        let cr = Rect::new(bot.x, bot.y + 1, bot.w - scw - 1, bot.h - 1);
        p.fill(cr, rgb(BG1));
        let tabs = ["Ruote", "Curva", "Qualificatore"];
        let sr = Rect::new(cr.x + 8, cr.y + 6, (cr.w - 16).min(330), th.fs + 6);
        ui::segmented_text(p, sr, &tabs, self.ps.ctab as usize, &th);
        for k in 0..3 {
            self.hits.push((ui::seg_rect(sr, 3, k), Hit::P(PHit::CTab(k as u8))));
        }
        let inner = Rect::new(cr.x + 8, sr.b() + 8, cr.w - 16, cr.b() - sr.b() - 12);
        if self.doc.clips.is_empty() {
            p.text(inner.x, inner.y, th.fs_small, "Aggiungi una clip per correggerne il colore", th.text3);
        } else {
            match self.ps.ctab {
                0 => self.wheels(cx, p, inner),
                1 => self.curve_box(p, inner, &th),
                _ => self.qualifier(p, inner, &th),
            }
        }
        let scr = Rect::new(bot.r() - scw, bot.y + 1, scw, bot.h - 1);
        p.fill(scr, rgb(0x0C0C0E));
        let ss = Rect::new(scr.x + 6, scr.y + 6, scr.w - 12, th.fs + 6);
        let names: Vec<&str> = grade::SCOPES.iter().map(|s| if compact { &s.1[..4] } else { s.1 }).collect();
        ui::segmented_text(p, ss, &names, self.ps.scope as usize, &th);
        for k in 0..4 {
            self.hits.push((ui::seg_rect(ss, 4, k), Hit::P(PHit::Scope(k as u8))));
        }
        let area = Rect::new(scr.x + 6, ss.b() + 6, scr.w - 12, scr.b() - ss.b() - 12);
        let a = if self.ps.scope == 2 { area.centered(area.w.min(area.h), area.w.min(area.h)) } else { area };
        let dd = p.dev(a);
        let key = (self.rev, self.head, self.ps.scope, dd.w, dd.h);
        if self.ps.scopes.as_ref().is_none_or(|s| s.0 != key) {
            let f = self.frame.as_ref().filter(|_| !empty).map_or_else(|| img(Bitmap::new(16, 9, 0xFF000000)), |f| img(f.1.clone()));
            let (w, h) = (dd.w.max(16) as u32, dd.h.max(16) as u32);
            let s = match self.ps.scope {
                0 => grade::waveform(&f, w, h, false),
                1 => grade::waveform(&f, w, h, true),
                2 => grade::vectorscope(&f, w.min(h)),
                _ => grade::histogram_image(&f, w, h),
            };
            self.ps.scopes = Some((key, bmp(s)));
        }
        p.image(&self.ps.scopes.as_ref().unwrap().1, a, 0);
        if self.ps.scope < 2 {
            for (k, l) in ["100", "75", "50", "25", "0"].iter().enumerate() {
                p.text(a.x + 2, a.y + (a.h - 12) * k as i32 / 4, th.fs_small * 75 / 100, l, rgba(0xFFFFFF, 90));
            }
        }
    }

    /// Ruota colore (cache per dimensione).
    fn wheel_bitmap(&mut self, d: i32) -> Bitmap {
        if self.ps.wheel.as_ref().is_none_or(|w| w.0 != d) {
            let mut b = Bitmap::new(d, d, 0);
            let c = d as f32 / 2.0;
            for y in 0..d {
                for x in 0..d {
                    let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                    let r = prisma::audio::math::sqrt(dx * dx + dy * dy) / c;
                    if r > 1.0 {
                        continue;
                    }
                    // colore come nel vettorscopio: (u, v) → rgb, poco saturo al centro
                    let (u, v) = (dx / c * 0.5, -dy / c * 0.5);
                    let rr = 0.5 + 1.402 * v * 0.55;
                    let gg = 0.5 - 0.344 * u * 0.55 - 0.714 * v * 0.55;
                    let bb = 0.5 + 1.772 * u * 0.55;
                    let edge = ((1.0 - r) * c).clamp(0.0, 1.0);
                    let a = (edge * 255.0) as u32;
                    let ch = |f: f32| ((f.clamp(0.0, 1.0) * 0.75 + 0.06) * 255.0) as u32;
                    b.px[(y * d + x) as usize] = a << 24 | ch(rr) << 16 | ch(gg) << 8 | ch(bb);
                }
            }
            self.ps.wheel = Some((d, b));
        }
        self.ps.wheel.as_ref().unwrap().1.clone()
    }

    fn wheels(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let n = self.node().cloned().unwrap_or_default();
        let cw = (r.w - 3 * 12) / 4;
        let d = (cw - 10).min(r.h - th.fs_small * 2 - 50).max(40);
        for (k, (l, vals)) in [("Lift", n.lift), ("Gamma", n.gamma), ("Gain", n.gain)].into_iter().enumerate() {
            let x = r.x + k as i32 * (cw + 12);
            let tw = p.text_w(th.fs_small, l);
            p.text_ex(x + (cw - tw) / 2, r.y, th.fs_small, l, th.text2, Face::Ui, Weight::Bold);
            let wr = Rect::new(x + (cw - d) / 2, r.y + th.fs_small + 6, d, d);
            let dd = p.dev(wr);
            let b = self.wheel_bitmap(dd.w);
            p.image(&b, wr, 0);
            p.ring(wr.cx(), wr.cy(), d / 2, 1, rgba(0xFFFFFF, 50));
            p.fill(Rect::new(wr.cx(), wr.y + 4, 1, wr.h - 8), rgba(0, 60));
            p.fill(Rect::new(wr.x + 4, wr.cy(), wr.w - 8, 1), rgba(0, 60));
            // punto: dalle correzioni r, g, b a (u, v)
            let (u, v) = ((vals[2] - (vals[0] + vals[1]) / 2) as f32 / 100.0, (vals[0] - vals[1]) as f32 / 100.0);
            let (px, py) = (wr.cx() + (u * d as f32 / 2.0) as i32, wr.cy() - (v * d as f32 / 2.0) as i32);
            p.circle(px, py, 5, rgb(0xFFFFFF));
            p.ring(px, py, 5, 1, rgb(0x111111));
            self.hits.push((wr, Hit::P(PHit::Wheel(k as u8))));
            let br = Rect::new(x + 6, wr.b() + 8, cw - 12, th.fs_small + 8);
            bar(p, br, (vals[3] as i32 + 100) * 5, true, &format!("{:+}", vals[3]), &th);
            self.hits.push((br, Hit::P(PHit::Val(Val::Master(k as u8), -100, 100))));
            p.text_ex(x + 6, br.b() + 4, th.fs_small * 85 / 100, &format!("R {:+} G {:+} B {:+}", vals[0], vals[1], vals[2]), th.text3, Face::Mono, Weight::Regular);
        }
        // saturazione e mascherino
        let x = r.x + 3 * (cw + 12);
        p.text_ex(x, r.y, th.fs_small, "Saturazione", th.text2, Face::Ui, Weight::Bold);
        let br = Rect::new(x, r.y + th.fs_small + 8, cw, th.fs_small + 8);
        bar(p, br, (n.sat as i32 + 100) * 5, true, &format!("{:+}", n.sat), &th);
        self.hits.push((br, Hit::P(PHit::Val(Val::Sat, -100, 100))));
        let hint = "Trascina dentro le ruote per spostare il colore; la barra sotto cambia la luce.";
        for (j, l) in ui::wrap(p, hint, th.fs_small, cw).iter().enumerate() {
            p.text(x, br.b() + 12 + j as i32 * (th.fs_small + 3), th.fs_small, l, th.text3);
        }
    }

    fn curve_box(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        let s = r.h.min(r.w / 2).max(60);
        let cr = Rect::new(r.x, r.y, s, s);
        p.fill(cr, rgb(0x0E0E10));
        for k in 1..4 {
            p.fill(Rect::new(cr.x + cr.w * k / 4, cr.y, 1, cr.h), rgba(0xFFFFFF, 18));
            p.fill(Rect::new(cr.x, cr.y + cr.h * k / 4, cr.w, 1), rgba(0xFFFFFF, 18));
        }
        p.line(cr.x, cr.b(), cr.r(), cr.y, 12, rgba(0xFFFFFF, 40));
        let n = self.node().cloned().unwrap_or_default();
        let t = n.tables()[1];
        let mut prev = None;
        for x in 0..cr.w {
            let v = t[(x * 255 / cr.w.max(1)) as usize] as i32;
            let y = cr.b() - v * cr.h / 255;
            if let Some((px, py)) = prev {
                p.line(px, py, cr.x + x, y, 24, rgb(0xF2F2F5));
            }
            prev = Some((cr.x + x, y));
        }
        for (x, y) in &n.curve {
            let (px, py) = (cr.x + *x as i32 * cr.w / 255, cr.b() - *y as i32 * cr.h / 255);
            p.circle(px, py, 5, th.accent);
            p.ring(px, py, 5, 1, rgb(0xFFFFFF));
        }
        self.hits.push((cr, Hit::P(PHit::Curve)));
        let x = cr.r() + 16;
        let tips = ["Curva generale: clic per un punto, trascinalo per piegare la luce.", "Doppio clic su un punto per toglierlo.", "Una S morbida dà contrasto; alzare il punto in basso schiarisce le ombre."];
        let mut y = r.y;
        for tip in tips {
            for l in ui::wrap(p, tip, th.fs_small, r.r() - x) {
                p.text(x, y, th.fs_small, &l, th.text3);
                y += th.fs_small + 3;
            }
            y += 6;
        }
    }

    fn qualifier(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        let q = self.node().and_then(|n| n.qual);
        let on = q.is_some();
        let q = q.unwrap_or_default();
        // barra delle tinte con la zona scelta
        let hr = Rect::new(r.x, r.y, r.w.min(520), 14);
        for x in 0..hr.w {
            let c = grade::from_hsv(x as f32 * 360.0 / hr.w as f32, 0.8, 0.9);
            p.fill(Rect::new(hr.x + x, hr.y, 1, hr.h), rgb(c.iter().fold(0, |a, &v| a << 8 | (v * 255.0) as u32)));
        }
        if on {
            let cx_ = hr.x + q.hue as i32 * hr.w / 360;
            let half = q.width as i32 * hr.w / 720;
            p.stroke(Rect::new(cx_ - half, hr.y - 2, 2 * half, hr.h + 4), 3, 2, rgb(0xFFFFFF));
        }
        let fields: [(&str, i32, i32, &str); 9] = [("Tinta", 0, 359, "°"), ("Larghezza", 1, 180, "°"), ("Saturazione min.", 0, 100, "%"), ("Luce da", 0, 100, "%"), ("Luce a", 0, 100, "%"), ("Morbidezza", 0, 100, "%"), ("Sposta tinta", -180, 180, "°"), ("Saturazione", -100, 100, "%"), ("Esposizione", -100, 100, "")];
        let cols = if r.w > 560 { 3 } else { 2 };
        let cw = (r.w - (cols - 1) * 14) / cols;
        let rh = th.fs_small + 10;
        let y0 = hr.b() + 12;
        for (k, (l, lo, hi, u)) in fields.iter().enumerate() {
            let (c, rr) = (k as i32 % cols, k as i32 / cols);
            let x = r.x + c * (cw + 14);
            let y = y0 + rr * (rh + 6);
            if y + rh > r.b() - rh - 6 {
                break;
            }
            let v = self.pget(Val::Q(k as u8));
            let lw = cw * 45 / 100;
            p.text_fit(x, y + 3, th.fs_small, l, if k >= 6 { rgb(0xFF9F0A) } else { th.text2 }, lw - 4, Weight::Regular);
            let br = Rect::new(x + lw, y, cw - lw, rh - 2);
            bar(p, br, (v - lo) * 1000 / (hi - lo), *lo < 0, &format!("{v}{u}"), th);
            self.hits.push((br, Hit::P(PHit::Val(Val::Q(k as u8), *lo, *hi))));
        }
        let b = tbtn(p, r.x, r.b() - rh, rh, if self.ps.matte { "Mascherino: visibile" } else { "Mostra il mascherino" }, self.ps.matte, th);
        self.hits.push((b, Hit::P(PHit::Toggle(4))));
        if on {
            let b2 = tbtn(p, b.r() + 8, r.b() - rh, rh, "Togli qualificatore", false, th);
            self.hits.push((b2, Hit::Set("qual", String::from("none"))));
        }
    }

    // ------------------------------------------------------------ Audio

    /// Il mix con i livelli, rifatto solo quando il progetto cambia.
    pub(super) fn mixed(&mut self, cx: &mut Ctx) -> &mixer::Mix {
        if self.ps.mix.as_ref().is_none_or(|m| m.0 != self.rev) {
            let d = core::mem::take(&mut self.doc);
            let m = render::mix(&d, &mut self.src(cx.fs));
            self.doc = d;
            self.mix = Some((self.rev, m.pcm.clone()));
            self.ps.mix = Some((self.rev, m));
        }
        &self.ps.mix.as_ref().unwrap().1
    }

    fn page_audio(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = r.w < 760 || r.h < 400;
        // in alto le tracce audio, in basso il mixer
        let tl_h = if compact { r.h * 40 / 100 } else { r.h * 42 / 100 };
        self.draw_tracks(cx, p, Rect::new(r.x, r.y, r.w, tl_h));
        let mr = Rect::new(r.x, r.y + tl_h, r.w, r.h - tl_h);
        p.fill(mr, rgb(BG1));
        p.fill(Rect::new(mr.x, mr.y, mr.w, 1), rgba(0, 200));
        let (meters, lufs, peak) = {
            let k = (self.head / mixer::METER_MS) as usize;
            let m = self.mixed(cx);
            (m.meters.get(k.min(m.meters.len().saturating_sub(1))).copied().unwrap_or([0; 6]), m.lufs, m.peak)
        };
        let lw = if compact { 0 } else { 230 };
        let strips = 5;
        let sw = ((mr.w - lw - 16) / strips).min(190);
        for k in 0..strips {
            let sr = Rect::new(mr.x + 8 + k * sw, mr.y + 8, sw - 6, mr.h - 16);
            self.strip(cx, p, sr, k as u8, &meters, &th, compact);
        }
        if lw == 0 {
            return;
        }
        // loudness
        let lr = Rect::new(mr.r() - lw - 8, mr.y + 8, lw, mr.h - 16);
        p.rrect(lr, 6, rgb(BG2));
        let inner = head(p, lr, "LOUDNESS (ITU BS.1770)", &th);
        let mut y = inner.y + 10;
        let x = inner.x + 12;
        let big = th.fs_title * 2;
        let s = if lufs > -70.0 { format!("{lufs:.1}") } else { String::from("—") };
        let w = p.text_ex(x, y, big, &s, rgb(0x30D158), Face::Mono, Weight::Bold);
        p.text(x + w + 6, y + big - th.fs - 2, th.fs, "LUFS integrati", th.text2);
        y += big + 10;
        p.text_ex(x, y, th.fs_small, &format!("Picco {peak:.1} dBFS"), th.text2, Face::Mono, Weight::Regular);
        y += th.fs_small + 14;
        p.text_ex(x, y, th.fs_small * 9 / 10, "NORMALIZZA A", th.text3, Face::Ui, Weight::Bold);
        y += th.fs_small + 4;
        let mut bx = x;
        for (t, l) in mixer::TARGETS {
            // a capo prima di disegnare, se non ci sta
            if bx > x && bx + p.text_w_ex(th.fs_small, l, Face::Ui, Weight::Medium) + 16 > inner.r() - 8 {
                bx = x;
                y += th.fs_small + 14;
            }
            let b = tbtn(p, bx, y, th.fs_small + 10, l, self.doc.mixer.lufs == t, &th);
            self.hits.push((b, Hit::P(PHit::Target(t))));
            bx = b.r() + 4;
        }
        y += th.fs_small + 22;
        p.text_ex(x, y, th.fs_small * 9 / 10, "ABBASSAMENTO (DUCKING)", th.text3, Face::Ui, Weight::Bold);
        y += th.fs_small + 4;
        let br = Rect::new(x, y, inner.w - 24, th.fs_small + 8);
        let v = self.pget(Val::Duck);
        bar(p, br, v * 10, false, &format!("gli altri al {v}%"), &th);
        self.hits.push((br, Hit::P(PHit::Val(Val::Duck, 0, 100))));
        y += br.h + 6;
        for l in ui::wrap(p, "I suoni con «Abbassa gli altri» (voce, effetti) fanno scendere tutto il resto.", th.fs_small, inner.w - 24) {
            p.text(x, y, th.fs_small, &l, th.text3);
            y += th.fs_small + 3;
        }
    }

    /// Un canale del mixer (4 = master).
    fn strip(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, b: u8, meters: &[u8; 6], th: &Theme, compact: bool) {
        let _ = cx;
        p.rrect(r, 6, rgb(BG2));
        let master = b == 4;
        let name = if master { "Master" } else { mixer::BUSES[b as usize].1 };
        p.text_center(Rect::new(r.x, r.y + 4, r.w, th.fs_small + 6), th.fs_small, name, if master { th.accent } else { th.text }, Weight::Bold);
        let mut y = r.y + th.fs_small + 14;
        let rh = th.fs_small + 6;
        let x = r.x + 6;
        let w = r.w - 12;
        let bus = if master { mixer::Bus::default() } else { self.doc.mixer.bus[b as usize] };
        if r.h < 130 {
            // finestra bassa: misuratore e fader orizzontali, poi M e S
            let lv = if master { meters[4].max(meters[5]) } else { meters[b as usize] };
            let m = Rect::new(x, y, w, 4);
            p.rrect(m, 2, rgb(0x0A0A0B));
            p.rrect(Rect::new(m.x, m.y, m.w * lv as i32 / 255, 4), 2, rgb(if lv > 238 { RED } else if lv > 200 { 0xFFD60A } else { 0x30D158 }));
            y += 8;
            let gain = self.pget(Val::Bus(b, 0));
            let br = Rect::new(x, y, w, rh);
            bar(p, br, (gain + 600) * 1000 / 720, false, &format!("{:+.1} dB", gain as f32 / 10.0), th);
            self.hits.push((br, Hit::P(PHit::Val(Val::Bus(b, 0), -600, 120))));
            y += rh + 4;
            if !master && y + rh <= r.b() - 2 {
                let half = (w - 4) / 2;
                for (k, (l, on, c)) in [("M", bus.mute, 0xFF6961), ("S", bus.solo, 0xFFD60A)].into_iter().enumerate() {
                    let br = Rect::new(x + k as i32 * (half + 4), y, half, rh);
                    p.rrect(br, 4, if on { rgb(c) } else { rgb(BG3) });
                    p.text_center(br, th.fs_small, l, if on { rgb(0x111111) } else { th.text }, Weight::Bold);
                    self.hits.push((br, Hit::P(PHit::BusFlag(b, k == 1))));
                }
            }
            return;
        }
        if !master && !compact {
            for (f, l, lo, hi) in [(2u8, "Bassi", -15, 15), (3, "Medi", -15, 15), (4, "Alti", -15, 15), (5, "Comp.", 0, 100), (6, "Rumore", 0, 100)] {
                let v = self.pget(Val::Bus(b, f));
                let br = Rect::new(x, y, w, rh);
                let s = if f < 5 { format!("{l} {v:+} dB") } else { format!("{l} {v}") };
                bar(p, br, (v - lo) * 1000 / (hi - lo), lo < 0, &s, th);
                self.hits.push((br, Hit::P(PHit::Val(Val::Bus(b, f), lo, hi))));
                y += rh + 3;
            }
        }
        if !master {
            let br = Rect::new(x, y, w, rh);
            let v = bus.pan;
            bar(p, br, (v as i32 + 100) * 5, true, &if v == 0 { String::from("Centro") } else { format!("Pan {v:+}") }, th);
            self.hits.push((br, Hit::P(PHit::Val(Val::Bus(b, 1), -100, 100))));
            y += rh + 6;
        }
        // fader e misuratore
        let bh = th.fs_small + 8;
        let fr = Rect::new(x, y, w, r.b() - y - bh - 30);
        let gain = self.pget(Val::Bus(b, 0));
        let mw = 10;
        let meter = |p: &mut Painter, mx: i32, lv: u8| {
            let m = Rect::new(mx, fr.y, mw / 2 + 1, fr.h);
            p.rrect(m, 2, rgb(0x0A0A0B));
            let hgt = fr.h * lv as i32 / 255;
            for (lo, c) in [(0, 0x30D158), (200, 0xFFD60A), (238, RED)] {
                let a = fr.h * lo / 255;
                if hgt > a {
                    let top = hgt.min(if lo == 0 { fr.h * 200 / 255 } else if lo == 200 { fr.h * 238 / 255 } else { fr.h });
                    p.fill(Rect::new(m.x, fr.b() - top, m.w, top - a), rgb(c));
                }
            }
        };
        if master {
            meter(p, fr.x + 2, meters[4]);
            meter(p, fr.x + 2 + mw / 2 + 2, meters[5]);
        } else {
            meter(p, fr.x + 2, meters[b as usize]);
        }
        let track = Rect::new(fr.cx() + 4, fr.y, 4, fr.h);
        p.rrect(track, 2, rgb(0x0A0A0B));
        // scala dB
        for db in [12, 0, -12, -24, -48] {
            let yy = fr.y + fr.h * (120 - db * 10) / 720;
            p.fill(Rect::new(track.r() + 4, yy, 6, 1), rgba(0xFFFFFF, 60));
            p.text(track.r() + 12, yy - th.fs_small * 4 / 10, th.fs_small * 75 / 100, &format!("{db}"), th.text3);
        }
        let ky = fr.y + fr.h * (120 - gain) / 720;
        let knob = Rect::new(track.cx() - 12, ky - 6, 24, 12);
        p.rrect(knob, 3, rgb(0xC8C8CE));
        p.fill(Rect::new(knob.x + 3, knob.cy(), knob.w - 6, 1), rgb(0x333333));
        self.hits.push((fr, Hit::P(PHit::Val(Val::Bus(b, 0), -600, 120))));
        let s = format!("{:+.1} dB", gain as f32 / 10.0);
        let tw = p.text_w(th.fs_small, &s);
        p.text_ex(r.x + (r.w - tw) / 2, fr.b() + 6, th.fs_small, &s, th.text, Face::Mono, Weight::Medium);
        if !master {
            let by = r.b() - bh - 6;
            let half = (w - 4) / 2;
            for (k, (l, on, c)) in [("M", bus.mute, 0xFF6961), ("S", bus.solo, 0xFFD60A)].into_iter().enumerate() {
                let br = Rect::new(x + k as i32 * (half + 4), by, half, bh);
                p.rrect(br, 4, if on { rgb(c) } else { rgb(BG3) });
                p.text_center(br, th.fs_small, l, if on { rgb(0x111111) } else { th.text }, Weight::Bold);
                self.hits.push((br, Hit::P(PHit::BusFlag(b, k == 1))));
            }
        }
    }

    // ------------------------------------------------------------ Esporta

    fn page_deliver(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = r.w < 760;
        let lw = if compact { r.w / 2 } else { 280 };
        let qw = if compact { 0 } else { (r.w * 30 / 100).clamp(260, 400) };
        // preimpostazioni
        let lr = Rect::new(r.x, r.y, lw, r.h);
        p.fill(lr, rgb(0x18181B));
        let inner = head(p, lr, "PREIMPOSTAZIONI", &th);
        let ch = if compact { th.fs_small + 12 } else { th.fs + th.fs_small + 18 };
        for (k, pr) in export::PRESETS.iter().enumerate() {
            let cr = Rect::new(inner.x + 6, inner.y + 6 + k as i32 * (ch + 4), inner.w - 12, ch);
            if cr.b() > inner.b() {
                break;
            }
            let on = self.ps.preset == k;
            p.rrect(cr, 6, if on { fade(th.accent, 160) } else { rgb(BG2) });
            let ic = match pr.out {
                export::Out::Movie => Sym::Film,
                export::Out::Png => Sym::Photo,
                _ => Sym::Music,
            };
            let s = (ch - 12).min(20);
            draw_sym(p, cx.icons, ic, Rect::new(cr.x + 8, cr.y + (ch - s) / 2, s, s), if on { rgb(0xFFFFFF) } else { th.text2 });
            p.text_fit(cr.x + s + 16, cr.y + 5, if compact { th.fs_small } else { th.fs }, pr.label, rgb(0xFFFFFF), cr.w - s - 24, Weight::Bold);
            if !compact {
                p.text_fit(cr.x + s + 16, cr.y + th.fs + 9, th.fs_small, pr.desc, if on { rgb(0xEAEAF0) } else { th.text2 }, cr.w - s - 24, Weight::Regular);
            }
            self.hits.push((cr, Hit::P(PHit::Preset(k))));
        }
        // impostazioni
        let sr = Rect::new(lr.r() + 1, r.y, r.w - lw - qw - 2, r.h);
        p.fill(sr, rgb(BG1));
        let pr = &export::PRESETS[self.ps.preset.min(export::PRESETS.len() - 1)];
        let inner = head(p, sr, "IMPOSTAZIONI", &th);
        let (x, w) = (inner.x + 14, inner.w - 28);
        let mut y = inner.y + 12;
        p.text_ex(x, y, th.fs_title, pr.label, th.text, Face::Ui, Weight::Bold);
        y += th.fs_title + 8;
        for l in ui::wrap(p, pr.desc, th.fs_small, w) {
            p.text(x, y, th.fs_small, &l, th.text2);
            y += th.fs_small + 3;
        }
        y += 10;
        let ms = match (self.ps.io, self.ps.rec_in, self.ps.rec_out) {
            (true, Some(a), Some(b)) if b > a => b - a,
            (true, a, b) => b.unwrap_or(self.doc.ms()).saturating_sub(a.unwrap_or(0)),
            _ => self.doc.ms(),
        };
        let rows: Vec<(&str, String)> = vec![
            ("Nome", format!("{}{}{}", if self.doc.name.is_empty() { "Filmato" } else { &self.doc.name }, if pr.ext().is_empty() { "" } else { "." }, pr.ext())),
            ("Durata", tc(ms)),
            ("Risoluzione", if pr.w > 0 { format!("{}×{} · 25 fps", pr.w, pr.h) } else { String::from("solo audio") }),
            ("Audio", String::from(if pr.flac { "FLAC 48 kHz stereo" } else { "PCM 48 kHz 16 bit stereo" })),
            ("Cartella", String::from("Filmati")),
        ];
        for (l, v) in rows {
            p.text(x, y, th.fs_small, l, th.text3);
            p.text_fit(x + 110, y, th.fs_small, &v, th.text, w - 110, Weight::Medium);
            y += th.fs_small + 10;
        }
        y += 4;
        p.text(x, y + 4, th.fs_small, "Intervallo", th.text3);
        let seg = Rect::new(x + 110, y, (w - 110).min(260), th.fs + 6);
        ui::segmented_text(p, seg, &["Tutto", "Entrata – Uscita"], self.ps.io as usize, &th);
        self.hits.push((ui::seg_rect(seg, 2, 0), Hit::P(PHit::Range(false))));
        self.hits.push((ui::seg_rect(seg, 2, 1), Hit::P(PHit::Range(true))));
        y += th.fs + 22;
        if pr.out == export::Out::Movie {
            let mb = ms as u64 * (pr.w * pr.h) as u64 / 1000 * (pr.quality as u64 / 25 + 1) / 4800 + if pr.flac { 120 } else { 190 } * ms as u64 / 1000;
            p.text(x, y, th.fs_small, &format!("Circa {} MB. Il video HKV si apre su HaikuOS (Musica, Moviola).", mb / 1000 + 1), th.text3);
            y += th.fs_small + 14;
        }
        let b = tbtn(p, x, y, th.fs + 12, "Aggiungi alla coda", false, &th);
        self.hits.push((b, Hit::P(PHit::Enqueue)));
        let b2 = tbtn(p, b.r() + 8, y, th.fs + 12, if self.ps.running { "In corso…" } else { "Avvia la coda" }, true, &th);
        self.hits.push((b2, Hit::P(PHit::Start)));
        // anteprima del fotogramma alla testina (o all'entrata, con l'intervallo)
        let y = b.b() + 20;
        let pw = w.min(520).min((inner.b() - 12 - y) * 16 / 9);
        if pw >= 160 && !self.doc.clips.is_empty() {
            let pr_ = Rect::new(x, y, pw, pw * 9 / 16);
            let t = if self.ps.io { self.ps.rec_in.unwrap_or(self.head) } else { self.head };
            let d = p.dev(pr_);
            let f = self.picture(cx, t.min(self.doc.ms().saturating_sub(1)), d.w.min(640), d.h.min(360));
            p.image(f, pr_, 6);
            p.stroke(pr_, 6, 1, rgba(0xFFFFFF, 24));
            p.text_ex(pr_.x + 8, pr_.b() - th.fs_small - 10, th.fs_small, &tc(t), rgb(0xFFB340), Face::Mono, Weight::Medium);
        }
        if qw == 0 {
            return;
        }
        // coda
        let qr = Rect::new(r.r() - qw, r.y, qw, r.h);
        p.fill(qr, rgb(0x18181B));
        p.fill(Rect::new(qr.x - 1, qr.y, 1, qr.h), rgba(0, 160));
        let inner = head(p, qr, "CODA DI ESPORTAZIONE", &th);
        if self.ps.queue.is_empty() {
            for (k, l) in ui::wrap(p, "Vuota. Scegli una preimpostazione e «Aggiungi alla coda»; anche i proxy passano di qui.", th.fs_small, inner.w - 24).iter().enumerate() {
                p.text(inner.x + 12, inner.y + 12 + k as i32 * (th.fs_small + 3), th.fs_small, l, th.text3);
            }
        }
        let jh = th.fs + th.fs_small + 26;
        for k in 0..self.ps.queue.len() {
            let jr = Rect::new(inner.x + 6, inner.y + 6 + k as i32 * (jh + 4), inner.w - 12, jh);
            if jr.b() > inner.b() {
                break;
            }
            let j = &self.ps.queue[k];
            p.rrect(jr, 6, rgb(BG2));
            p.text_fit(jr.x + 10, jr.y + 6, th.fs_small, &j.name, th.text, jr.w - 40, Weight::Bold);
            let (st, col) = match j.state {
                0 => (String::from("In coda"), th.text2),
                1 => (format!("{}%", j.ex.as_ref().map_or(0, |e| e.done * 100 / e.total.max(1))), th.accent),
                2 => (j.msg.clone(), rgb(0x30D158)),
                _ => (j.msg.clone(), rgb(RED)),
            };
            p.text_fit(jr.x + 10, jr.y + th.fs + 4, th.fs_small, &format!("{} · {st}", j.label), col, jr.w - 20, Weight::Regular);
            let pb = Rect::new(jr.x + 10, jr.b() - 8, jr.w - 20, 3);
            p.rrect(pb, 1, rgb(0x0A0A0B));
            let frac = match j.state {
                2 => 1000,
                1 => j.ex.as_ref().map_or(0, |e| e.done as i32 * 1000 / e.total.max(1) as i32),
                _ => 0,
            };
            p.rrect(Rect::new(pb.x, pb.y, pb.w * frac / 1000, 3), 1, col);
            let xr = Rect::new(jr.r() - 22, jr.y + 4, 16, 16);
            draw_sym(p, cx.icons, Sym::Close, xr.inset(3), th.text3);
            self.hits.push((xr, Hit::P(PHit::JobDel(k))));
        }
    }

    // ------------------------------------------------------------ gesti

    /// Il monitor attivo.
    fn mon_head(&mut self, mon: Mon) -> &mut u32 {
        if mon == Mon::Source {
            &mut self.ps.src_head
        } else {
            &mut self.head
        }
    }

    /// Ritocco (ripple, roll, slip, slide) di `d` ms, dal progetto di partenza.
    fn apply_op(&mut self, cx: &mut Ctx, op: u8, i: usize, d: i32) {
        let Some(base) = self.ps.base.clone() else { return };
        let mut doc = base;
        let max = |me: &mut Moviola, k: usize| -> u32 {
            let s = doc_src(&me.doc, k);
            if s.starts_with("gen:") || s == "gap" {
                0
            } else {
                me.src(cx.fs).info_of(&s).unwrap_or(0)
            }
        };
        let r = match op {
            0 | 1 => {
                let m = max(self, i);
                doc.ripple(i, op == 0, d, m)
            }
            2 => {
                let m = max(self, i.saturating_sub(1));
                doc.roll(i, d, m)
            }
            3 => {
                let m = max(self, i);
                doc.slip(i, d, m)
            }
            _ => {
                let m = max(self, i.saturating_sub(1));
                doc.slide(i, d, m)
            }
        };
        if r.is_ok() {
            self.doc = doc;
            self.rev = self.rev.wrapping_add(1);
        }
    }

    /// Montaggio dal visore sorgente: 0 inserisci, 1 sovrascrivi, 2 sostituisci, 3 accoda.
    pub(super) fn edit_from_source(&mut self, cx: &mut Ctx, how: u8) {
        let Some(src) = self.ps.src.clone() else {
            cx.reqs.push(Req::Notify { app: AppKind::Moviola, title: "Visore sorgente vuoto".into(), body: "Doppio clic su un filmato del browser per caricarlo.".into() });
            return;
        };
        if self.doc.flags("V1") & mp::LOCK != 0 {
            return;
        }
        let len = self.src(cx.fs).info_of(&src).unwrap_or(0);
        let rin = self.ps.rec_in.unwrap_or(self.head);
        let (from, to, speed) = mp::points(self.ps.src_in.unwrap_or(self.ps.src_head.min(len.saturating_sub(100))), self.ps.src_out, rin, self.ps.rec_out, len);
        let mut c = Clip::new(&src, from, to);
        c.speed = speed;
        if len == 0 && !src.starts_with("gen:") {
            c.kb = Some([FULL, [80, 80, 840, 840]]);
        }
        let how = mp::How::from(how);
        let mut j = 0;
        self.edit(cx, |d| j = d.edit3(c, rin, how));
        self.sel = Sel::Clip(j);
        self.head = self.doc.starts()[j] + self.doc.clips[j].dur();
        (self.ps.rec_in, self.ps.rec_out) = (None, None);
    }

    pub(super) fn pclick(&mut self, cx: &mut Ctx, h: PHit, x: i32, y: i32, clicks: u8, m: Mods) {
        let _ = y;
        match h {
            PHit::Page(pg) => {
                self.ps.page = pg;
                self.stop(cx);
            }
            PHit::Tool(t) => self.ps.tool = t,
            PHit::Toggle(k) => match k {
                0 => self.ps.tracks = !self.ps.tracks,
                1 => self.ps.snap = !self.ps.snap,
                2 => self.ps.linked = !self.ps.linked,
                3 => {
                    self.ps.proxy = !self.ps.proxy;
                    self.rev = self.rev.wrapping_add(1);
                    self.movies.clear();
                    self.ps.srcf = None;
                }
                _ => self.ps.matte = !self.ps.matte,
            },
            PHit::Mon(mon) => {
                self.ps.mon = mon;
                self.stop(cx);
            }
            PHit::SrcBar => {
                self.ps.mon = Mon::Source;
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && *h == Hit::P(PHit::SrcBar)).map(|h| h.0).unwrap_or_default();
                self.drag = Some(Drag::P(PDrag::SrcScrub(r)));
                self.pdrag(cx, x, y);
            }
            PHit::Transport(mon, k) => {
                self.ps.mon = mon;
                let len = if mon == Mon::Source { self.ps.src_len } else { self.doc.ms() };
                match k {
                    0 => {
                        if self.playing.is_some() {
                            self.ps.shuttle = 0;
                            self.stop(cx);
                        } else {
                            self.shuttle(cx, 1);
                        }
                    }
                    -2 => *self.mon_head(mon) = 0,
                    2 => *self.mon_head(mon) = len,
                    d => {
                        let h = self.mon_head(mon);
                        *h = (*h as i64 + d as i64 * 40).clamp(0, len as i64) as u32;
                    }
                }
            }
            PHit::Mark(mon, out) => self.mark(mon, out),
            PHit::Clear(mon) => {
                if mon == Mon::Source {
                    (self.ps.src_in, self.ps.src_out) = (None, None);
                } else {
                    (self.ps.rec_in, self.ps.rec_out) = (None, None);
                }
            }
            PHit::Edit(k) => self.edit_from_source(cx, k),
            PHit::Marker => self.add_marker(cx),
            PHit::Tc => {
                self.focus = Some(50);
                self.field = ui::TextField::new("");
            }
            PHit::Track(t, bit) => {
                let on = self.doc.flags(&t) & bit == 0;
                self.edit(cx, |d| d.set_flag(&t, bit, on));
            }
            PHit::Edge(i, end) => {
                self.stop(cx);
                self.sel = Sel::Clip(i);
                let op = match self.ps.tool {
                    PTool::Slip => 3,
                    PTool::Slide => 4,
                    _ => (!end) as u8,
                };
                self.begin_op(op, i, x);
            }
            PHit::Junction(j) => {
                self.stop(cx);
                self.sel = Sel::Cut(j);
                self.begin_op(2, j, x);
            }
            PHit::Val(v, lo, hi) => {
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && matches!(h, Hit::P(PHit::Val(..)))).map(|h| h.0).unwrap_or_default();
                self.doc.snap();
                // il fader del mixer è verticale
                let vertical = matches!(v, Val::Bus(_, 0)) && r.h > r.w;
                self.drag = Some(Drag::P(PDrag::Val(v, r, lo, hi, vertical)));
                if clicks > 1 {
                    // doppio clic: valore neutro
                    let neutral = match v {
                        Val::Key(p) => mp::PARAMS[p as usize].2,
                        Val::Speed => 100,
                        Val::Duck => 25,
                        _ => 0,
                    };
                    self.pset(v, neutral);
                    self.drag = None;
                    self.save(cx.fs);
                } else {
                    self.pdrag(cx, x, y);
                }
            }
            PHit::Key(prm) => {
                let Some((at, keys)) = self.keys_of() else { return };
                let t = self.head.saturating_sub(at);
                let here = keys.iter().any(|k| k.p == prm && k.t == t);
                let v = mp::value(keys, prm, t);
                self.doc.snap();
                if let Some(k) = self.keys_mut() {
                    if here {
                        k.retain(|q| !(q.p == prm && q.t == t));
                    } else {
                        mp::set_key(k, mp::Keyf { p: prm, t, v, curve: 0 });
                    }
                }
                self.fix();
                self.save(cx.fs);
            }
            PHit::KeyNav(prm, next) => {
                if let Some((at, keys)) = self.keys_of() {
                    let t = self.head.saturating_sub(at);
                    let k = if next { keys.iter().filter(|k| k.p == prm && k.t > t).map(|k| k.t).min() } else { keys.iter().filter(|k| k.p == prm && k.t < t).map(|k| k.t).max() };
                    if let Some(k) = k {
                        self.head = at + k;
                    }
                }
            }
            PHit::Angle(a) => {
                let t = self.head;
                let mut d = self.doc.clone();
                d.snap();
                if let Ok(j) = d.switch(t, a as usize) {
                    self.doc = d;
                    self.sel = Sel::Clip(j);
                    self.fix();
                    self.save(cx.fs);
                }
            }
            PHit::Pool(i) => {
                if let Some(it) = self.items.get(i).cloned() {
                    self.ps.pool = Some(it.src.clone());
                    if !matches!(it.k, IK::Audio) {
                        self.load_source(cx, &it.src);
                    }
                    if clicks > 1 {
                        self.ps.page = Page::Edit;
                    }
                }
            }
            PHit::Fav(v) => {
                if let Some(s) = self.ps.pool.clone() {
                    self.edit(cx, |d| d.asset_mut(&s).fav = v);
                }
            }
            PHit::Bin(b) => {
                self.ps.bin = b;
                self.ps.pscroll = 0;
            }
            PHit::NewBin => {
                let n = self.doc.bins.len() + 1;
                self.edit(cx, |d| d.bins.push(format!("Raccoglitore {n}")));
            }
            PHit::Assign(b) => {
                if let Some(s) = self.ps.pool.clone() {
                    self.edit(cx, |d| {
                        let a = d.asset_mut(&s);
                        a.bin = if a.bin == b { String::new() } else { b };
                    });
                }
            }
            PHit::DropKw(k) => {
                if let Some(s) = self.ps.pool.clone() {
                    self.edit(cx, |d| d.asset_mut(&s).kw.retain(|x| *x != k));
                }
            }
            PHit::KwField => {
                self.focus = Some(51);
                self.field = ui::TextField::new("");
            }
            PHit::Proxy(src) => self.enqueue_proxy(cx, &src),
            PHit::Node(k) => self.ps.node = k,
            PHit::NodeAdd => {
                if let Sel::Clip(i) = self.sel {
                    let k = self.doc.clips[i].grade.len().max(1);
                    self.edit(cx, |d| {
                        let g = &mut d.clips[i].grade;
                        if g.is_empty() {
                            g.push(Default::default());
                        }
                        g.push(Default::default());
                    });
                    self.ps.node = k;
                }
            }
            PHit::NodeDel => {
                if let Sel::Clip(i) = self.sel {
                    let k = self.ps.node;
                    self.edit(cx, |d| {
                        if k < d.clips[i].grade.len() {
                            d.clips[i].grade.remove(k);
                        }
                    });
                    self.ps.node = k.saturating_sub(1);
                }
            }
            PHit::NodeOff | PHit::NodeReset => {
                self.doc.snap();
                if let Some(n) = self.node_mut() {
                    if h == PHit::NodeOff {
                        n.off = !n.off;
                    } else {
                        *n = Default::default();
                    }
                }
                self.fix();
                self.save(cx.fs);
            }
            PHit::Lut(l) => {
                self.doc.snap();
                if let Some(n) = self.node_mut() {
                    n.lut = l;
                }
                self.save(cx.fs);
            }
            PHit::CTab(k) => self.ps.ctab = k,
            PHit::Scope(k) => self.ps.scope = k,
            PHit::Wheel(k) => {
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && *h == Hit::P(PHit::Wheel(k))).map(|h| h.0).unwrap_or_default();
                self.doc.snap();
                if clicks > 1 {
                    if let Some(n) = self.node_mut() {
                        let w = match k { 0 => &mut n.lift, 1 => &mut n.gamma, _ => &mut n.gain };
                        (w[0], w[1], w[2]) = (0, 0, 0);
                    }
                    self.save(cx.fs);
                } else {
                    self.drag = Some(Drag::P(PDrag::Wheel(k, r)));
                    self.pdrag(cx, x, y);
                }
            }
            PHit::Curve => {
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && *h == Hit::P(PHit::Curve)).map(|h| h.0).unwrap_or_default();
                let (vx, vy) = (((x - r.x) * 255 / r.w.max(1)).clamp(0, 255) as u8, ((r.b() - y) * 255 / r.h.max(1)).clamp(0, 255) as u8);
                self.doc.snap();
                let Some(n) = self.node_mut() else { return };
                let near = n.curve.iter().position(|(a, b)| (*a as i32 - vx as i32).abs() < 14 && (*b as i32 - vy as i32).abs() < 20);
                let k = match near {
                    Some(k) if clicks > 1 => {
                        n.curve.remove(k);
                        self.save(cx.fs);
                        return;
                    }
                    Some(k) => k,
                    None => {
                        n.curve.push((vx, vy));
                        n.curve.sort();
                        n.curve.iter().position(|p| *p == (vx, vy)).unwrap_or(0)
                    }
                };
                self.drag = Some(Drag::P(PDrag::Curve(k, r)));
                self.rev = self.rev.wrapping_add(1);
            }
            PHit::BusFlag(b, solo) => {
                self.edit(cx, |d| {
                    let x = &mut d.mixer.bus[b as usize];
                    if solo {
                        x.solo = !x.solo;
                    } else {
                        x.mute = !x.mute;
                    }
                });
            }
            PHit::Target(t) => self.edit(cx, |d| d.mixer.lufs = t),
            PHit::Preset(k) => self.ps.preset = k,
            PHit::Range(io) => self.ps.io = io,
            PHit::Enqueue => self.enqueue(cx),
            PHit::Start => {
                if self.ps.queue.iter().all(|j| j.state >= 2) {
                    self.enqueue(cx);
                }
                self.ps.running = true;
            }
            PHit::JobDel(k) => {
                if k < self.ps.queue.len() {
                    self.ps.queue.remove(k);
                }
            }
            PHit::Compound => self.compound(cx),
            PHit::Enter(i) => self.enter(cx, i),
            PHit::Exit => self.exit(cx),
            PHit::Browser(t) => {
                self.tab = t;
                self.pick = None;
                self.bscroll = 0;
            }
        }
        let _ = m;
    }

    fn begin_op(&mut self, op: u8, i: usize, x: i32) {
        self.doc.snap();
        self.ps.base = Some(self.doc.clone());
        self.drag = Some(Drag::P(PDrag::Op(op, i, x)));
    }

    pub(super) fn pdrag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let Some(Drag::P(d)) = self.drag else { return };
        match d {
            PDrag::Val(v, r, lo, hi, vertical) => {
                let val = if vertical { hi - (y - r.y).clamp(0, r.h) * (hi - lo) / r.h.max(1) } else { lo + (x - r.x).clamp(0, r.w) * (hi - lo) / r.w.max(1) };
                self.pset(v, val);
            }
            PDrag::Wheel(k, r) => {
                let (u, v) = (((x - r.cx()) * 200 / r.w.max(1)).clamp(-100, 100), ((r.cy() - y) * 200 / r.h.max(1)).clamp(-100, 100));
                // (u, v) → correzioni rosso, verde, blu che non cambiano la luce
                let (cr, cb) = (v, u);
                let rr = cr;
                let bb = cb;
                let gg = -(rr * 3 + bb) / 4;
                if let Some(n) = self.node_mut() {
                    let w = match k { 0 => &mut n.lift, 1 => &mut n.gamma, _ => &mut n.gain };
                    (w[0], w[1], w[2]) = (rr.clamp(-100, 100) as i16, gg.clamp(-100, 100) as i16, bb.clamp(-100, 100) as i16);
                }
                self.rev = self.rev.wrapping_add(1);
            }
            PDrag::Curve(k, r) => {
                let (vx, vy) = (((x - r.x) * 255 / r.w.max(1)).clamp(1, 254) as u8, ((r.b() - y) * 255 / r.h.max(1)).clamp(0, 255) as u8);
                if let Some(n) = self.node_mut() {
                    if let Some(p) = n.curve.get_mut(k) {
                        *p = (vx, vy);
                    }
                }
                self.rev = self.rev.wrapping_add(1);
            }
            PDrag::SrcScrub(r) => {
                self.ps.src_head = ((x - r.x).clamp(0, r.w) as i64 * self.ps.src_len as i64 / r.w.max(1) as i64) as u32;
                self.stop(cx);
            }
            PDrag::Op(op, i, x0) => {
                let mut dms = ((x - x0) as i64 * 1000 / self.pps.max(1) as i64) as i32;
                // aggancio: il bordo che si muove si ferma su tagli, testina e marcatori
                if let Some(base) = &self.ps.base {
                    let s = base.starts();
                    let edge = match op {
                        0 => s.get(i + 1).copied(),
                        1 | 2 => s.get(i).copied(),
                        4 => s.get(i).copied(),
                        _ => None,
                    };
                    if let Some(e) = edge {
                        let want = (e as i64 + dms as i64).max(0) as u32;
                        let snapped = self.snapped_in(base, want);
                        dms = snapped as i32 - e as i32;
                    }
                }
                self.apply_op(cx, op, i, dms);
                if let Some(base) = &self.ps.base {
                    let s = base.starts();
                    self.head = (s.get(if op == 0 { i + 1 } else { i }).copied().unwrap_or(0) as i64 + dms as i64).max(0) as u32;
                }
            }
        }
    }

    fn snapped_in(&self, base: &Project, t: u32) -> u32 {
        if !self.ps.snap {
            return t;
        }
        let tol = (8_000 / self.pps.max(1)) as u32;
        let mut c = base.starts();
        c.push(self.head);
        c.extend(base.markers.iter().map(|m| m.t));
        c.into_iter().filter(|x| x.abs_diff(t) <= tol && *x != t).min_by_key(|x| x.abs_diff(t)).unwrap_or(t)
    }

    pub(super) fn pup(&mut self, cx: &mut Ctx, d: PDrag) {
        if matches!(d, PDrag::Op(..)) {
            self.ps.base = None;
        }
        if !matches!(d, PDrag::SrcScrub(_)) {
            self.fix();
            self.save(cx.fs);
        }
    }

    fn mark(&mut self, mon: Mon, out: bool) {
        let t = if mon == Mon::Source { self.ps.src_head } else { self.head };
        let slot = match (mon, out) {
            (Mon::Source, false) => &mut self.ps.src_in,
            (Mon::Source, true) => &mut self.ps.src_out,
            (Mon::Program, false) => &mut self.ps.rec_in,
            (Mon::Program, true) => &mut self.ps.rec_out,
        };
        *slot = if *slot == Some(t) { None } else { Some(t) };
        // i segni della sorgente restano nel catalogo
        if mon == Mon::Source {
            if let Some(s) = self.ps.src.clone() {
                let (i, o) = (self.ps.src_in.unwrap_or(0), self.ps.src_out.unwrap_or(0));
                let a = self.doc.asset_mut(&s);
                (a.inp, a.out) = (i, o);
            }
        }
    }

    fn add_marker(&mut self, cx: &mut Ctx) {
        let t = self.head;
        let c = (self.doc.markers.len() % mp::COLORS.len()) as u8;
        let n = format!("Marcatore {}", self.doc.markers.len() + 1);
        if self.doc.markers.iter().any(|m| m.t == t) {
            self.edit(cx, |d| d.markers.retain(|m| m.t != t));
        } else {
            self.edit(cx, |d| _ = d.marker(t, c, &n));
        }
    }

    /// J K L e il riproduttore: velocità `s` (1 normale, con l'audio).
    pub(super) fn shuttle(&mut self, cx: &mut Ctx, s: i32) {
        self.stop(cx);
        self.ps.shuttle = s;
        if s == 0 {
            return;
        }
        if s == 1 && self.ps.mon == Mon::Program {
            self.toggle(cx);
        } else {
            self.playing = Some(cx.now_ms);
        }
    }

    /// Avanza la riproduzione Pro (sorgente o a velocità diverse da 1); vero se l'ha fatto.
    pub(super) fn ptick(&mut self, cx: &mut Ctx, dt: u32) -> bool {
        if !self.pro || (self.ps.shuttle == 1 && self.ps.mon == Mon::Program) || self.ps.shuttle == 0 {
            return false;
        }
        let d = dt as i64 * self.ps.shuttle as i64;
        let (h, len) = if self.ps.mon == Mon::Source { (self.ps.src_head, self.ps.src_len) } else { (self.head, self.doc.ms()) };
        let n = (h as i64 + d).clamp(0, len as i64) as u32;
        *self.mon_head(self.ps.mon) = n;
        if n == 0 || n >= len {
            self.ps.shuttle = 0;
            self.stop(cx);
        }
        true
    }

    pub(super) fn pkey(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let mon = self.ps.mon;
        match k {
            Key::Left | Key::Right if mon == Mon::Source && !m.cmd() => {
                // un fotogramma nel visore sorgente
                let d = 1000 / mp::FPS;
                let h = self.ps.src_head;
                self.ps.src_head = if k == Key::Left { h.saturating_sub(d) } else { (h + d).min(self.ps.src_len) };
            }
            Key::Char('j' | 'J') => {
                let s = self.ps.shuttle;
                self.shuttle(cx, if s >= 0 { -1 } else { (s * 2).max(-8) });
            }
            Key::Char('k' | 'K') => {
                self.ps.shuttle = 0;
                self.stop(cx);
            }
            Key::Char('l' | 'L') => {
                let s = self.ps.shuttle;
                self.shuttle(cx, if s <= 0 { 1 } else { (s * 2).min(8) });
            }
            Key::Char(' ') if mon == Mon::Source => {
                let s = if self.playing.is_some() { 0 } else { 1 };
                self.shuttle(cx, s);
            }
            Key::Char('i' | 'I') if !m.cmd() => self.mark(mon, false),
            Key::Char('o' | 'O') if !m.cmd() => self.mark(mon, true),
            Key::Char('x' | 'X') if !m.cmd() && m.alt => {
                (self.ps.src_in, self.ps.src_out, self.ps.rec_in, self.ps.rec_out) = (None, None, None, None);
            }
            Key::Char('m' | 'M') if !m.cmd() => self.add_marker(cx),
            Key::Char('q' | 'Q') if !m.cmd() && self.pick.is_none() => {
                // Q: dalla sorgente alla linea del tempo e ritorno
                self.ps.mon = if mon == Mon::Source { Mon::Program } else { Mon::Source };
            }
            Key::Char('a' | 'A') if !m.cmd() => self.ps.tool = PTool::Select,
            Key::Char('t' | 'T') if !m.cmd() => self.ps.tool = PTool::Trim,
            Key::Char('y' | 'Y') if !m.cmd() => self.ps.tool = PTool::Slip,
            Key::Char('u' | 'U') if !m.cmd() => self.ps.tool = PTool::Slide,
            Key::Char('b' | 'B') if !m.cmd() => self.ps.tool = PTool::Blade,
            Key::Char('n' | 'N') if !m.cmd() => self.ps.snap = !self.ps.snap,
            Key::Char('g' | 'G') if m.alt && m.cmd() => self.compound(cx),
            Key::Char('e' | 'E') if m.cmd() && m.shift => self.pclick(cx, PHit::Start, 0, 0, 1, m),
            Key::F(9) => self.edit_from_source(cx, 0),
            Key::F(10) => self.edit_from_source(cx, 1),
            Key::F(11) => self.edit_from_source(cx, 2),
            Key::F(12) => self.edit_from_source(cx, 3),
            Key::Char('w' | 'W' | 'd' | 'D' | 'e' | 'E') if !m.cmd() && self.ps.src.is_some() && self.pick.is_none() => {
                let how = match k {
                    Key::Char('w' | 'W') => 0,
                    Key::Char('d' | 'D') => 1,
                    _ => 3,
                };
                self.edit_from_source(cx, how);
            }
            Key::Char('r' | 'R') if m.shift && !m.cmd() => self.edit_from_source(cx, 2),
            Key::Char(c @ '1'..='9') if !m.cmd() => {
                // multicamera: taglia all'angolo
                self.pclick(cx, PHit::Angle(c as u8 - b'1'), 0, 0, 1, m);
            }
            Key::Delete | Key::Backspace if m.shift => {
                // cancella e chiudi il buco (con entrata e uscita: l'intervallo)
                if let (Some(a), Some(b)) = (self.ps.rec_in, self.ps.rec_out) {
                    self.edit(cx, |d| d.remove_range(a, b, true));
                    (self.ps.rec_in, self.ps.rec_out) = (None, None);
                } else {
                    return false;
                }
            }
            Key::Delete | Key::Backspace if !self.ps.linked => {
                // senza selezione collegata: la clip se ne va, ciò che vi è collegato resta
                if let Sel::Clip(i) = self.sel {
                    self.edit(cx, |d| {
                        let s = d.starts();
                        let id = d.clips[i].id;
                        let keep: Vec<(u8, usize, u32)> = (0..d.overs.len())
                            .filter(|&k| d.overs[k].anchor == id)
                            .map(|k| (0, k, s[i] + d.overs[k].off))
                            .chain((0..d.titles.len()).filter(|&k| d.titles[k].anchor == id).map(|k| (1, k, s[i] + d.titles[k].off)))
                            .chain((0..d.sounds.len()).filter(|&k| d.sounds[k].anchor == id).map(|k| (2, k, s[i] + d.sounds[k].off)))
                            .collect();
                        for &(w, k, _) in &keep {
                            match w {
                                0 => d.overs[k].anchor = u32::MAX,
                                1 => d.titles[k].anchor = u32::MAX,
                                _ => d.sounds[k].anchor = u32::MAX,
                            }
                        }
                        d.remove(i);
                        for (w, k, t) in keep {
                            let (a, o) = d.anchor(t.min(d.ms().saturating_sub(1)));
                            match w {
                                0 => (d.overs[k].anchor, d.overs[k].off) = (a, o),
                                1 => (d.titles[k].anchor, d.titles[k].off) = (a, o),
                                _ => (d.sounds[k].anchor, d.sounds[k].off) = (a, o),
                            }
                        }
                    });
                    self.sel = Sel::None;
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    /// Campi di testo Pro: 50 codice di tempo, 51 parola chiave.
    pub(super) fn pfield(&mut self, cx: &mut Ctx, f: u8, enter: bool) {
        if !enter {
            return;
        }
        let v = self.field.text.trim().to_string();
        match f {
            50 => {
                // +1012 / -1012: relativo, come nei programmi pro
                let (sign, rest) = match v.as_bytes().first() {
                    Some(b'+') => (1, &v[1..]),
                    Some(b'-') => (-1, &v[1..]),
                    _ => (0, v.as_str()),
                };
                if let Some(t) = mp::parse_tc(rest) {
                    let base = if self.ps.mon == Mon::Source { self.ps.src_head } else { self.head } as i64;
                    let len = if self.ps.mon == Mon::Source { self.ps.src_len } else { self.doc.ms() };
                    let n = if sign == 0 { t as i64 } else { base + sign * t as i64 };
                    *self.mon_head(self.ps.mon) = n.clamp(0, len as i64) as u32;
                }
            }
            51 => {
                if let (Some(s), false) = (self.ps.pool.clone(), v.is_empty()) {
                    let kw: String = v.chars().filter(|c| !matches!(c, ',' | '\t')).collect();
                    self.edit(cx, |d| {
                        let a = d.asset_mut(&s);
                        if !a.kw.contains(&kw) {
                            a.kw.push(kw);
                        }
                    });
                }
            }
            _ => {}
        }
    }

    /// Comandi testuali (per i test e le anteprime): `pro`, `semplice`, `pagina:<nome>`,
    /// `tracce`, `intervallo`, `preset:<chiave>`, `sorgente:<file>` (carica il visore sorgente; lunghezza da `info`, se c'è).
    pub(super) fn pgoto(&mut self, what: &str) {
        match what.split_once(':') {
            None if what == "pro" || what == "semplice" => self.pro = what == "pro",
            None if what == "tracce" => self.ps.tracks = !self.ps.tracks,
            None if what == "intervallo" => self.ps.io = !self.ps.io,
            Some(("pagina", n)) => {
                if let Some(pg) = PAGES.iter().find(|p| p.1.eq_ignore_ascii_case(n)) {
                    self.ps.page = pg.0;
                }
            }
            Some(("preset", k)) => {
                if let Some(i) = export::PRESETS.iter().position(|p| p.key == k) {
                    self.ps.preset = i;
                }
            }
            Some(("sorgente", src)) => {
                self.ps.src = Some(src.into());
                self.ps.src_len = 4000;
                (self.ps.src_head, self.ps.src_in, self.ps.src_out) = (0, None, None);
                self.ps.mon = Mon::Source;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ sequenze annidate

    pub(super) fn compound(&mut self, cx: &mut Ctx) {
        let Sel::Clip(i) = self.sel else { return };
        // con entrata e uscita sulla linea del tempo: tutte le clip nell'intervallo
        let (a, b) = match (self.ps.rec_in, self.ps.rec_out) {
            (Some(x), Some(y)) if y > x => (self.doc.at(x).map_or(i, |v| v.0), self.doc.at(y.saturating_sub(1)).map_or(i, |v| v.0)),
            _ => (i, i),
        };
        let mut d = self.doc.clone();
        d.snap();
        if let Ok(k) = d.compound(a, b, "Clip composta") {
            self.doc = d;
            self.sel = Sel::Clip(k);
            self.fix();
            self.save(cx.fs);
        }
    }

    /// Entra nella sequenza annidata della clip `i`.
    pub(super) fn enter(&mut self, cx: &mut Ctx, i: usize) {
        let Some(name) = self.doc.clips.get(i).and_then(|c| c.src.strip_prefix("seq:")).map(String::from) else { return };
        let Some(inner) = self.doc.seq(&name).cloned() else { return };
        self.stop(cx);
        let parent = core::mem::replace(&mut self.doc, inner);
        self.ps.stack.push((name, parent));
        (self.sel, self.head, self.scroll) = (Sel::None, 0, 0);
        self.rev = self.rev.wrapping_add(1);
    }
    pub(super) fn exit(&mut self, cx: &mut Ctx) {
        let full = self.root();
        let Some((name, mut parent)) = self.ps.stack.pop() else { return };
        self.stop(cx);
        // il genitore riprende la sequenza aggiornata (e la durata della sua clip)
        let mut cur = core::mem::take(&mut self.doc);
        cur.hist = Default::default();
        let len = cur.ms().max(1);
        for c in parent.clips.iter_mut().filter(|c| c.src == format!("seq:{name}")) {
            c.to = c.to.min(len).max(c.from + 1);
        }
        if let Some(s) = parent.seqs.iter_mut().find(|s| s.0 == name) {
            s.1 = cur;
        }
        self.doc = parent;
        (self.sel, self.head) = (Sel::None, 0);
        self.rev = self.rev.wrapping_add(1);
        let _ = full;
        self.save(cx.fs);
    }

    // ------------------------------------------------------------ coda di esportazione

    fn enqueue(&mut self, cx: &mut Ctx) {
        if self.doc.clips.is_empty() {
            return;
        }
        let pr = &export::PRESETS[self.ps.preset.min(export::PRESETS.len() - 1)];
        let mut o = pr.options();
        if self.ps.io {
            (o.from, o.to) = (self.ps.rec_in.unwrap_or(0), self.ps.rec_out.unwrap_or(0));
        }
        let doc = self.root();
        let base = if doc.name.is_empty() { String::from("Filmato") } else { doc.name.clone() };
        let name = if pr.ext().is_empty() { cx.fs.free_name(cx.fs.movies, &format!("{base} PNG")) } else { cx.fs.free_name(cx.fs.movies, &format!("{base}.{}", pr.ext())) };
        let ex = export::Exporter::new(&doc, o);
        self.ps.queue.push(Job { name, label: pr.label.into(), doc, ex: Some(alloc::boxed::Box::new(ex)), state: 0, msg: String::new(), proxy: false });
    }

    fn enqueue_proxy(&mut self, cx: &mut Ctx, src: &str) {
        let len = self.src(cx.fs).info_of(src).unwrap_or(0);
        if len == 0 {
            return;
        }
        let doc = export::proxy_project(src, len);
        let ex = export::Exporter::new(&doc, export::proxy_options());
        self.ps.queue.push(Job { name: export::proxy_name(src), label: String::from("Proxy 480×270"), doc, ex: Some(alloc::boxed::Box::new(ex)), state: 0, msg: String::new(), proxy: true });
        self.ps.running = true;
    }

    /// Un passo della coda: qualche fotogramma del primo lavoro in corso.
    pub(super) fn run_queue(&mut self, cx: &mut Ctx) -> bool {
        if !self.ps.running {
            return false;
        }
        let Some(k) = self.ps.queue.iter().position(|j| j.state < 2) else {
            self.ps.running = false;
            return true;
        };
        let mut job = core::mem::replace(&mut self.ps.queue[k], Job { name: String::new(), label: String::new(), doc: Project::default(), ex: None, state: 3, msg: String::new(), proxy: false });
        job.state = 1;
        let mut done = false;
        if let Some(ex) = job.ex.as_mut() {
            for _ in 0..3 {
                match ex.step(&job.doc, &mut self.src(cx.fs)) {
                    Ok(true) => {
                        done = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        (job.state, job.msg) = (3, e);
                        break;
                    }
                }
            }
        }
        if done {
            let ex = job.ex.take().unwrap();
            match ex.output(&job.doc, &mut self.src(cx.fs)) {
                Ok(files) => {
                    let mut size = 0u64;
                    if files.len() > 1 || files.first().is_some_and(|f| f.0.ends_with(".png")) {
                        // sequenza: una cartella
                        let dir = cx.fs.add(cx.fs.movies, &job.name, Kind::Folder, 0, cx.now_min);
                        for (n, b) in files {
                            size += b.len() as u64;
                            let l = b.len() as u64;
                            cx.fs.add(dir, &n, Kind::Blob(b), l, cx.now_min);
                        }
                    } else if let Some((_, b)) = files.into_iter().next() {
                        size = b.len() as u64;
                        cx.fs.add(cx.fs.movies, &job.name, Kind::Blob(b), size, cx.now_min);
                    }
                    (job.state, job.msg) = (2, format!("fatto · {}", crate::fs::human_size(size)));
                    if job.proxy {
                        self.movies.clear();
                    }
                }
                Err(e) => (job.state, job.msg) = (3, e),
            }
        }
        self.ps.queue[k] = job;
        true
    }
}

fn doc_src(d: &Project, k: usize) -> String {
    d.clips.get(k).map_or_else(String::new, |c| c.src.clone())
}
