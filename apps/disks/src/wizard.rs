//! «Installa HaikuOS»: procedura guidata a schermo intero, come Ubuntu (benvenuto, disco,
//! conferma, avanzamento, fine). Solo stato e disegno: la scrittura è `install::install`.
use crate::prelude::*;

use crate::app::Disk;
use crate::draw::{button, centered, disk_icon, text_in};
use crate::layout::Screen;
use crate::install::{self, Mode, Setup};
use crate::ops::human;
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

/// Disco minimo: 256 MiB di EFI + un pool Kintsugi utile.
pub const MIN_BYTES: u64 = 2 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Disk,
    /// Come partizionare (`MODES`).
    Layout,
    /// Istruzioni per il partizionamento manuale con Dischi.
    Manual,
    /// Lingua e primo utente.
    User,
    Confirm,
    /// Passo concluso dell'installazione (0..=4).
    Work(u8),
    Done,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Next,
    Back,
    Pick(usize),
    /// Riga di `MODES`.
    Layout(usize),
    /// Riga di «Tu»: 0 lingua, 1 nome, 2 password, 3 ripetila.
    Field(usize),
    Char(char),
    Erase,
    Tab,
    /// Cursore dello spazio da prendere a un altro sistema (−1 meno, +1 più).
    Take(i32),
    /// Mostra i file dell'HaikuOS che c'è già sul computer.
    Recover,
}

/// Cosa chiede la procedura al sistema.
#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
    Install(usize, Mode, Setup, u64),
    Quit,
    Reboot,
    Recover,
}

pub struct Wizard {
    pub step: Step,
    pub disks: Vec<Disk>,
    pub sel: Option<usize>,
    /// Riga scelta di `MODES`.
    pub lay: Option<usize>,
    pub user: Setup,
    /// Ripetizione della password.
    pub again: String,
    /// Campo di testo attivo (1..=3).
    pub field: usize,
    /// Settori da togliere a un altro sistema (0 = il solito, `Shrink::default_take`).
    pub take: u64,
    /// Modello dell'IA, se la chiavetta ne ha più di uno: (medio scelto, medio consigliato per questo computer).
    pub ia: Option<(bool, bool)>,
    /// Il disco nasce cifrato; `None` se questo sistema non saprebbe aprirlo all'avvio.
    pub cifra: Option<bool>,
    /// La chiave di recupero del disco cifrato: la mette chi installa, si vede alla fine.
    pub chiave: Option<String>,
    /// Sul computer c'è già un HaikuOS, e questo sistema sa mostrarne i file.
    pub recupera: bool,
}

/// Le righe di «Tu» oltre a lingua, nome e password.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Voce {
    Cifra,
    Ia,
}

/// Schemi di partizionamento; `None` = manuale (si prepara da soli con Dischi).
pub const MODES: [(Option<Mode>, &str); 4] = [
    (Some(Mode::Auto), "Automatico (consigliato): sistema in due copie, i tuoi dati a parte"),
    (Some(Mode::Single), "Partizione unica: più semplice, senza ritorno indietro negli aggiornamenti"),
    (Some(Mode::Free), "Accanto ad altri sistemi: spazio libero o Windows ristretto"),
    (None, "Manuale: prepari tu le partizioni con Dischi"),
];

/// Perché uno schema non si può usare sul disco scelto.
pub fn mode_refuse(d: &Disk, m: Option<Mode>) -> Option<&'static str> {
    (m == Some(Mode::Free) && install::gap(&d.view).is_none() && install::shrink_plan(&d.view).is_none()).then_some("nessuno spazio libero (1,5 GB)")
}

/// Perché un disco non si può usare (in uso dal sistema, troppo piccolo).
pub fn refuse(d: &Disk) -> Option<&'static str> {
    if d.view.busy || !d.view.protected.is_empty() {
        Some("in uso dal sistema")
    } else if d.bytes() < MIN_BYTES {
        Some("troppo piccolo (servono 2 GB)")
    } else {
        None
    }
}

impl Wizard {
    pub fn new(disks: Vec<Disk>) -> Wizard {
        Wizard { step: Step::Welcome, disks, sel: None, lay: None, user: Setup::default(), again: String::new(), field: 1, take: 0, ia: None, cifra: None, chiave: None, recupera: false }
    }

