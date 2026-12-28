//! Le versioni di un documento sul filo del tempo (bibbia, «Il linguaggio delle app»): prende il posto dell'app nel
//! suo foglio e fa vedere com'era, senza cambiare niente. Dal filo si sceglie quando; «Confronta» mette le due
//! versioni accanto; si riporta tutto o un pezzo. Con un altro documento al posto del filo è il Confronto fra due file.
use super::confronto::{righe, Confronto};
use crate::app::{App, AppKind, Chiede, Ctx, Cursor, Menu, MenuItem, Req};
use crate::config::Forma;
use crate::desk::Desk;
use crate::fs::{date_of, date_str, Fs, Id, Kind, MONTHS};
use crate::geom::{fade, Rect};
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui::{self, Peso};
use alloc::{borrow::ToOwned, boxed::Box, format, string::String, vec, vec::Vec};

const PRIMA: u16 = 990;
const DOPO: u16 = 991;
const CONFRONTA: u16 = 992;
const RIPORTA: u16 = 993;
const ESCI: u16 = 994;
const PEZZO: u16 = 995;

pub struct Versioni {
    f: Id,
    /// L'app del foglio com'era quando si è aperto il filo: torna al suo posto alla fine.
    adesso: Box<dyn App>,
    /// L'altro documento, se si confrontano due file.
    altro: Option<Id>,
    /// Quelle ritrovate nelle copie automatiche del disco: sul filo finché si guarda.
    prestate: Vec<(Id, u32, Kind)>,
    /// Le versioni dalla più vecchia: posto fra i sigilli e minuti.
    punti: Vec<(usize, u32)>,
    /// Quella che si guarda; oltre l'ultima è adesso.
    qui: usize,
    /// Il documento com'era, nella sua app; `None` se si guarda come testo.
    vista: Option<Box<dyn App>>,
    c: Confronto,
    /// Le due versioni si possono mettere accanto; sono diverse.
    si_confronta: bool,
    diversa: bool,
    confronta: bool,
    /// Il documento è cambiato da quando si è aperto il filo: l'app si rifà.
    cambiato: bool,
    fine: bool,
    filo: Rect,
    posti: Vec<i32>,
    tasti: Vec<(Rect, u16)>,
    tira: bool,
}

/// Il contenuto di un documento sul disco, se è fra quelli che ci stanno.
pub fn sul_disco(fs: &Fs, store: Option<crate::app::OfficeStore>, f: Id) -> bool {
    let n = fs.node(f);
    let b = match &n.kind {
        Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => t.as_bytes(),
        Kind::Office(b) => b,
        _ => return true,
    };
    let suo = [".txt", ".hdoc", ".md", ".csv", ".xlsx", ".docx", ".odt", ".pptx"].iter().any(|e| n.name.ends_with(e));
    match (store, fs.rel(fs.docs, f)) {
        (Some(w), Some(nome)) if suo => w(&nome, b, true),
        _ => true,
    }
}

impl Versioni {
    /// Il filo del documento `f`, aperto in `adesso`; con `altro`, il confronto fra i due.
    pub fn new(adesso: Box<dyn App>, f: Id, altro: Option<Id>, prestate: Vec<(Id, u32, Kind)>, fs: &mut Fs) -> Versioni {
        let mut v = Versioni {
            f,
            adesso,
            altro,
            prestate,
            punti: Vec::new(),
            qui: 0,
            vista: None,
            c: Confronto::default(),
            si_confronta: false,
            diversa: false,
            confronta: altro.is_some(),
            cambiato: false,
            fine: false,
            filo: Rect::default(),
            posti: Vec::new(),
            tasti: Vec::new(),
            tira: false,
        };
        v.rileggi(fs);
        // Si comincia dall'ultima versione diversa da com'è adesso.
        let ora = &fs.node(f).kind;
        let k = v.punti.iter().rposition(|p| fs.seals[p.0].2 != *ora).unwrap_or(v.punti.len());
        v.scegli(fs, k);
        v.fine = altro.is_some() && !v.si_confronta;
        v
    }

    fn rileggi(&mut self, fs: &Fs) {
        self.punti = fs.seals_of(self.f);
        self.punti.reverse();
    }

