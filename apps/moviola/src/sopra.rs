//! Ciò che sta sopra il banco: i menu, le caselle dove si scrive, il resoconto di un progetto aperto.
use crate::{
    aspetto::{Che, NOMI_FUSIONI},
    banco::*,
    comandi::{nome_di, tasto_di},
    linea::VEDUTE,
    materiale::{NOMI_PASSAGGI, TITOLI},
    Moviola, Uscita,
};
use alloc::{format, string::String, vec, vec::Vec};
use desk::{
    geom::{rgba, Rect},
    icons::Sym,
    text::{Face, Weight},
};
use haiku_moviola::film::{Id, Pezzo, FUSIONI};
use haiku_scambio::{Formato, Resoconto, Sorte};

pub(crate) struct Voce {
    /// Vuoto = una riga che separa.
    nome: String,
    tasto: String,
    /// `Niente` = solo da leggere.
    cosa: Cosa,
    su: bool,
}
pub(crate) struct Menu {
    /// Si apre sotto qui.
    pub r: Rect,
    pub voci: Vec<Voce>,
    /// Non un elenco ma un foglio: 1 esportare in Semplice, 2 la coda.
    pub foglio: u8,
}
/// La casella dove si sta scrivendo.
pub(crate) struct Campo {
    pub che: Che,
    pub testo: String,
    /// Dove si scrive, in byte.
    pub i: usize,
    /// Tutto scelto: la prima lettera lo sostituisce.
    pub tutto: bool,
}

fn voce(nome: &str, cosa: Cosa, su: bool) -> Voce {
    Voce { nome: nome.into(), tasto: String::new(), cosa, su }
}

/// Dove si può mandare il film: comando e nome.
pub(crate) const FORMATI: [(Formato, &str, &str); 5] = [
    (Formato::Xmeml, "xml", "XML per Premiere e DaVinci Resolve"),
    (Formato::Fcpxml, "fcpxml", "FCPXML per Final Cut"),
    (Formato::Edl, "edl", "EDL, la lista dei tagli"),
    (Formato::Otio, "otio", "OpenTimelineIO"),
    (Formato::Aaf, "aaf", "AAF per Avid Media Composer"),
];

/// I menu per una barra di sistema; `""` separa.
const BARRA: [(&str, &[&str]); 5] = [
    ("File", &["film", "", "importa", "esporta", "salva"]),
    ("Modifica", &["annulla", "ripeti", "", "ritaglia", "copia", "incolla", "duplica", "", "elimina", "vuoto", "", "tuttoscelto"]),
    ("Montaggio", &["dividi", "taglioqui", "viaprima", "viadopo", "", "passaggio", "titolo", "", "spento-c", "raggruppa", "sciogli", "", "contrario", "velmezza", "veldoppia", "vel1"]),
    ("Film", &["suona", "indietro", "avanti", "", "capo", "coda", "inizio", "prossimo", "", "entrata", "uscita", "senza-segni", "segnalibro"]),
    ("Vista", &["modo0", "modo1", "modo2", "", "zoom+", "zoom-", "tutto"]),
];