    pub fn handle(&mut self, a: Act) -> Option<Cmd> {
        use Step::*;
        match (self.step.clone(), a) {
            (Welcome, Act::Next) => self.step = Disk,
            (Welcome, Act::Back) => return Some(Cmd::Quit),
            (Welcome, Act::Recover) if self.recupera => return Some(Cmd::Recover),
            (Disk, Act::Pick(i)) if i < self.disks.len() && refuse(&self.disks[i]).is_none() => self.sel = Some(i),
            (Disk, Act::Next) if self.sel.is_some() => {
                // Il consigliato è già scelto.
                self.lay.get_or_insert(0);
                self.step = Layout
            }
            (Disk, Act::Back) => self.step = Welcome,
            (Layout, Act::Layout(i)) if i < MODES.len() && self.sel.is_some_and(|d| mode_refuse(&self.disks[d], MODES[i].0).is_none()) => self.lay = Some(i),
            (Layout, Act::Next) if self.lay.is_some() => self.step = if self.mode().is_some() { User } else { Manual },
            (Layout, Act::Back) => self.step = Disk,
            (Manual, Act::Next) => return Some(Cmd::Quit),
            (Manual, Act::Back) => self.step = Layout,
            (User, Act::Field(0)) => self.user.english = !self.user.english,
            (User, Act::Field(i @ 1..=3)) => self.field = i,
            (User, Act::Field(i)) => self.cambia(i),
            // Dalla tastiera: Tab arriva anche alle scelte, spazio e frecce le cambiano.
            (User, Act::Char(' ')) if self.field > 3 => self.cambia(self.field),
            (User, Act::Take(_)) => self.cambia(if self.field > 3 { self.field } else { 3 + self.voci().len() }),
            (User, Act::Tab) => self.field = self.field % (3 + self.voci().len()) + 1,
            (User, Act::Char(_) | Act::Erase) if self.field > 3 => {}
            (User, Act::Char(c)) if !c.is_control() && self.text().len() < 64 => self.text().push(c),
            (User, Act::Erase) => {
                self.text().pop();
            }
            (User, Act::Next) if self.problem().is_none() => self.step = Confirm,
            (User, Act::Back) => self.step = Layout,
            (Confirm, Act::Next) => {
                self.step = Work(0);
                let user = Setup { name: self.user.name.trim().to_string(), ..core::mem::take(&mut self.user) };
                self.again.clear();
                let take = if self.shrink().is_some() { self.take } else { 0 };
                return self.sel.zip(self.mode()).map(|(d, m)| Cmd::Install(d, m, user, take));
            }
            (Confirm, Act::Take(d)) => {
                if let Some(sh) = self.shrink() {
                    let t = self.take_now(&sh);
                    self.take = sh.clamp(if d < 0 { t.saturating_sub(sh.step()) } else { t + sh.step() });
                }
            }
            (Confirm, Act::Back) => self.step = User,
            (Done, Act::Next) => return Some(Cmd::Reboot),
            (Done | Failed(_), Act::Back) | (Failed(_), Act::Next) => return Some(Cmd::Quit),
            _ => {}
        }
        None
    }

    /// Il volume che l'installazione ridurrà (schema «accanto» senza spazio libero).
    pub fn shrink(&self) -> Option<install::Shrink> {
        let d = &self.disks[self.sel?];
        (self.mode() == Some(Mode::Free) && install::gap(&d.view).is_none()).then(|| install::shrink_plan(&d.view)).flatten()
    }

    /// Spazio che si prenderà.
    pub fn take_now(&self, sh: &install::Shrink) -> u64 {
        if self.take == 0 { sh.default_take() } else { sh.clamp(self.take) }
    }

    fn voci(&self) -> Vec<Voce> {
        [self.cifra.map(|_| Voce::Cifra), self.ia.map(|_| Voce::Ia)].into_iter().flatten().collect()
    }

    /// Cambia la scelta della riga `i`.
    fn cambia(&mut self, i: usize) {
        match self.voci().get(i.wrapping_sub(4)) {
            Some(Voce::Cifra) => self.cifra = self.cifra.map(|c| !c),
            Some(Voce::Ia) => self.ia = self.ia.map(|(m, c)| (!m, c)),
            None => {}
        }
    }