    fn scegli(&mut self, fs: &mut Fs, k: usize) {
        self.qui = k.min(self.punti.len());
        let sigillo = self.punti.get(self.qui).map(|p| p.0);
        let (f, app) = (self.f, self.adesso.kind());
        let n = fs.node(f);
        let (era, nome) = match (self.altro.and_then(|a| fs.get(a)), sigillo) {
            (Some(a), _) => (&a.kind, &a.name),
            (None, Some(s)) => (&fs.seals[s].2, &n.name),
            _ => (&n.kind, &n.name),
        };
        self.diversa = *era != n.kind;
        self.si_confronta = self.c.metti(righe(era, nome), righe(&n.kind, &n.name));
        self.confronta &= self.si_confronta;
        // Testo gira fuori dal sistema e il file se lo legge da sé, dopo: il suo si guarda come righe.
        let come_testo = self.altro.is_some() || app == AppKind::Editor && self.si_confronta;
        self.vista = sigillo.filter(|_| !come_testo).and_then(|s| fs.com_era(s, |fs| Desk::make_app(app, Some(f), fs)));
        // Senza il cursore: qui non si scrive.
        if let Some(v) = &mut self.vista {
            v.cerca_su(true);
        }
        if sigillo.is_none() {
            self.rinnova(fs);
        }
    }

    /// L'app di adesso, riletta se intanto il documento è cambiato.
    fn rinnova(&mut self, fs: &Fs) {
        if core::mem::take(&mut self.cambiato) {
            self.adesso = Desk::make_app(self.adesso.kind(), Some(self.f), fs);
        }
    }

    fn esci(&mut self, fs: &mut Fs) {
        fs.togli_sigilli(&self.prestate);
        self.rinnova(fs);
        self.fine = true;
    }

    fn metti(&mut self, cx: &mut Ctx, k: Kind) {
        cx.fs.metti(self.f, k, cx.now_min);
        self.cambiato = true;
        if !sul_disco(cx.fs, cx.office_store, self.f) {
            let app = self.kind();
            cx.reqs.push(Req::Notify { app, title: app.name().into(), body: "Ripristinato solo in questa sessione: il disco non risponde.".into() });
        }
    }

    /// Com'era adesso resta fra le versioni: si torna sempre indietro.
    fn sigilla(&mut self, cx: &mut Ctx) {
        let scelta = self.punti.get(self.qui).map(|p| cx.fs.seals[p.0].clone());
        if cx.fs.seal(self.f, cx.now_min) {
            self.rileggi(cx.fs);
            if let Some(s) = scelta {
                self.qui = self.punti.iter().position(|p| cx.fs.seals[p.0] == s).unwrap_or(0);
            }
        }
    }

