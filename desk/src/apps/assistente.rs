//! Assistente: si parla con un modello linguistico che gira tutto su questo computer. Prima l'elenco dei
//! modelli (da scaricare una volta sola), poi il discorso. Il motore è nel kernel (`crate::modelli`).
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::modelli::{self, Fai, Stato, CATALOGO};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui::{self, Peso, TextField};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const NUOVO: u16 = 1;
const CAMBIA: u16 = 2;
const COPIA: u16 = 3;

#[derive(Clone, PartialEq, Debug)]
enum Tasto {
    /// Una voce del catalogo, o un file già qui.
    Scarica(usize),
    Apri(String),
    Togli(String),
    Ferma,
    /// Il modello dall'indirizzo scritto nel campo.
    Aggiungi,
    Invia,
    Basta,
    Nuovo,
    Cambia,
    Copia(usize),
}

pub struct Assistente {
    campo: TextField,
    /// Quanto si è tornati indietro nel discorso, dal fondo.
    su: i32,
    alto: i32,
    tasti: Vec<(Rect, Tasto)>,
    giro: u32,
    /// Un secondo clic toglie davvero il file.
    sicuro: Option<String>,
    mouse: (i32, i32),
    area: Rect,
}

impl Default for Assistente {
    fn default() -> Self {
        Self::new()
    }
}

impl Assistente {
    pub fn new() -> Assistente {
        Assistente { campo: TextField::new(""), su: 0, alto: 0, tasti: Vec::new(), giro: 0, sicuro: None, mouse: (-1, -1), area: Rect::default() }
    }

    fn premi(&mut self, cx: &mut Ctx, t: Tasto) {
        let Some(m) = modelli::motore() else { return };
        if !matches!(t, Tasto::Togli(_)) {
            self.sicuro = None;
        }
        match t {
            Tasto::Scarica(k) => {
                let v = &CATALOGO[k];
                m.fai(Fai::Scarica(v.url, v.file, Some((v.byte, v.sha256))));
            }
            Tasto::Aggiungi => {
                let u = String::from(self.campo.text.trim());
                if let Some(n) = modelli::da_indirizzo(&u) {
                    m.fai(Fai::Scarica(&u, &n, None));
                    self.campo.set("");
                }
            }
            Tasto::Apri(n) => {
                self.campo.set("");
                m.fai(Fai::Apri(&n));
            }
            Tasto::Togli(n) if self.sicuro.as_ref() == Some(&n) => {
                self.sicuro = None;
                m.fai(Fai::Togli(&n));
            }
            Tasto::Togli(n) => self.sicuro = Some(n),
            Tasto::Ferma => m.fai(Fai::Ferma),
            Tasto::Invia => {
                let t = String::from(self.campo.text.trim());
                let s = m.stato();
                if !t.is_empty() && s.aperto.is_some() && !s.parla {
                    m.fai(Fai::Chiedi(&t));
                    self.campo.set("");
                    self.su = 0;
                }
            }
            Tasto::Basta => m.fai(Fai::Basta),
            Tasto::Nuovo => {
                m.fai(Fai::Nuovo);
                self.su = 0;
            }
            Tasto::Cambia => m.fai(Fai::Chiudi),
            Tasto::Copia(k) => {
                if let Some(b) = m.battute().get(k) {
                    *cx.clip = b.testo.clone();
                }
            }
        }
    }