    fn text(&mut self) -> &mut String {
        match self.field {
            2 => &mut self.user.password,
            3 => &mut self.again,
            _ => &mut self.user.name,
        }
    }

    /// Perché «Tu» non è completo.
    pub fn problem(&self) -> Option<&'static str> {
        let n = self.user.name.trim();
        if n.is_empty() || !n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') || n.len() > 32 {
            Some("Nome: lettere minuscole, cifre, - e _ (max 32)")
        } else if self.user.password.chars().count() < 4 {
            Some("La password ha almeno 4 caratteri")
        } else if self.cifra == Some(true) && self.user.password.chars().count() < 8 {
            Some("Per cifrare il disco la password ha almeno 8 caratteri")
        } else if self.user.password != self.again {
            Some("Le due password non coincidono")
        } else {
            None
        }
    }

    /// Schema scelto (`None` = manuale o nessuno).
    pub fn mode(&self) -> Option<Mode> {
        self.lay.and_then(|i| MODES[i].0)
    }

    /// Etichette dei pulsanti (indietro, avanti); vuota = pulsante assente.
    fn labels(&self) -> (&'static str, &'static str) {
        match self.step {
            Step::Welcome => ("Prova HaikuOS", "Installa"),
            Step::Disk => ("Indietro", if self.sel.is_some() { "Avanti" } else { "" }),
            Step::Layout => ("Indietro", if self.lay.is_some() { "Avanti" } else { "" }),
            Step::Manual => ("Indietro", "Chiudi"),
            Step::User => ("Indietro", if self.problem().is_none() { "Avanti" } else { "" }),
            Step::Confirm => ("Indietro", if self.mode() == Some(Mode::Free) { "Installa" } else { "Cancella e installa" }),
            Step::Work(_) => ("", ""),
            Step::Done => ("Continua a provare", "Riavvia"),
            Step::Failed(_) => ("", "Chiudi"),
        }
    }
}

struct Geo {
    card: Rect,
    pad: i32,
    big: i32,
    font: i32,
    row: i32,
}

fn geo(s: Screen) -> Geo {
    let font = (s.h / 40).clamp(12, 28);
    let w = (s.w - 2 * font).min(font * 40);
    let h = (s.h - 2 * font).min(font * 28);
    Geo { card: Rect::new((s.w - w) / 2, (s.h - h) / 2, w, h), pad: font * 3 / 2, big: font * 2, font, row: if s.h < 400 { font * 3 / 2 } else { font * 5 / 2 } }
}

fn disk_rows(g: &Geo, n: usize) -> Vec<Rect> {
    let top = g.card.y + g.pad + g.big + 8 + g.font * 5;
    // Su uno schermo piccolo le righe si stringono, per non finire sotto i pulsanti.
    let step = ((buttons(g).0.y - top) / n.max(1) as i32).clamp(g.font + 3, g.row + 4);
    let gap = (step - g.font - 2).clamp(1, 4);
    (0..n).map(|i| Rect::new(g.card.x + g.pad, top + i as i32 * step, g.card.w - 2 * g.pad, step - gap)).collect()
}

fn buttons(g: &Geo) -> (Rect, Rect) {
    let (bw, bh) = (g.font * 11, g.font * 2 + 4);
    let y = g.card.y + g.card.h - g.pad - bh;
    let right = Rect::new(g.card.x + g.card.w - g.pad - bw, y, bw, bh);
    (Rect::new(right.x - bw - g.font, y, bw, bh), right)
}

/// «Recupera i file», a sinistra degli altri due.
fn recover(g: &Geo) -> Rect {
    Rect { x: g.card.x + g.pad, ..buttons(g).0 }
}

fn body_y(g: &Geo) -> i32 {
    g.card.y + g.pad + g.big + 8 + g.font * 3
}

/// Riga del cursore, sotto gli avvisi della conferma.
fn take_row(g: &Geo, body: i32) -> Rect {
    Rect::new(g.card.x + g.pad, body + if g.row < g.font * 2 { g.font * 15 / 2 } else { g.font * 10 }, g.card.w - 2 * g.pad, g.row)
}