    fn fai(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            PRIMA if self.altro.is_none() => self.scegli(cx.fs, self.qui.saturating_sub(1)),
            DOPO if self.altro.is_none() => self.scegli(cx.fs, self.qui + 1),
            CONFRONTA if self.si_confronta && self.diversa && self.altro.is_none() => {
                self.confronta = !self.confronta;
                (self.c.qui, self.c.giu) = (0, 0);
                self.c.passa(0);
            }
            PEZZO if self.confronta => {
                if let Some(k) = self.c.riporta(self.c.qui, &cx.fs.node(self.f).kind) {
                    self.sigilla(cx);
                    self.metti(cx, k);
                    self.scegli(cx.fs, self.qui);
                    cx.reqs.push(Req::Eco(tr("Riportato: com'era prima resta fra le versioni").into()));
                }
            }
            RIPORTA if self.diversa && self.altro.is_none() => {
                let Some(&(s, at)) = self.punti.get(self.qui) else { return };
                let k = cx.fs.seals[s].2.clone();
                self.sigilla(cx);
                self.metti(cx, k);
                let (.., h, m) = date_of(at);
                cx.reqs.push(Req::Eco(format!("{} {h:02}:{m:02}", tr("Tornato al sigillo delle"))));
                self.esci(cx.fs);
            }
            ESCI => self.esci(cx.fs),
            _ => {}
        }
    }

    /// Dove sta ogni punto lungo `w`: metà a passo uguale e metà secondo il tempo, così due versioni vicine non si
    /// toccano e una pausa lunga si vede.
    fn lungo(&self, w: i32, ora: u32) -> Vec<i32> {
        let n = self.punti.len() as i64;
        let t0 = self.punti.first().map_or(ora, |p| p.1);
        let durata = ora.saturating_sub(t0).max(1) as i64;
        let tempi = self.punti.iter().map(|p| p.1.saturating_sub(t0) as i64).chain([durata]);
        tempi.enumerate().map(|(i, t)| (w as i64 * (i as i64 * durata + t.min(durata) * n) / (2 * n.max(1) * durata)) as i32).collect()
    }

    /// La striscia sotto: quando, quanto è diversa, il filo e che cosa farne.
    fn striscia(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, stretta: bool, breve: i32) {
        let th = *cx.th;
        p.fill(r, th.toolbar);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        self.tasti.clear();
        let m = if stretta { 14 } else { 20 };
        let bh = th.fs * 32 / 13;
        let riga = if stretta { Rect::new(r.x, r.y + 8, r.w, bh) } else { r };
        // Da destra: la ×, il comando principale, l'altro.
        let mut x = r.r() - m - 28;
        let via = Rect::new(x, riga.cy() - 14, 28, 28);
        ui::icon_button(p, cx.icons, via, Sym::Close, false, &th);
        p.nome(via, &format!("{} · {}", tr("Chiudi"), tr("Esc")));
        self.tasti.push((via, ESCI));
        x -= 8;
        let versione = self.punti.get(self.qui).copied();
        if versione.is_some() && self.diversa {
            let secondo = self.si_confronta.then_some((if self.confronta { "Com'era" } else { "Confronta" }, CONFRONTA, Peso::Normale));
            for (l, id, peso) in [Some((if self.confronta { "Riporta tutto" } else { "Riporta qui" }, RIPORTA, Peso::Principale)), secondo].into_iter().flatten() {
                let w = p.text_w_ex(th.fs, l, Face::Ui, Weight::Bold) + if stretta { 24 } else { 32 };
                if x - w < r.x + m + if stretta { 60 } else { breve + 140 } {
                    continue;
                }
                x -= w;
                let b = Rect::new(x, riga.cy() - bh / 2, w, bh);
                ui::tasto(p, b, l, peso, false, &th);
                self.tasti.push((b, id));
                x -= 8;
            }
        }
        let quando = versione.map_or_else(|| tr("Adesso").into(), |v| date_str(v.1, cx.now_min));
        let sotto = match versione {
            None => say("% versioni", "% versions").replace('%', &format!("{}", self.punti.len())),
            _ if self.si_confronta => self.c.quante(),
            _ => tr(if self.diversa { "Diversa da adesso" } else { "Uguale ad adesso" }).into(),
        };
        let largo = if stretta { x - r.x - m } else { breve.min(x - r.x - m) };
        let ty = riga.cy() - (th.fs + th.fs_small + 5) / 2;
        p.text_fit(r.x + m, ty, th.fs, &quando, th.text, largo, Weight::Bold);
        p.text_fit(r.x + m, ty + th.fs + 5, th.fs_small, &sotto, th.text2, largo, Weight::Regular);
        self.filo = if stretta { Rect::new(r.x + m + 6, riga.b() + 4, r.w - 2 * m - 12, r.b() - riga.b() - 6) } else { Rect::new(r.x + m + breve + 22, r.y, x - r.x - m - breve - 50, r.h) };
        let f = self.filo;
        self.posti.clear();
        if f.w < 60 {
            return;
        }
        let y = f.cy() - 7;
        self.posti = self.lungo(f.w, cx.now_min).into_iter().map(|q| f.x + q).collect();
        let n = self.punti.len();
        p.fill(Rect::new(f.x, y, f.w, 2), th.sep);
        let scelto = self.posti[self.qui];
        // Da qui ad adesso: quel che si perderebbe tornando qui.
        p.fill(Rect::new(scelto, y, self.posti[n] - scelto, 2), fade(th.accent, 110));
        let mut libero = i32::MAX;
        for i in (0..=n).rev() {
            let (px, qui) = (self.posti[i], i == self.qui);
            let c = if i == n { th.green } else { th.accent };
            let caldo = p.tocco(Rect::new(px - 8, f.y, 16, f.h)) > 0;
            if qui {
                p.circle(px, y + 1, 11, fade(c, 60));
            }
            p.circle(px, y + 1, if qui || i == n { 6 } else if caldo { 5 } else { 4 }, if qui || i == n || caldo { c } else { th.text3 });
            // L'ora sotto il punto, o il giorno se non è oggi, dove c'è posto.
            let s = match self.punti.get(i) {
                None => tr("Adesso").to_owned(),
                Some(v) => {
                    let ((d, m, a, h, mi), oggi) = (date_of(v.1), date_of(cx.now_min));
                    if (d, m, a) == (oggi.0, oggi.1, oggi.2) { format!("{h:02}:{mi:02}") } else { format!("{d} {}", tr(MONTHS[m as usize % 12])) }
                }
            };
            let w = p.text_w(th.fs_small, &s);
            let tx = (px - w / 2).clamp(r.x + 4, r.r() - w - 4);
            if tx + w + 10 <= libero {
                p.text(tx, y + 14, th.fs_small, &s, if qui { th.text } else { th.text3 });
                libero = tx;
            }
        }
    }

    /// I nomi sopra le due colonne.
    fn testata(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, th.toolbar);
        p.fill(Rect::new(r.x, r.b() - 1, r.w, 1), th.sep);
        let (era, ora) = match self.altro.filter(|&a| cx.fs.exists(a)) {
            Some(a) => (cx.fs.display_name(a), cx.fs.display_name(self.f)),
            None => (self.punti.get(self.qui).map_or(String::new(), |v| date_str(v.1, cx.now_min)), tr("Adesso").into()),
        };
        let (y, m) = (r.cy() - th.fs / 2 - 1, r.x + r.w / 2);
        let mut fine = r.r() - 14;
        if self.altro.is_some() {
            self.tasti.clear();
            let via = Rect::new(fine - 26, r.cy() - 13, 26, 26);
            ui::icon_button(p, cx.icons, via, Sym::Close, false, &th);
            p.nome(via, &format!("{} · {}", tr("Chiudi"), tr("Esc")));
            self.tasti.push((via, ESCI));
            let q = self.c.quante();
            let w = p.text_w(th.fs_small, &q);
            fine = via.x - 10;
            if fine - w > m + 120 {
                p.text(fine - w, y + 1, th.fs_small, &q, th.text2);
                fine -= w + 12;
            }
        }
        for (x, s, c, fino) in [(r.x + 16, &era, th.red, m), (m + 12, &ora, th.green, fine)] {
            p.circle(x + 4, r.cy(), 4, c);
            p.text_fit(x + 16, y, th.fs, s, th.text, fino - x - 24, Weight::Bold);
        }
    }

    fn dal_filo(&mut self, cx: &mut Ctx, x: i32) {
        if let Some(k) = (0..self.posti.len()).min_by_key(|&k| self.posti[k].abs_diff(x)).filter(|&k| k != self.qui) {
            self.scegli(cx.fs, k);
        }
    }

    /// Dove stanno i punti, i tasti e i «Riporta» dei pezzi, per le prove.
    pub fn posti(&self) -> (Rect, &[i32], &[(Rect, u16)], &[(Rect, usize)]) {
        (self.filo, &self.posti, &self.tasti, self.c.tondi())
    }
}