    /// L'elenco dei modelli.
    fn elenco(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, s: &Stato, focus: bool) {
        let th = *cx.th;
        let (pad, fh) = (16, th.fs * 5 / 2);
        let largo = (r.w - 2 * pad).min(640);
        let x = r.cx() - largo / 2;
        // In fondo, un modello da qualunque sito.
        let piede = Rect::new(x, r.b() - fh - 10, largo, fh);
        let bottone = p.text_w_ex(th.fs, tr("Scarica"), crate::text::Face::Ui, Weight::Bold) + 32;
        self.campo.campo(p, Rect::new(piede.x, piede.y, piede.w - bottone - 8, fh), tr("Un altro modello: indirizzo di un file .gguf"), false, focus, &th);
        let b = Rect::new(piede.r() - bottone, piede.y, bottone, fh);
        let buono = modelli::da_indirizzo(&self.campo.text).is_some() && s.scarica.is_none();
        ui::tasto(p, b, tr("Scarica"), if buono { Peso::Principale } else { Peso::Normale }, false, &th);
        if buono {
            self.tasti.push((b, Tasto::Aggiungi));
        }
        let vista = Rect::new(r.x, r.y, r.w, piede.y - 10 - r.y);
        let old = p.clip_to(vista);
        let mut y = vista.y + 12 - self.su;
        let testa = tr("Il modello gira su questo computer: ciò che scrivi non esce di qui.");
        for l in ui::a_capo(p, th.fs_small, testa, largo) {
            p.text(x, y, th.fs_small, &l, th.text2);
            y += th.fs_small * 3 / 2;
        }
        if let Some(e) = &s.errore {
            for l in ui::a_capo(p, th.fs_small, e, largo) {
                p.text(x, y, th.fs_small, &l, ui::leggibile(th.red, &th));
                y += th.fs_small * 3 / 2;
            }
        }
        y += 8;
        // Prima il catalogo, poi i file che ha aggiunto la persona.
        let miei = s.file.iter().filter(|f| CATALOGO.iter().all(|v| v.file != f.nome));
        let righe: Vec<(Option<usize>, String)> = (0..CATALOGO.len()).map(|k| (Some(k), CATALOGO[k].file.into())).chain(miei.map(|f| (None, f.nome.clone()))).collect();
        let alta = th.fs * 3 / 2 + th.fs_small * 3 + 18;
        for (voce, file) in righe {
            let q = Rect::new(x, y, largo, alta);
            y += alta + 8;
            let v = voce.map(|k| &CATALOGO[k]);
            let qui = s.file.iter().find(|f| f.nome == file);
            p.rrect(q, 12, th.control);
            let sta = s.scarica.as_ref().filter(|d| d.0 == file).map(|d| (d.1, d.2));
            // A destra il tasto che serve adesso, e il cestino se c'è qualcosa da togliere.
            let (nome, peso, t) = match (sta, qui) {
                (Some(_), _) => (tr("Pausa"), Peso::Normale, Some(Tasto::Ferma)),
                (_, Some(f)) if f.intero => (tr("Apri"), Peso::Principale, Some(Tasto::Apri(file.clone()))),
                (_, Some(_)) if v.is_some() => (tr("Riprendi"), Peso::Normale, voce.map(Tasto::Scarica)),
                (_, None) => (tr("Scarica"), Peso::Normale, voce.map(Tasto::Scarica)),
                _ => ("", Peso::Normale, None),
            };
            let mut dx = q.r() - 12;
            if let Some(t) = t {
                let w = p.text_w_ex(th.fs, nome, crate::text::Face::Ui, Weight::Bold) + 28;
                let b = Rect::new(dx - w, q.cy() - fh * 2 / 5, w, fh * 4 / 5);
                let fermo = s.scarica.is_some() && sta.is_none() && !matches!(t, Tasto::Apri(_));
                ui::tasto(p, b, nome, peso, false, &th);
                if fermo {
                    p.rrect(b, b.h / 2, fade(th.control, 150));
                } else {
                    self.tasti.push((b.intersect(&vista), t));
                }
                dx = b.x - 8;
            }
            if qui.is_some() && sta.is_none() {
                let certo = self.sicuro.as_deref() == Some(&file);
                let b = Rect::new(dx - fh * 4 / 5, q.cy() - fh * 2 / 5, fh * 4 / 5, fh * 4 / 5);
                ui::icon_button(p, cx.icons, b, Sym::Trash, certo, &th);
                self.tasti.push((b.intersect(&vista), Tasto::Togli(file.clone())));
                dx = b.x - 8;
            }
            let w = dx - q.x - 14;
            let mut ty = q.y + 9;
            p.text_fit(q.x + 14, ty, th.fs, v.map_or(&file, |v| v.nome), th.text, w, Weight::Bold);
            ty += th.fs * 3 / 2;
            let nota = match (&self.sicuro, v, qui) {
                (Some(f), ..) if *f == file => tr("Ancora un clic sul cestino e il file si toglie").into(),
                (_, Some(v), _) => String::from(tr(v.nota)),
                _ if sta.is_some() => tr("In arrivo: intanto puoi fare altro").into(),
                (_, None, Some(f)) if !f.intero => tr("Scaricato a metà: per riprendere, lo stesso indirizzo qui sotto").into(),
                _ => tr("Aggiunto da te").into(),
            };
            p.text_fit(q.x + 14, ty, th.fs_small, &nota, th.text2, w, Weight::Regular);
            ty += th.fs_small * 3 / 2;
            match (sta, v) {
                (Some((a, tutti)), _) => {
                    let mille = (a * 1000).checked_div(tutti).unwrap_or(0) as i32;
                    ui::avanza(p, Rect::new(q.x + 14, ty + th.fs_small / 2 - 1, w * 6 / 10, 4), mille, th.accent, &th);
                    p.text_fit(q.x + 14 + w * 6 / 10 + 8, ty, th.fs_small, &format!("{} {} {}", modelli::grande(a), say("di", "of"), modelli::grande(tutti)), th.text3, w * 4 / 10 - 8, Weight::Regular);
                }
                (_, Some(v)) => {
                    p.text_fit(q.x + 14, ty, th.fs_small, &format!("{} · {}", modelli::grande(v.byte), v.licenza), th.text3, w, Weight::Regular);
                }
                (_, None) => {
                    p.text_fit(q.x + 14, ty, th.fs_small, &modelli::grande(qui.map_or(0, |f| f.byte)), th.text3, w, Weight::Regular);
                }
            }
        }
        p.text_fit(x, y + 2, th.fs_small, &format!("{} {}", modelli::grande(s.liberi), say("liberi sul disco", "free on disk")), th.text3, largo, Weight::Regular);
        p.restore(old);
        self.alto = (y + self.su + th.fs * 2 - vista.y - vista.h).max(0);
        self.su = self.su.min(self.alto);
    }