/// Zone cliccabili.
pub fn regions(w: &Wizard, s: Screen) -> Vec<(Rect, Act)> {
    let g = geo(s);
    let (back, next) = buttons(&g);
    let (lb, ln) = w.labels();
    let mut v = Vec::new();
    if !lb.is_empty() {
        v.push((back, Act::Back));
    }
    if !ln.is_empty() {
        v.push((next, Act::Next));
    }
    if w.step == Step::Welcome && w.recupera {
        v.push((recover(&g), Act::Recover));
    }
    if w.step == Step::Disk {
        v.extend(disk_rows(&g, w.disks.len()).into_iter().enumerate().map(|(i, r)| (r, Act::Pick(i))));
    }
    if w.step == Step::User {
        v.extend(disk_rows(&g, 4 + w.voci().len()).into_iter().enumerate().map(|(i, r)| (r, Act::Field(i))));
    }
    if w.step == Step::Confirm && w.shrink().is_some() {
        let r = take_row(&g, body_y(&g));
        v.push((Rect::new(r.x, r.y, r.h, r.h), Act::Take(-1)));
        v.push((Rect::new(r.x + r.w - r.h, r.y, r.h, r.h), Act::Take(1)));
    }
    if w.step == Step::Layout {
        v.extend(disk_rows(&g, MODES.len()).into_iter().enumerate().map(|(i, r)| (r, Act::Layout(i))));
    }
    v
}

pub fn hit(w: &Wizard, s: Screen, x: i32, y: i32) -> Option<Act> {
    regions(w, s).into_iter().find(|(r, _)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).map(|(_, a)| a)
}

fn lines<C: Canvas>(c: &mut C, g: &Geo, y: i32, ls: &[&str], t: Tok) {
    for (i, l) in ls.iter().enumerate() {
        text_in(c, Rect::new(g.card.x, y + i as i32 * g.font * 3 / 2, g.card.w, g.font * 3 / 2), g.card.x + g.pad, g.font, l, t);
    }
}