impl App for Versioni {
    fn kind(&self) -> AppKind {
        self.adesso.kind()
    }
    fn title(&self, fs: &Fs) -> String {
        self.adesso.title(fs)
    }
    fn size(&self) -> (i32, i32) {
        self.adesso.size()
    }
    fn min_size(&self) -> (i32, i32) {
        self.adesso.min_size()
    }
    fn chiede(&mut self) -> Option<Chiede> {
        if !core::mem::take(&mut self.fine) {
            return None;
        }
        let vuoto = Box::new(super::about::About::new());
        Some(Chiede::Diventa(core::mem::replace(&mut self.adesso, vuoto), Some(self.f)))
    }
    /// Il documento è già salvato: qui si guarda.
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        Some(self.f).filter(|&f| cx.fs.exists(f))
    }
    fn riga_su(&mut self, su: bool, dx: i32) {
        self.adesso.riga_su(su, dx);
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        !m.sup && !m.cmd() && matches!(k, Key::Esc | Key::Enter)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        let dito = matches!(cx.forma, Forma::Telefono | Forma::Tablet);
        // Dove è basso (una console) resta una riga sola: il filo conta più di «Confronta», che ha il suo tasto.
        let basso = r.h < 300 && r.w >= 440;
        let stretta = r.w < 600 && !basso;
        let mut su = r;
        if self.altro.is_none() {
            let (sotto, s) = r.split_bottom(if stretta { th.fs * 32 / 13 + 56 } else if basso { 56 } else { 76 });
            self.striscia(cx, p, sotto, stretta, if basso { 100 } else { 170 });
            su = s;
        }
        if self.confronta {
            let (t, sotto) = su.split_top(th.fs * 34 / 13);
            self.testata(cx, p, t);
            if self.c.pezzi.is_empty() {
                ui::vuoto(p, cx.icons, sotto, Sym::Check, "Niente di diverso", "Le due versioni sono uguali.", None, &th);
                return;
            }
            return self.c.draw(p, cx.icons, sotto, &th, false, dito);
        }
        let app = match &mut self.vista {
            Some(v) => v,
            None if self.qui == self.punti.len() => &mut self.adesso,
            None => return self.c.draw(p, cx.icons, su, &th, true, dito),
        };
        // Qui si guarda: la riga degli strumenti resta sopra, fuori dal foglio.
        let su_di = if app.has_toolbar() { 0 } else { app.riga(p, &th).map_or(0, |v| v[4]) };
        let old = p.clip_to(su);
        app.draw(cx, p, Rect::new(su.x, su.y - su_di, su.w, su.h + su_di), false);
        p.restore(old);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if let Some(&(_, id)) = self.tasti.iter().find(|t| t.0.contains(x, y)) {
            return self.fai(cx, id);
        }
        if self.altro.is_none() && self.filo.inset(-8).contains(x, y) {
            self.tira = true;
            return self.dal_filo(cx, x);
        }
        if self.confronta || self.vista.is_none() && self.qui < self.punti.len() {
            if let Some(k) = self.c.premi(x, y) {
                self.c.qui = k;
                self.fai(cx, PEZZO);
            }
        } else if self.qui == self.punti.len() && y < self.filo.y {
            // Toccare il documento di adesso è tornare a scriverci.
            self.esci(cx.fs);
        }
    }
    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        if self.tira {
            self.dal_filo(cx, x);
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.tira = false;
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Arrow
    }
    fn wheel(&mut self, cx: &mut Ctx, x: i32, y: i32, d: i32) {
        match (&mut self.vista, self.confronta) {
            (Some(v), false) => v.wheel(cx, x, y, d),
            (None, false) if self.qui == self.punti.len() => self.adesso.wheel(cx, x, y, d),
            _ => self.c.scorri(-d * 40),
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() || m.alt {
            return false;
        }
        let righe = self.confronta || self.vista.is_none() && self.qui < self.punti.len();
        match k {
            Key::Left => self.fai(cx, PRIMA),
            Key::Right => self.fai(cx, DOPO),
            Key::Enter if self.confronta => self.fai(cx, PEZZO),
            Key::Enter if self.qui == self.punti.len() => self.esci(cx.fs),
            Key::Enter => self.fai(cx, RIPORTA),
            Key::Char('c' | 'C' | ' ') => self.fai(cx, CONFRONTA),
            Key::Esc => self.esci(cx.fs),
            Key::Up | Key::Down if self.confronta => self.c.passa(if k == Key::Up { -1 } else { 1 }),
            Key::Up | Key::Down if righe => self.c.scorri(if k == Key::Up { -60 } else { 60 }),
            Key::PgUp | Key::PgDn if righe => self.c.scorri(self.c.pagina() * if k == Key::PgUp { -1 } else { 1 }),
            Key::Home | Key::End if righe => self.c.scorri(if k == Key::Home { i32::MIN / 2 } else { i32::MAX / 2 }),
            Key::Up | Key::Down | Key::PgUp | Key::PgDn => {
                let d = if matches!(k, Key::Up | Key::PgUp) { 1 } else { -1 } * if matches!(k, Key::Up | Key::Down) { 2 } else { 10 };
                let (x, y) = (self.filo.cx(), self.filo.y - 60);
                self.wheel(cx, x, y, d);
            }
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let v = |l: &str, k: &'static str, id: u16, s: Sym, si: bool| MenuItem::new(l, k, id).sym(s).enabled(si);
        let (n, filo) = (self.punti.len(), self.altro.is_none());
        let mut o = Vec::new();
        if filo {
            o.push(v("Versione prima", "←", PRIMA, Sym::Back, self.qui > 0));
            o.push(v("Versione dopo", "→", DOPO, Sym::Forward, self.qui < n));
            o.push(v(if self.confronta { "Com'era" } else { "Confronta" }, "C", CONFRONTA, Sym::Split, self.si_confronta && self.diversa));
            o.push(v(if self.confronta { "Riporta tutto" } else { "Riporta qui" }, if self.confronta { "" } else { "Invio" }, RIPORTA, Sym::Undo, self.diversa && self.qui < n));
        }
        if self.confronta {
            o.push(v("Riporta questo pezzo", "Invio", PEZZO, Sym::Undo, self.c.si_riporta() && !self.c.pezzi.is_empty()));
        }
        o.push(v(if filo { "Lascia le versioni" } else { "Lascia il confronto" }, "Esc", ESCI, Sym::Close, true));
        vec![(if filo { "Versioni" } else { "Confronto" }.into(), o)]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.fai(cx, id);
    }
}