impl Moviola {
    /// I menu per un sistema che li tiene in cima allo schermo, come il Mac. Una riga per voce: nome, comando, numero, tasto, e `x` se
    /// è la scelta di adesso. Col solo nome comincia un menu; vuota separa. Chi ne sceglie una chiama [`Moviola::comando`].
    pub fn menu_di_sistema(&self) -> String {
        let mut s = String::new();
        for (nome, v) in BARRA {
            s += &format!("{nome}\n");
            for &c in v {
                let su = c.strip_prefix("modo").is_some_and(|n| n == format!("{}", self.v.modo));
                match c {
                    "" => s += "\n",
                    "film" => {
                        s += "Film nuovo\tfilm\t0\tCtrl+N\t\n";
                        self.altri.iter().zip(1..).for_each(|(f, i)| s += &format!("Apri «{f}»\tfilm\t{i}\t\t\n"));
                    }
                    _ => s += &format!("{}\t{c}\t0\t{}\t{}\n", nome_di(c), tasto_di(c), if su { "x" } else { "" }),
                }
            }
        }
        s
    }
    /// Un comando scelto fuori dalla finestra. Mentre si scrive, un tasto che lì vuol dire altro resta a chi scrive.
    pub fn comando(&mut self, c: &str, n: i64) {
        self.menu = None;
        if self.campo.is_some() {
            if tasto_di(c).contains("Ctrl+") {
                return drop(self.tasto_nel_campo(tasto_di(c)));
            }
            self.chiudi_campo(true);
        }
        self.fai(c, n);
    }
    /// Le voci di un elenco di comandi della tabella; `""` separa.
    fn comandi(&self, v: &[&'static str]) -> Vec<Voce> {
        let mac = |t: &str| if self.mac { t.replace("Maiusc+", "⇧").replace("Ctrl+", "⌘").replace("Alt+", "⌥").replace("Canc", "⌫") } else { t.into() };
        v.iter().map(|c| Voce { nome: nome_di(c).into(), tasto: mac(tasto_di(c)), cosa: Cosa::Cmd(c, 0), su: false }).collect()
    }
    /// 0 modalità, 1 vedute, 2 fusioni, 3 le misure di una consegna.
    pub(crate) fn apri_menu(&mut self, n: i64, r: Rect) {
        let v = &self.v;
        let voci = match n {
            0 => {
                let mut m: Vec<Voce> = ["Semplice", "Avanzata", "Pro"].iter().enumerate().map(|(i, s)| voce(s, Cosa::Cmd("modo", i as i64), v.modo == i)).collect();
                m.push(voce("", Cosa::Niente, false));
                m.push(voce("Film nuovo", Cosa::Cmd("film", 0), false));
                m.extend(self.altri.iter().take(8).zip(1..).map(|(s, i)| voce(&format!("Apri «{s}»"), Cosa::Cmd("film", i), false)));
                m.push(voce("", Cosa::Niente, false));
                m.extend(self.comandi(&["importa", "esporta", "salva"]));
                for (s, c) in [(&self.app, Cosa::Cmd("app", 0)), (&self.salvato, Cosa::Niente)].into_iter().filter(|x| !x.0.is_empty()) {
                    m.extend([voce("", Cosa::Niente, false), voce(s, c, false)]);
                }
                m
            }
            3 => self.scelte_consegna().into_iter().zip(0..).map(|((s, x), i)| Voce { tasto: x.into(), ..voce(&s, Cosa::Cmd("misura", i as i64), v.misure[v.consegna] == i) }).collect(),
            1 => VEDUTE.iter().enumerate().map(|(i, x)| voce(x.nome, Cosa::Cmd("veduta", i as i64), v.veduta[v.modo] == i)).collect(),
            _ => {
                let ora = self.bersagli().first().and_then(|i| self.film.get::<Pezzo>(*i)).map_or(String::new(), |p| p.fonde.clone());
                NOMI_FUSIONI.iter().enumerate().map(|(i, s)| voce(s, Cosa::Cmd("fonde", i as i64), if i == 0 { ora.is_empty() } else { FUSIONI[i - 1] == ora })).collect()
            }
        };
        self.menu = Some(Menu { r, voci, foglio: 0 });
        self.rifai = TUTTE;
    }
    /// Il menu di ciò che sta sotto la mano.
    pub(crate) fn menu_di(&mut self, c: Cosa) {
        self.premuto = None;
        let dove = self.dove.map_or((0, 0), |d| (d.0 * 256 / self.s, d.1 * 256 / self.s));
        let voci = match c {
            Cosa::Pezzo(id) => {
                if !self.v.scelti.contains(&id) {
                    self.v.scelti = vec![id];
                }
                let mut v = self.comandi(&["dividi", "copia", "ritaglia", "duplica", "", "elimina", "vuoto", "spento-c", "", "raggruppa", "sciogli"]);
                if self.film.get::<Pezzo>(id).is_some_and(|p| p.fonte != 0) {
                    v.extend(self.comandi(&["", "velmezza", "veldoppia", "vel1", "contrario"]));
                }
                v
            }
            Cosa::Bordo(id, l, _) => {
                (self.v.taglio, self.v.passa) = (Some((id, l, true)), None);
                NOMI_PASSAGGI.iter().enumerate().map(|(i, s)| voce(s, Cosa::Cmd("passaggio", i as i64), false)).collect()
            }
            Cosa::Passa(id) => {
                self.v.passa = Some(id);
                self.comandi(&["elimina"])
            }
            Cosa::Ripresa(id) => {
                self.v.ripresa = Some(id);
                let mut v = self.comandi(&["arr0", "arr1", "arr2", "arr3", "arr4"]);
                v.push(voce("", Cosa::Niente, false));
                v.push(voce("Togli dal materiale", Cosa::Cmd("via-ripresa", id as i64), false));
                v
            }
            Cosa::Righello | Cosa::Riga(_) => self.comandi(&["entrata", "uscita", "senza-segni", "", "segnalibro", "incolla", "", "tutto"]),
            _ => return,
        };
        self.menu = Some(Menu { r: Rect::new(dove.0, dove.1, 0, 0), voci, foglio: 0 });
        self.rifai = TUTTE;
    }
    /// Che cosa non passa tale e quale da un programma all'altro, file per file.
    pub(crate) fn resoconto(&mut self, file: &[(String, Resoconto)]) {
        let mut voci = vec![];
        for (nome, r) in file {
            voci.push(Voce { tasto: format!("{} pezzi", r.pezzi), ..voce(nome, Cosa::Niente, false) });
            for v in r.voci.iter().take(if file.len() > 2 { 4 } else { 14 }) {
                let come = match (v.sorte, v.quante) { (Sorte::Perso, 1) => "non passa", (Sorte::Perso, _) => "non passano", (_, 1) => "ci va vicino", _ => "ci vanno vicino" };
                voci.push(Voce { tasto: format!("{} {come}", v.quante), ..voce(&v.cosa, Cosa::Niente, false) });
            }
            voci.push(voce("", Cosa::Niente, false));
        }
        voci.push(voce("Va bene", Cosa::Cmd("scegli", 0), false));
        let w = self.largo * 256 / self.s;
        self.menu = Some(Menu { r: Rect::new(w / 2 - 170, 80, 0, 0), voci, foglio: 0 });
    }

    pub(crate) fn disegna_menu(&mut self, d: &mut Penna) {
        let Some(m) = &self.menu else { return };
        if m.foglio > 0 {
            return self.disegna_foglio(d, m.foglio);
        }
        let (w, h) = (self.largo * 256 / self.s, self.alto * 256 / self.s);
        let largo = |d: &mut Penna, s: &str| d.p.width_raw(13, s, Face::Ui, Weight::Regular);
        let l = m.voci.iter().map(|v| largo(d, &v.nome) + if v.tasto.is_empty() { 0 } else { largo(d, &v.tasto) + 24 }).max().unwrap_or(0) + 52;
        let a = m.voci.iter().map(|v| if v.nome.is_empty() { 9 } else { 28 }).sum::<i32>() + 10;
        let (x, y) = (m.r.x.min(w - l - 8).max(8), if m.r.b() + 4 + a > h - 8 { (m.r.y - 4 - a).max(8) } else { m.r.b() + 4 });
        let q = Rect::new(x, y, l, a);
        d.p.shadow(q, 10, 24, 8, rgba(0, 150));
        d.p.rrect(q, 10, VIVA);
        d.p.stroke(q, 10, 1, SCELTA);
        let mut y = q.y + 5;
        for v in &m.voci {
            if v.nome.is_empty() {
                d.p.fill(Rect::new(q.x + 12, y + 4, q.w - 24, 1), SCELTA);
                y += 9;
                continue;
            }
            let r = Rect::new(q.x + 5, y, q.w - 10, 28);
            if v.cosa != Cosa::Niente && d.p.tocco(r) > 0 {
                d.p.rrect(r, 6, SCELTA);
            }
            if v.su {
                d.segno(Rect::new(r.x + 6, r.y, 14, r.h), 13, Sym::Check, INK);
            }
            d.testo(Rect::new(r.x + 26, r.y, r.w - 30, r.h), 13, &v.nome, if v.cosa == Cosa::Niente { INK2 } else { INK }, false);
            d.destra(Rect::new(r.x, r.y, r.w - 10, r.h), 12, &v.tasto, INK3);
            d.zona(r, v.cosa);
            y += 28;
        }
    }

    // ---- le caselle

    pub(crate) fn apri_campo(&mut self, che: Che) {
        let testo = self.da_scrivere(che);
        self.campo = Some(Campo { che, i: testo.len(), testo, tutto: true });
        self.rifai = TUTTE;
    }
    pub(crate) fn chiudi_campo(&mut self, tieni: bool) {
        self.film.disfa();
        if let Some(c) = self.campo.take().filter(|_| tieni) {
            self.scritta(c.che, &c.testo);
        }
        self.v.verbo = if self.v.verbo == 4 { 0 } else { self.v.verbo };
        self.rifai = TUTTE;
    }
    /// Disegna la casella aperta, se è questa.
    pub(crate) fn nel_campo(&self, d: &mut Penna, r: Rect, che: Che) -> bool {
        let Some(c) = self.campo.as_ref().filter(|c| c.che == che) else { return false };
        let fs = if r.h > 30 { 13 } else { 12 };
        d.p.rrect(r, 5, FONDO);
        d.p.stroke(r, 5, 1, ACCENTO);
        let vecchio = d.p.clip_to(r.inset(2));
        let righe = r.h > 50;
        let (mut y, mut prima) = (r.y + if righe { 6 } else { (r.h - fs * 5 / 4) / 2 }, 0);
        for s in c.testo.split('\n') {
            let l = |d: &mut Penna, s: &str| d.p.width_raw(fs, s, Face::Ui, Weight::Regular);
            let qui = (c.i >= prima && c.i <= prima + s.len()).then(|| l(d, &s[..c.i - prima]));
            // Se è più lunga della casella si vede dove si scrive.
            let x = r.x + 7 - qui.map_or(0, |q| (q - r.w + 20).max(0));
            if c.tutto && !s.is_empty() {
                let w = l(d, s);
                d.p.fill(Rect::new(x, y - 1, w, fs * 5 / 4 + 2), rgba(0x33C8F5, 90));
            }
            d.p.text_raw(x, y, fs, s, INK, Face::Ui, Weight::Regular);
            if let Some(q) = qui.filter(|_| !c.tutto || c.testo.is_empty()) {
                d.p.fill(Rect::new(x + q, y - 1, 1, fs * 5 / 4 + 2), ACCENTO);
            }
            y += fs * 5 / 4 + 3;
            prima += s.len() + 1;
        }
        d.p.restore(vecchio);
        d.zona(r, Cosa::Campo);
        true
    }
    /// Il titolo cambia mentre lo si scrive.
    fn intanto(&mut self) {
        if let Some((che, s)) = self.campo.as_ref().filter(|c| c.che == Che::Testo).map(|c| (c.che, c.testo.clone())) {
            self.film.disfa();
            let _ = che;
            for i in self.scelti_ora() {
                if self.film.get::<Pezzo>(i).is_some_and(|p| p.genera == "titolo") {
                    self.film.cambia::<Pezzo>(i).unwrap().testo = s.clone();
                }
            }
        }
        self.rifai = TUTTE;
    }
    /// Del testo scritto o incollato. Vero se c'era una casella aperta.
    pub fn scrive(&mut self, s: &str) -> bool {
        let Some(c) = &mut self.campo else { return false };
        if core::mem::take(&mut c.tutto) {
            (c.i, c.testo) = (0, String::new());
        }
        let s: String = s.chars().filter(|x| !x.is_control() || (*x == '\n' && c.che == Che::Testo)).collect();
        c.testo.insert_str(c.i, &s);
        c.i += s.len();
        self.intanto();
        true
    }
    /// Un tasto mentre si scrive. Falso se è una lettera: arriva da `scrive`.
    pub(crate) fn tasto_nel_campo(&mut self, t: &str) -> bool {
        let Some(c) = &mut self.campo else { return false };
        let prima = |c: &Campo| c.testo[..c.i].char_indices().next_back().map_or(0, |x| x.0);
        let dopo = |c: &Campo| c.testo[c.i..].chars().next().map_or(c.i, |x| c.i + x.len_utf8());
        // Da dove comincia la parola prima.
        let parola = |c: &Campo| c.testo[..c.i].trim_end().rfind(|x: char| x.is_whitespace()).map_or(0, |i| i + 1);
        match t {
            "Invio" | "Tab" if c.che != Che::Testo => self.chiudi_campo(true),
            "Ctrl+Invio" => self.chiudi_campo(true),
            "Invio" | "Maiusc+Invio" => drop(self.scrive("\n")),
            "Esc" => self.chiudi_campo(false),
            "⌫" | "Canc" | "Alt+⌫" | "Ctrl+⌫" => {
                if core::mem::take(&mut c.tutto) {
                    (c.i, c.testo) = (0, String::new());
                } else {
                    let (a, b) = match t { "Canc" => (c.i, dopo(c)), "⌫" => (prima(c), c.i), _ => (parola(c), c.i) };
                    c.testo.replace_range(a..b, "");
                    c.i = a;
                }
                self.intanto();
            }
            "←" | "→" | "Inizio" | "Fine" | "Alt+←" | "Ctrl+A" => {
                (c.i, c.tutto) = match t {
                    "←" => (if c.tutto { 0 } else { prima(c) }, false),
                    "→" => (if c.tutto { c.testo.len() } else { dopo(c) }, false),
                    "Inizio" => (0, false),
                    "Alt+←" => (parola(c), false),
                    "Fine" => (c.testo.len(), false),
                    _ => (c.testo.len(), true),
                };
                self.rifai = TUTTE;
            }
            _ => return t.contains("Ctrl+") || t.chars().count() > 1 && t != "Spazio" && !t.starts_with("Maiusc+") && !t.starts_with("Alt+"),
        }
        true
    }

    // ---- gli altri comandi

    pub(crate) fn fai_altro(&mut self, c: &str, n: i64) {
        match c {
            "torna-film" => self.spia = None,
            "verbo" => self.v.verbo = n as u8,
            "vai-a" => self.apri_campo(Che::Qui),
            "scrivi" => {
                if self.v.modo == 0 { self.v.verbo = 4 } else { self.v.scheda_a = 2 }
                self.apri_campo(Che::Testo);
            }
            "fonde" => {
                let v = self.scelti_ora();
                self.gesto("Fusione", |m| {
                    for i in v.into_iter().filter(|i| !m.suona_da_se(*i)).collect::<Vec<Id>>() {
                        m.film.cambia::<Pezzo>(i).unwrap().fonde = if n == 0 { String::new() } else { FUSIONI[n as usize - 1].into() };
                    }
                });
            }
            "film" => self.uscite.push(Uscita::Film(n as usize)),
            "app" => self.uscite.push(Uscita::App),
            "via-ripresa" => {
                let id = n as Id;
                let usi: Vec<Id> = self.film.tutti::<Pezzo>().filter(|(_, p)| p.fonte == id).map(|x| x.0).collect();
                let modo = self.modo_taglio();
                self.gesto("Togli dal materiale", |m| {
                    m.film.elimina(&usi, modo);
                    m.film.togli(id);
                });
            }
            _ => self.fai_consegna(c, n),
        }
    }
    /// I dati con cui nasce un titolo dello stile `n`.
    pub(crate) fn stile_titolo(n: i64) -> (&'static str, &'static str) {
        TITOLI[(n as usize).min(TITOLI.len() - 1)]
    }
}