pub fn draw<C: Canvas>(c: &mut C, w: &Wizard, s: Screen) {
    let g = geo(s);
    c.fill(Rect::new(0, 0, s.w, s.h), Tok::T0);
    c.rect_rounded(g.card, g.font, Tok::T1);
    // Titolo e passi.
    let head = Rect::new(g.card.x, g.card.y + g.pad, g.card.w, g.big + 8);
    text_in(c, head, g.card.x + g.pad, g.big, "Installa HaikuOS", Tok::T0);
    let n = match w.step {
        Step::Welcome => 0,
        Step::Disk => 1,
        Step::Layout | Step::Manual => 2,
        Step::User => 3,
        Step::Confirm => 4,
        _ => 5,
    };
    let steps = ["Benvenuto", "Disco", "Schema", "Tu", "Conferma", "Fine"];
    let sw = (g.card.w - 2 * g.pad) / 6;
    for (i, l) in steps.iter().enumerate() {
        let r = Rect::new(g.card.x + g.pad + i as i32 * sw, head.y + head.h + g.font / 2, sw - 6, g.font * 2);
        let on = i <= n;
        c.rect_rounded(Rect::new(r.x, r.y + r.h - 4, r.w, 4), 2, if on { Tok::T3 } else { Tok::A(6) });
        centered(c, Rect::new(r.x, r.y, r.w, r.h - 6), g.font, l, if i == n { Tok::T0 } else { Tok::T3 });
    }
    let body = head.y + head.h + g.font * 3;
    match &w.step {
        Step::Welcome => {
            lines(c, &g, body, &[
                "HaikuOS sta girando dalla chiavetta: niente è stato scritto sul computer.",
                "Puoi continuare a provarlo (F8 riapre questa finestra) oppure installarlo.",
                "L'installazione usa un disco intero: tutto ciò che contiene verrà cancellato.",
            ], Tok::T0);
            if w.recupera {
                lines(c, &g, body + g.font * 5, &["HaikuOS c'è già ma non parte più? «Recupera i file» (R) li mostra,", "senza toccare il disco: li copi su un altro."], Tok::T0);
            }
        }
        Step::Disk => {
            lines(c, &g, body, &["Scegli il disco su cui installare HaikuOS:"], Tok::T0);
            for (i, (r, d)) in disk_rows(&g, w.disks.len()).into_iter().zip(&w.disks).enumerate() {
                let no = refuse(d);
                let on = w.sel == Some(i);
                c.rect_rounded(r, g.font / 2, if on { Tok::T3 } else if no.is_some() { Tok::T1 } else { Tok::A(6) });
                let ink = if on { Tok::T1 } else if no.is_some() { Tok::A(6) } else { Tok::T0 };
                disk_icon(c, Rect::new(r.x + g.font / 2, r.y + (r.h - g.font * 2) / 2, g.font * 2, g.font * 2), d.rotational(), d.info.bus.external());
                let what = format!("{}  ·  {}  ·  {}{}", d.info.model, human(d.bytes()), d.info.bus.name(), no.map(|n| format!("  ·  {n}")).unwrap_or_default());
                text_in(c, r, r.x + g.font * 3, g.font, &what, ink);
            }
            if w.disks.is_empty() {
                lines(c, &g, body + g.font * 2, &["Nessun disco trovato (SATA, NVMe o IDE)."], Tok::A(11));
            }
        }
        Step::Layout => {
            lines(c, &g, body, &["Come vuoi partizionare il disco?"], Tok::T0);
            let d = &w.disks[w.sel.unwrap_or(0)];
            for (i, (r, (m, t))) in disk_rows(&g, MODES.len()).into_iter().zip(MODES).enumerate() {
                let no = mode_refuse(d, m);
                let on = w.lay == Some(i);
                c.rect_rounded(r, g.font / 2, if on { Tok::T3 } else if no.is_some() { Tok::T1 } else { Tok::A(6) });
                let ink = if on { Tok::T1 } else if no.is_some() { Tok::A(6) } else { Tok::T0 };
                text_in(c, r, r.x + g.font, g.font, &format!("{t}{}", no.map(|n| format!("  ·  {n}")).unwrap_or_default()), ink);
            }
        }
        Step::User => {
            let (pw, again) = ("*".repeat(w.user.password.chars().count()), "*".repeat(w.again.chars().count()));
            let mut rows = alloc::vec![
                format!("Lingua: {}  (tocca per cambiare)", if w.user.english { "English" } else { "Italiano" }),
                format!("Nome: {}", w.user.name),
                format!("Password: {pw}"),
                format!("Ripetila: {again}"),
            ];
            rows.extend(w.cifra.map(|c| format!("Cifra il disco: {}  (tocca per cambiare)", if c { "sì, la password si scrive a ogni accensione" } else { "no" })));
            rows.extend(w.ia.map(|(medio, consigliato)| {
                let nome = if medio { "medio, più capace (1,3 GB)" } else { "piccolo, più leggero (0,5 GB)" };
                format!("IA: {nome}{}  (tocca per cambiare)", if medio == consigliato { ", consigliato" } else { "" })
            }));
            let hint = if w.user.name.is_empty() { "Chi usa questo computer? Sarà l'amministratore." } else { w.problem().unwrap_or("La chiave di recupero compare al primo accesso: conservala.") };
            lines(c, &g, body, &[hint], if w.problem().is_some() && !w.user.name.is_empty() { Tok::A(11) } else { Tok::T0 });
            for (i, (r, t)) in disk_rows(&g, rows.len()).into_iter().zip(&rows).enumerate() {
                let on = w.field == i && i > 0;
                c.rect_rounded(r, g.font / 2, if on { Tok::T3 } else { Tok::A(6) });
                text_in(c, r, r.x + g.font, g.font, &format!("{t}{}", if on && i < 4 { "_" } else { "" }), if on { Tok::T1 } else { Tok::T0 });
            }
        }
        Step::Manual => lines(c, &g, body, &[
            "Prepara le partizioni con Dischi (F7): riduci o elimina quelle che non servono.",
            "Poi riapri questa procedura (F8) e scegli «Accanto ad altri sistemi».",
            "Le partizioni già presenti non vengono toccate.",
        ], Tok::T0),
        Step::Confirm => {
            let d = &w.disks[w.sel.unwrap_or(0)];
            let m = w.mode();
            let what = format!("Disco: {} ({})", d.info.model, human(d.bytes()));
            let free = m == Some(Mode::Free);
            let sh = w.shrink();
            let first = match &sh {
                Some(s) => format!("1. «{}» si restringe: i suoi file restano", s.name),
                None if free => "1. Le partizioni esistenti restano dove sono".into(),
                None => "1. Nuova tabella delle partizioni GPT".into(),
            };
            lines(c, &g, body, &[
                &what,
                &first,
                "2. Partizione di avvio EFI da 256 MB con il menu di HaikuOS",
                if m != Some(Mode::Single) { "3. Due copie del sistema (A e B), poi i tuoi file (Kintsugi)" } else { "3. Sistema nella EFI e il resto per i tuoi file (Kintsugi)" },
            ], Tok::T0);
            match &sh {
                Some(s) => {
                    let (a, b) = if s.ntfs {
                        ("Prima spegni Windows con Maiusc+Arresta (non Riavvia).", "Al prossimo avvio controllerà il disco da solo.")
                    } else {
                        ("Prima spegni Linux del tutto (non sospenderlo).", "Il registro (journal) può sparire: si rimette con tune2fs -j.")
                    };
                    if g.row < g.font * 2 {
                        // Schermo piccolo: una riga sola, sotto il cursore.
                        lines(c, &g, body + g.font * 6, &[a.split(" (").next().unwrap_or(a)], Tok::T0);
                    } else {
                        lines(c, &g, body + g.font * 7, &[a, b], Tok::T0);
                    }
                    let t = w.take_now(s);
                    let r = take_row(&g, body);
                    for (x, l) in [(r.x, "−"), (r.x + r.w - r.h, "+")] {
                        button(c, Rect::new(x, r.y, r.h, r.h), l, g.font, Tok::A(6), Tok::T0);
                    }
                    let what = format!("HaikuOS prende {}  ·  a «{}» restano {}", human(t * 512), s.name, human((s.part - t) * 512));
                    centered(c, Rect::new(r.x + r.h, r.y, r.w - 2 * r.h, r.h), g.font, &what, Tok::T0);
                }
                None => {
                    let warn = if free { "Verrà usato solo lo spazio libero del disco." } else { "Tutti i dati attuali di questo disco verranno cancellati." };
                    lines(c, &g, body + g.font * 7, &[warn], if free { Tok::T0 } else { Tok::A(11) });
                }
            }
        }
        Step::Work(k) => {
            let msg = ["Preparo il disco…", "Creo le partizioni…", "Copio i file di avvio…", "Verifico la scrittura…", "Fatto"];
            lines(c, &g, body, &[msg[(*k as usize).min(4)], "Non spegnere il computer."], Tok::T0);
            let bar = Rect::new(g.card.x + g.pad, body + g.font * 5, g.card.w - 2 * g.pad, g.font);
            c.rect_rounded(bar, g.font / 2, Tok::A(6));
            c.rect_rounded(Rect::new(bar.x, bar.y, (bar.w * (*k as i32 + 1) / 5).max(g.font), bar.h), g.font / 2, Tok::T3);
        }
        Step::Done if w.chiave.is_some() => lines(c, &g, body, &[
            "HaikuOS è installato e il disco è cifrato.",
            "Scrivi su carta la chiave di recupero: apre il disco se dimentichi",
            "la password, e non la rivedrai.",
            "",
            w.chiave.as_deref().unwrap_or(""),
            "",
            "Poi togli la chiavetta e riavvia.",
        ], Tok::T0),
        Step::Done => lines(c, &g, body, &[
            "HaikuOS è installato.",
            "Togli la chiavetta e riavvia: il computer partirà dal disco.",
            "Il resto del disco è pronto per i tuoi file.",
        ], Tok::T0),
        Step::Failed(e) => {
            lines(c, &g, body, &["L'installazione non è riuscita:"], Tok::A(11));
            lines(c, &g, body + g.font * 2, &[e.as_str()], Tok::T0);
        }
    }
    let (back, next) = buttons(&g);
    let (lb, ln) = w.labels();
    if w.step == Step::Welcome && w.recupera {
        button(c, recover(&g), "Recupera i file", g.font, Tok::A(6), Tok::T0);
    }
    if !lb.is_empty() {
        button(c, back, lb, g.font, Tok::A(6), Tok::T0);
    }
    if !ln.is_empty() {
        let fill = if w.step == Step::Confirm && w.mode() != Some(Mode::Free) { Tok::A(11) } else { Tok::T3 };
        button(c, next, ln, g.font, fill, Tok::T1);
    }
}