    /// Il discorso, dal fondo in su.
    fn discorso(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, s: &Stato, focus: bool) {
        let th = *cx.th;
        let Some(m) = modelli::motore() else { return };
        let (pad, ch) = (14, th.fs * 8 / 3);
        // In alto il modello e, a destra, i due tasti.
        let capo = Rect::new(r.x, r.y, r.w, th.fs * 2 + 6);
        let mut dx = capo.r() - 8;
        for (sy, t) in [(Sym::Edit, Tasto::Nuovo), (Sym::List, Tasto::Cambia)] {
            let b = Rect::new(dx - capo.h, capo.y + 3, capo.h - 6, capo.h - 6);
            ui::icon_button(p, cx.icons, b, sy, false, &th);
            self.tasti.push((b, t));
            dx = b.x - 4;
        }
        let nome = s.aperto.as_deref().unwrap_or("");
        let nome = CATALOGO.iter().find(|v| v.file == nome).map_or(nome, |v| v.nome);
        let mut sotto = String::from(nome);
        if s.ritmo > 0 {
            sotto += &format!(" · {},{} {}", s.ritmo / 10, s.ritmo % 10, say("token al secondo", "tokens per second"));
            sotto += if s.scheda { say(" · scheda grafica", " · graphics card") } else { "" };
        }
        p.text_fit(r.x + pad, capo.y + (capo.h - th.fs_small * 5 / 4) / 2, th.fs_small, &sotto, th.text2, dx - r.x - 2 * pad, Weight::Regular);
        // In fondo il campo, col tasto che manda o ferma.
        let piede = Rect::new(r.x + pad, r.b() - ch - 10, r.w - 2 * pad, ch);
        self.campo.campo(p, Rect::new(piede.x, piede.y, piede.w - ch - 8, ch), tr("Chiedi qualcosa"), false, focus, &th);
        let b = Rect::new(piede.r() - ch, piede.y, ch, ch);
        let t = if s.parla { Tasto::Basta } else { Tasto::Invia };
        ui::tondo(p, Some(&mut *cx.icons), b, if s.parla { Sym::Close } else { Sym::Invia }, 2, b.contains(self.mouse.0, self.mouse.1), &th);
        self.tasti.push((b, t));

        let vista = Rect::new(r.x, capo.b(), r.w, piede.y - 8 - capo.b());
        let battute = m.battute();
        if battute.is_empty() {
            ui::vuoto(p, cx.icons, vista, Sym::Bubble, "Chiedi qualcosa", "Il modello risponde da questo computer, senza rete. Può sbagliare: controlla ciò che conta.", None, &th);
            return;
        }
        let old = p.clip_to(vista);
        let (lh, largo) = (th.fs * 3 / 2, (vista.w - 2 * pad) * 85 / 100);
        let mut y = vista.b() + self.su;
        let mut tutto = 0;
        for (k, b) in battute.iter().enumerate().rev() {
            let ultima = k + 1 == battute.len() && s.parla;
            let testo = match (b.testo.trim(), ultima) {
                ("", true) if s.legge > 0 => say("Leggo…", "Reading…"),
                ("", true) => "…",
                (t, _) => t,
            };
            let mut righe = Vec::new();
            for l in testo.split('\n') {
                let v = ui::a_capo(p, th.fs, l, largo - 24);
                if v.is_empty() { righe.push(String::new()) } else { righe.extend(v) }
            }
            let h = righe.len() as i32 * lh + 14;
            y -= h + 8;
            tutto += h + 8;
            if y > vista.b() || y + h < vista.y {
                continue;
            }
            let w = righe.iter().map(|l| p.text_w(th.fs, l)).max().unwrap_or(0) + 24;
            let q = Rect::new(if b.mia { vista.r() - pad - w } else { vista.x + pad }, y, w, h);
            p.rrect(q, 14, if b.mia { th.sel_soft } else { th.control });
            for (i, l) in righe.iter().enumerate() {
                p.text(q.x + 12, q.y + 7 + i as i32 * lh, th.fs, l, th.text);
            }
            self.tasti.push((q.intersect(&vista), Tasto::Copia(k)));
        }
        if let Some(e) = &s.errore {
            p.text_fit(vista.x + pad, vista.y + 4, th.fs_small, e, ui::leggibile(th.red, &th), vista.w - 2 * pad, Weight::Regular);
        }
        p.restore(old);
        self.alto = (tutto - vista.h + 8).max(0);
        self.su = self.su.min(self.alto);
        ui::scrollbar(p, Rect::new(vista.x, vista.y, vista.w - 2, vista.h), tutto, vista.h, self.alto - self.su, &th);
    }
}

impl App for Assistente {
    fn kind(&self) -> AppKind {
        AppKind::Assistente
    }
    fn title(&self, _fs: &Fs) -> String {
        tr("Assistente").into()
    }
    fn size(&self) -> (i32, i32) {
        (640, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 200)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        self.area = r;
        self.tasti.clear();
        let th = *cx.th;
        let Some(m) = modelli::motore() else {
            ui::vuoto(p, cx.icons, r, Sym::Bubble, "Qui non c'è un motore", "I modelli linguistici girano col kernel di HaikuOS.", None, &th);
            return;
        };
        let s = m.stato();
        if let Some((n, a, b)) = &s.carica {
            let q = Rect::new(r.x, r.y, r.w, r.h - th.fs * 3);
            ui::vuoto(p, cx.icons, q, Sym::Download, "Porto il modello in memoria", n, None, &th);
            let w = (r.w - 48).min(320);
            ui::avanza(p, Rect::new(r.cx() - w / 2, q.b(), w, 5), (a * 1000).checked_div(*b).unwrap_or(0) as i32, th.accent, &th);
        } else if s.aperto.is_some() {
            self.discorso(cx, p, r, &s, focus);
        } else {
            self.elenco(cx, p, r, &s, focus);
        }
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let g = modelli::motore().map_or(0, |m| m.giro());
        core::mem::replace(&mut self.giro, g) != g
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if self.campo.sotto(x, y) {
            self.campo.premi(x, y, m.shift, clicks);
            return;
        }
        // Una battuta si copia col doppio clic; gli altri tasti, al primo.
        if let Some((_, t)) = self.tasti.iter().find(|(r, t)| r.contains(x, y) && (clicks == 2 || !matches!(t, Tasto::Copia(_)))).cloned() {
            self.premi(cx, t);
        }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.campo.trascina(x, y);
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        Cursor::Arrow
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        // Il discorso si conta dal fondo, l'elenco dall'alto.
        let fondo = modelli::motore().is_some_and(|m| m.stato().aperto.is_some());
        self.su = (self.su + if fondo { d } else { -d }).clamp(0, self.alto);
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let Some(s) = modelli::motore().map(|m| m.stato()) else { return false };
        match k {
            Key::Enter if s.aperto.is_some() => self.premi(cx, Tasto::Invia),
            Key::Enter => self.premi(cx, Tasto::Aggiungi),
            Key::Esc if s.parla => self.premi(cx, Tasto::Basta),
            // Il campo ha una riga sola: su e giù scorrono ciò che sta sopra.
            Key::Up | Key::Down => {
                let d = self.area.h / 3 * if (k == Key::Up) == s.aperto.is_some() { 1 } else { -1 };
                self.su = (self.su + d).clamp(0, self.alto);
            }
            _ => return self.campo.key(k, m),
        }
        true
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        alloc::vec![&mut self.campo]
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let aperto = modelli::motore().is_some_and(|m| m.stato().aperto.is_some());
        let v = |n: &str, k, id| {
            let mut i = MenuItem::new(n, k, id);
            i.enabled = aperto;
            i
        };
        alloc::vec![("Discorso", alloc::vec![v("Nuovo discorso", "⌘N", NUOVO), v("Copia l'ultima risposta", "", COPIA), MenuItem::sep(), v("Cambia modello", "", CAMBIA)])]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            NUOVO => self.premi(cx, Tasto::Nuovo),
            CAMBIA => self.premi(cx, Tasto::Cambia),
            COPIA => {
                if let Some(k) = modelli::motore().and_then(|m| m.battute().iter().rposition(|b| !b.mia)) {
                    self.premi(cx, Tasto::Copia(k));
                }
            }
            _ => {}
        }
    }
}
