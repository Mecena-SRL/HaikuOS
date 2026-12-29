//! Esportare, visto da chi monta: per chi è ogni consegna, che file sono, quale versione è, la coda. I file li scrive `esporta.rs`
//! sul film com'era quando li si è chiesti: intanto si continua a montare.
use crate::{
    banco::*,
    esporta::{richiesta, Come, Ordine, AAC},
    linea::ora,
    sopra::FORMATI,
    Moviola, Uscita,
};
use alloc::{format, string::String, vec, vec::Vec};
use desk::{
    geom::{rgb, rgba, Rect},
    icons::Sym,
};
use haiku_moviola::{
    diario::Specie,
    film::{Pezzo, Ripresa},
    tempo::{Tempo, SECONDO},
};
use haiku_scambio::{
    aaf_scrive::{chiudi, suoni},
    cfb::{Dato, Nastro},
    scrivi,
};
use prisma::video::dnx::{DnxEncoder, Profile};

/// Una consegna sa già che cosa vuole chi la riceve: chi è, nome, a che serve, che file sono, segno.
pub const CONSEGNE: [(&str, &str, &str, &str, Sym); 7] = [
    ("ovunque", "Ovunque", "Si apre su tutto", "MP4, H.264", Sym::Play),
    ("meglio", "Il meglio", "Da tenere", "MOV, DNxHR HQ", Sym::Star),
    ("web", "Per il web", "YouTube, Vimeo, un sito", "MP4, H.264", Sym::Globo),
    ("verticale", "In verticale", "Storie e video brevi", "MP4, H.264", Sym::Telefono),
    ("suono", "Suono", "Tracce separate e guida", "AAF, WAV a 24 bit e MP4", Sym::Onda),
    ("colore", "Colore", "Filmato e lista dei tagli", "MXF, DNxHR HQ, con EDL e XML", Sym::Contagocce),
    ("tagli", "Lista dei tagli", "Per continuare altrove", "XML, FCPXML, EDL, OTIO, AAF", Sym::List),
];
const OVUNQUE: usize = 0;
const MEGLIO: usize = 1;
const WEB: usize = 2;
const VERTICALE: usize = 3;
const SUONO: usize = 4;
const COLORE: usize = 5;
const TAGLI: usize = 6;
/// Dove comincia ogni gruppo dell'elenco; e le quattro che bastano in Semplice.
const GRUPPI: [(&str, usize); 3] = [("GUARDARE", OVUNQUE), ("CONDIVIDERE", WEB), ("A CHI CI LAVORA", SUONO)];
const SEMPLICE: [usize; 4] = [OVUNQUE, WEB, VERTICALE, MEGLIO];

/// Una consegna chiesta e non ancora salvata.
pub(crate) struct InCoda {
    n: u32,
    nome: String,
    /// Quanto lavoro è, per dire quanto manca; quanto è fatto, da 0 a 1; e quando è cominciata.
    lavoro: f64,
    fatto: f64,
    da: Option<f64>,
    /// È pronta, ma il guscio deve ancora poterla salvare.
    pronta: bool,
    /// Quale consegna e che versione, se prima non c'era: annullandola non resta fra le uscite.
    prima: Option<(usize, u32)>,
}
/// Com'è andata una consegna.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Esito {
    Rotta,
    /// Non c'è più posto dove scriverla.
    Piena,
    /// C'è, e si salva con [`Uscita::Prendi`].
    Pronta,
    Salvata,
}
/// Una che è già uscita: quale, che versione, com'era il film (la voce del diario) e quando.
pub(crate) struct Uscito {
    k: usize,
    v: u32,
    capo: u32,
    ora: u64,
}

/// Quanti kbit al secondo perché un H.264 sia bello: quelli che chiede YouTube a chi gli manda un filmato.
fn kbps((w, h): (u32, u32), al_secondo: f64) -> u32 {
    let k = (w * h) as f64 / (1920.0 * 1080.0);
    (8000.0 * libm::pow(k, if k > 1.0 { 1.15 } else { 0.6 }) * if al_secondo > 31.0 { 1.5 } else { 1.0 }) as u32
}
fn quanto_pesa(byte: f64) -> String {
    match byte / 1e6 {
        m if m >= 1000.0 => format!("{:.1} GB", m / 1000.0).replace('.', ","),
        m => format!("{} MB", (m as u32).max(1)),
    }
}
fn quanto_manca(s: f64) -> String {
    match s as u32 + 1 {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h {} min", s / 3600, s / 60 % 60),
    }
}
/// Un nome che va bene per un file in ogni sistema.
fn per_file(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let s = s.trim_matches(|c| c == ' ' || c == '.');
    if s.is_empty() { "Film".into() } else { s.into() }
}

impl Moviola {
    /// Il tratto che esce: fra entrata e uscita, o tutto il film.
    fn tratto(&self) -> (Tempo, Tempo) {
        let lungo = self.film.lunga(self.serie());
        (self.v.entrata.unwrap_or(0).min(lungo), self.v.uscita.unwrap_or(lungo).min(lungo))
    }
    /// Le misure fra cui si sceglie: la prima è quella giusta per chi la riceve.
    fn misure_di(&self, k: usize) -> Vec<(u32, u32)> {
        if k == VERTICALE {
            return vec![(1080, 1920), (1080, 1350), (1080, 1080)];
        }
        let f = self.formato();
        let corto = f.larga.min(f.alta).max(2);
        // Il film col lato corto lungo `n`: la forma resta la sua.
        let col = |n: u32| (((f.larga * n) as f64 / corto as f64 / 2.0 + 0.5) as u32 * 2, ((f.alta * n) as f64 / corto as f64 / 2.0 + 0.5) as u32 * 2);
        let sua = match k { OVUNQUE => corto.min(1080), SUONO => corto.min(720), _ => corto };
        let mut v = vec![col(sua)];
        v.extend([corto, 2160, 1080, 720].map(col).into_iter().filter(|x| *x != col(sua)));
        v.dedup();
        v
    }
    /// La versione che uscirebbe adesso: sale da sola, ma solo se il film è cambiato da quando è uscito.
    fn versione(&self) -> u32 {
        let v = self.usciti.as_deref().unwrap_or(&[]);
        v.iter().rev().find(|u| u.capo == self.diario.capo()).map_or_else(|| v.iter().map(|u| u.v).max().unwrap_or(0) + 1, |u| u.v)
    }
    /// Ciò che è uscito sta nel diario, fra i gesti: si legge la prima volta che serve.
    pub(crate) fn leggi_usciti(&mut self) {
        if self.usciti.is_none() {
            let mut u: Vec<Uscito> = vec![];
            for x in self.diario.storia(&mut *self.carte[0]).iter().filter(|v| v.specie == Specie::Versione) {
                // «v3 Per il web» è uscita, «-3 Per il web» poi no.
                let Some((k, v)) = x.nome.split_once(' ').and_then(|(n, nome)| Some((CONSEGNE.iter().position(|c| c.1 == nome)?, n.trim_start_matches('v').parse::<i32>().ok()?))) else { continue };
                u.retain(|x| (x.k, x.v) != (k, v.unsigned_abs()));
                if v > 0 {
                    u.push(Uscito { k, v: v as u32, capo: x.da, ora: x.ora });
                }
            }
            self.usciti = Some(u);
        }
    }
    /// La consegna `n` non esce più.
    fn ritira(&mut self, n: u32) {
        let Some(i) = self.coda.iter().position(|c| c.n == n) else { return };
        if let Some((k, v)) = self.coda.remove(i).prima {
            self.diario.versione(&format!("-{v} {}", CONSEGNE[k].1), self.data, &mut *self.carte[0]);
            self.usciti.get_or_insert_default().retain(|x| (x.k, x.v) != (k, v));
            self.pareggia();
        }
    }
    fn nome_di(&self, k: usize) -> String {
        format!("{} v{} {}", per_file(&self.film.titolo().nome), self.versione(), CONSEGNE[k].1.to_lowercase())
    }
    /// I file di una consegna.
    fn ordini(&self, k: usize) -> Vec<Ordine> {
        let ((da, a), f, nome) = (self.tratto(), self.formato(), self.nome_di(k));
        let al_secondo = f.fps.n as f64 / f.fps.d.max(1) as f64;
        let m = self.misure_di(k);
        let misura = m[self.v.misure[k].min(m.len() - 1)];
        let o = |nome: String, come| Ordine { nome, come, misura, da, a };
        let mp4 = |k: f64| o(format!("{nome}.mp4"), Come::Mp4((kbps(misura, al_secondo) as f64 * k) as u32));
        let lista = |i: usize| o(format!("{nome}.{}", FORMATI[i].1), Come::Scambio(i as u32));
        match k {
            OVUNQUE => vec![mp4(1.25)],
            MEGLIO => vec![o(format!("{nome}.mov"), Come::Mov)],
            SUONO => {
                let mut v = vec![mp4(1.0)];
                let tracce = self.film.tracce(self.serie());
                let suoni = tracce.iter().filter(|t| t.1.specie == "a" && !t.1.muta && self.film.tutti::<Pezzo>().any(|(_, p)| p.traccia == t.0 && !p.spento));
                v.extend(suoni.enumerate().map(|(i, t)| o(format!("{nome} A{} {}.wav", i + 1, per_file(&t.1.nome)), Come::Wav(t.0))));
                if v.len() > 1 {
                    v.insert(1, o(format!("{nome}.aaf"), Come::Aaf));
                }
                v
            }
            COLORE => vec![o(format!("{nome}.mxf"), Come::Mxf), lista(2), lista(0)],
            TAGLI if self.v.misure[k] > 0 => vec![lista((self.v.misure[k] - 1).min(FORMATI.len() - 1))],
            TAGLI => (0..FORMATI.len()).map(lista).collect(),
            _ => vec![mp4(1.0)],
        }
    }
    /// Quanti byte, più o meno.
    fn pesa(&self, k: usize) -> f64 {
        let f = self.formato();
        let secondi = |o: &Ordine| (o.a - o.da) as f64 / SECONDO as f64;
        self.ordini(k).iter().map(|o| match o.come {
            Come::Mp4(k) => secondi(o) * (k + AAC) as f64 * 125.0,
            Come::Mov | Come::Mxf => secondi(o) * (DnxEncoder::size(o.misura.0, o.misura.1, Profile::Hq) as f64 * f.fps.n as f64 / f.fps.d.max(1) as f64 + 288_000.0),
            Come::Wav(_) => secondi(o) * 288_000.0,
            Come::Aaf => suoni(&self.film, self.serie(), (o.da, o.a)).iter().map(|s| s.campioni as f64 * 3.0).sum(),
            Come::Scambio(_) => 0.0,
        }).sum()
    }
    /// Il primo istante, nel tratto, dove non si vede niente.
    fn buco(&self) -> Option<Tempo> {
        let (s, (da, a)) = (self.serie(), self.tratto());
        let mut t = da;
        for (_, p) in self.film.fila(self.film.prima(s)) {
            if p.a > t && t < a && self.film.strati(s, 0, t).is_empty() {
                return Some(t);
            }
            t = t.max(p.fine());
        }
        (t < a && self.film.strati(s, 0, t).is_empty()).then_some(t)
    }
    /// Che cosa non passa tale e quale nei file per gli altri programmi: si riguarda solo se il film è cambiato.
    fn guarda_perde(&mut self) {
        let (k, f, s) = (self.v.consegna, &self.film, self.serie());
        let chiave = (self.diario.capo(), k, self.v.misure[k]);
        if self.perde.0 != chiave {
            let ordini = self.ordini(k);
            let v = ordini.iter().filter_map(|o| match o.come {
                Come::Scambio(i) => Some((FORMATI[i as usize].1.to_uppercase(), scrivi(f, s, FORMATI[i as usize].0, 0)?.1)),
                Come::Aaf => {
                    let vuoti = vec![Dato::Qui(vec![]); suoni(f, s, (o.da, o.a)).len()];
                    Some(("AAF".into(), chiudi(f, s, (o.da, o.a), 0, &mut Nastro::default(), Some(vuoti)).1))
                }
                _ => None,
            });
            self.perde = (chiave, v.filter(|x| !x.1.voci.is_empty()).collect());
        }
    }
    /// Che cosa guardare prima di consegnare: se va bene, che cosa si legge, e il pulsante che ci pensa.
    fn controlli(&self) -> Vec<(bool, String, Option<(&'static str, Cosa)>)> {
        let mut v = vec![];
        let mut soli: Vec<_> = self.film.tutti::<Pezzo>().filter_map(|(_, p)| self.film.get::<Ripresa>(p.fonte).map(|r| if r.madre != 0 { r.madre } else { p.fonte })).collect();
        soli.sort();
        soli.dedup();
        soli.retain(|r| self.sala.filmato(*r).is_none());
        match soli.len() {
            0 => v.push((true, "Ci sono i file di tutte le riprese".into(), None)),
            n => v.push((false, if n == 1 { "Manca il file di una ripresa: lì resta il nero".into() } else { format!("Mancano i file di {n} riprese: lì resta il nero") }, Some(("Cerca", Cosa::Cmd("importa", 0))))),
        }
        v.push(match self.buco() {
            Some(t) => (false, format!("Un buco nero a {}", ora(t, None)), Some(("Vai", Cosa::Cmd("vai-t", t)))),
            None => (true, "Nessun buco nero nel film".into(), None),
        });
        if let Some(((ultimo, _), altri)) = self.perde.1.split_last().filter(|_| self.perde.0 .1 == self.v.consegna) {
            let altri = altri.iter().map(|x| &x.0[..]).collect::<Vec<_>>().join(", ");
            v.push((false, format!("Non tutto passa in {altri}{}{ultimo}", if altri.is_empty() { "" } else { " e " }), Some(("Vedi", Cosa::Cmd("perde", 0)))));
        }
        v
    }

    /// Mette in coda la consegna che si chiama così (`web`, `suono`…).
    pub fn consegna(&mut self, chi: &str) {
        if let Some(k) = CONSEGNE.iter().position(|c| c.0 == chi) {
            self.esporta(vec![k]);
        }
    }
    pub(crate) fn esporta(&mut self, quali: Vec<usize>) {
        self.leggi_usciti();
        let v = self.versione();
        for k in quali {
            let (nome, ordini) = (self.nome_di(k), self.ordini(k));
            if self.tratto().0 >= self.tratto().1 || self.coda.iter().any(|c| c.nome == nome) {
                continue;
            }
            // Il diario tiene com'era il film in ogni versione uscita: ci si può sempre tornare.
            self.diario.versione(&format!("v{v} {}", CONSEGNE[k].1), self.data, &mut *self.carte[0]);
            let u = self.usciti.get_or_insert_default();
            let quante = u.len();
            u.retain(|x| (x.k, x.v) != (k, v));
            let prima = (u.len() == quante).then_some((k, v));
            u.push(Uscito { k, v, capo: self.diario.capo(), ora: self.data });
            self.chieste += 1;
            let lavoro = ordini.iter().map(|o| if matches!(o.come, Come::Wav(_) | Come::Aaf | Come::Scambio(_)) { 1.0 } else { (o.a - o.da) as f64 / SECONDO as f64 * (o.misura.0 * o.misura.1) as f64 }).sum();
            self.uscite.push(Uscita::Esporta(self.chieste, nome.clone(), richiesta(&self.film, &self.sala, &ordini, self.data)));
            self.coda.push(InCoda { n: self.chieste, nome, lavoro, fatto: 0.0, da: None, pronta: false, prima });
        }
        self.pareggia();
        self.rifai = TUTTE;
    }
    /// Il guscio dice a che punto è la consegna `n`, da 0 a 1; `ora` in millisecondi.
    pub fn esportando(&mut self, n: u32, fatto: f64, ora: f64) {
        if let Some(c) = self.coda.iter_mut().find(|c| c.n == n) {
            (c.fatto, c.da) = (fatto, c.da.or(Some(ora)));
            self.ora = ora;
            self.rifai |= if self.menu.is_some() { TUTTE } else { 1 << Quale::Titolo as u32 | (self.v.pagina as u32) << Quale::Aspetto as u32 };
        }
    }
    pub fn esportata(&mut self, n: u32, come: Esito) {
        let Some(c) = self.coda.iter_mut().find(|c| c.n == n) else { return };
        let nome = &c.nome;
        self.pillola = match come {
            Esito::Rotta => format!("«{nome}» non è riuscito: un file non si legge più"),
            Esito::Piena => format!("«{nome}» non è riuscito: il disco è pieno"),
            Esito::Pronta => format!("«{nome}» è pronto"),
            Esito::Salvata => format!("«{nome}» è salvato"),
        };
        match come {
            Esito::Pronta => (c.pronta, c.fatto) = (true, 1.0),
            Esito::Salvata => self.coda.retain(|c| c.n != n),
            _ => self.ritira(n),
        }
        if self.coda.is_empty() && self.menu.as_ref().is_some_and(|m| m.foglio == 2) {
            self.menu = None;
        }
        self.rifai = TUTTE;
    }
    /// Una consegna chiesta da un altro film, che esce ancora mentre si lavora a questo.
    pub fn eredita(&mut self, n: u32, nome: &str, pronta: bool) {
        self.chieste = self.chieste.max(n);
        self.coda.push(InCoda { n, nome: nome.into(), lavoro: 1.0, fatto: 0.0, da: None, pronta, prima: None });
    }
    /// L'avviso in fondo si è visto abbastanza.
    pub fn basta_avviso(&mut self) {
        self.pillola.clear();
        self.rifai |= 1 << Quale::Tempo as u32;
    }
    /// Quanti secondi mancano a quelle in coda fino alla `i`, se già si sa: si misura su quella che sta uscendo.
    fn resta(&self, i: usize) -> Option<f64> {
        let c = self.coda.iter().find(|c| !c.pronta)?;
        let passati = (self.ora - c.da?) / 1000.0;
        (c.fatto > 0.0 && passati > 0.5).then(|| self.coda[..=i].iter().map(|c| c.lavoro * (1.0 - c.fatto)).sum::<f64>() * passati / (c.lavoro * c.fatto))
    }

    pub(crate) fn fai_consegna(&mut self, c: &str, n: i64) {
        let k = (n as usize).min(CONSEGNE.len() - 1);
        match c {
            "esporta" => {
                self.leggi_usciti();
                match self.v.modo {
                    0 => self.foglio(1),
                    _ if self.v.pagina == 1 => self.fai("esci", 0),
                    _ => self.fai("pagina", 1),
                }
            }
            "pagina" => (self.v.pagina, self.v.mat_giu, self.v.asp_giu) = (n as u8, 0, 0),
            "consegna" => {
                self.v.consegna = k;
                if self.v.modo == 0 {
                    return self.foglio(1);
                }
                if self.v.escono.count_ones() < 2 {
                    self.v.escono = 1 << k;
                }
            }
            "esce" => {
                self.v.escono ^= 1 << k;
                self.v.consegna = k;
            }
            "misura" => self.v.misure[self.v.consegna] = n as usize,
            "esci" => {
                let v = if self.v.modo == 0 || self.v.escono == 0 { 1 << self.v.consegna } else { self.v.escono };
                self.esporta((0..CONSEGNE.len()).filter(|k| v >> k & 1 == 1).collect());
            }
            "in-coda" => self.foglio(2),
            "perde" => self.resoconto(&self.perde.1.clone()),
            "basta" => {
                self.uscite.push(Uscita::Basta(n as u32));
                self.ritira(n as u32);
                if self.v.modo == 0 && !self.coda.is_empty() {
                    self.foglio(2);
                }
            }
            "prendi" => self.uscite.push(Uscita::Prendi(n as u32)),
            "vai-t" => self.vai(n),
            _ => {
                self.ferma();
                let ora = self.data;
                self.diario.vai(&mut self.film, n as u32, ora, "Torna a una versione uscita", &mut *self.carte[0]);
                self.pareggia();
                self.dopo_un_gesto();
            }
        }
        self.rifai = TUTTE;
    }

    // ---- come si vede

    /// Una riga: segno, nome, a che serve. Torna dove si può scrivere a destra.
    fn riga(&self, d: &mut Penna, r: Rect, k: usize, stretto: i32) -> Rect {
        let (_, nome, dice, _, segno) = CONSEGNE[k];
        if k == self.v.consegna || d.p.tocco(r) > 0 {
            d.p.rrect(r, 7, if k == self.v.consegna { ALZATA } else { VIVA });
        }
        d.zona(r, Cosa::Cmd("consegna", k as i64));
        d.segno(Rect::new(r.x + stretto, r.y, 16, r.h), 15, segno, INK);
        let testo = Rect::new(r.x + stretto + 28, r.cy() - 17, r.w - stretto - 28 - 62, 18);
        d.testo(testo, 13, nome, INK, k == self.v.consegna);
        d.testo(Rect::new(testo.x, r.cy(), testo.w + if stretto < 10 { 32 } else { 0 }, 16), 11, dice, INK2, false);
        r.inset_xy(10, 0)
    }
    /// Fra che cosa si sceglie per la consegna che si guarda, e che cosa si legge accanto.
    pub(crate) fn scelte_consegna(&self) -> Vec<(String, &'static str)> {
        let k = self.v.consegna;
        if k == TAGLI {
            let mut v = vec![("Tutti".into(), "")];
            v.extend(FORMATI.iter().map(|f| (f.2.into(), "")));
            return v;
        }
        let f = self.formato();
        let dice = |i: usize, m: (u32, u32)| match k { VERTICALE => ["Storie", "Pagina", "Quadrato"][i], _ if m == (f.larga, f.alta) => "Come il film", _ => "" };
        self.misure_di(k).into_iter().enumerate().map(|(i, m)| (format!("{} × {}", m.0, m.1), dice(i, m))).collect()
    }
    /// Le consegne in coda, con quanto manca. Torna dove finisce.
    fn disegna_coda(&self, d: &mut Penna, r: Rect) -> i32 {
        for (i, c) in self.coda.iter().enumerate() {
            let q = Rect::new(r.x, r.y + 42 * i as i32, r.w, 38);
            d.tasto(Rect::new(q.r() - 22, q.y, 22, 22), Sym::Close, Cosa::Cmd("basta", c.n as i64), false, true);
            if c.pronta {
                d.testo(Rect::new(q.x, q.y, q.w - 100, 22), 12, &c.nome, INK, true);
                d.bottone(Rect::new(q.r() - 86, q.y - 1, 58, 24), "Salva", Cosa::Cmd("prendi", c.n as i64), false);
                continue;
            }
            let resta = if self.coda[..i].iter().all(|c| c.pronta) { self.resta(i).map_or(String::new(), quanto_manca) } else { "dopo".into() };
            let fine = d.destra(Rect::new(q.x, q.y, q.w - 28, 22), 11, &resta, INK3);
            d.testo(Rect::new(q.x, q.y, fine - q.x - 8, 22), 12, &c.nome, INK, true);
            let b = Rect::new(q.x, q.y + 27, q.w, 3);
            d.p.rrect(b, 1, GIUNTO);
            d.p.rrect(Rect::new(b.x, b.y, (b.w as f64 * c.fatto) as i32, 3), 1, ACCENTO);
        }
        r.y + 42 * self.coda.len() as i32
    }
    /// Quanto manca a tutto, accanto ad Annulla: a toccarlo si apre la coda.
    pub(crate) fn anello(&self, d: &mut Penna, r: Rect) {
        let Some(ultima) = self.coda.len().checked_sub(1) else { return };
        if d.p.tocco(r) > 0 {
            d.p.rrect(r, 14, VIVA);
        }
        d.zona(r, Cosa::Cmd("in-coda", 0));
        if self.coda.iter().all(|c| c.pronta) {
            d.segno(Rect::new(r.x + 8, r.y, 16, r.h), 15, Sym::Download, ACCENTO);
            d.testo(Rect::new(r.x + 32, r.y, r.w - 34, r.h), 12, "Pronto", INK, false);
            return;
        }
        let (cx, cy) = (r.x + 16, r.cy());
        d.p.ring(cx, cy, 8, 2, SCELTA);
        let tutto: f64 = self.coda.iter().map(|c| c.lavoro).sum();
        let u = self.coda.iter().map(|c| c.lavoro * c.fatto).sum::<f64>() / tutto.max(1.0);
        let k = d.p.s as f32 / 256.0;
        let punto = |i: i32| {
            let (s, c) = libm::sincosf(i as f32 / 48.0 * core::f32::consts::TAU);
            ((cx as f32 + 7.0 * s) * k, (cy as f32 - 7.0 * c) * k)
        };
        for i in 0..(u * 48.0) as i32 {
            let (a, b) = (punto(i), punto(i + 1));
            d.p.line_dev(a.0, a.1, b.0, b.1, 2.0 * k, ACCENTO);
        }
        d.testo(Rect::new(r.x + 32, r.y, r.w - 34, r.h), 12, &self.resta(ultima).map_or("…".into(), quanto_manca), INK, false);
    }
    /// L'avviso di una consegna pronta, in fondo alla linea del tempo.
    pub(crate) fn disegna_avviso(&self, d: &mut Penna, r: Rect) {
        if !self.pillola.is_empty() {
            let l = (d.p.width_raw(13, &self.pillola, desk::text::Face::Ui, desk::text::Weight::Regular) + 40).min(r.w - 20);
            let q = Rect::new(r.cx() - l / 2, r.b() - 46, l, 34);
            d.p.shadow(q, 17, 18, 6, rgba(0, 140));
            d.p.rrect(q, 17, INK);
            d.centro(q.inset_xy(16, 0), 13, &self.pillola, GIUNTO, false);
        }
    }

    /// 1: il foglio di Semplice, quattro parole e via. 2: la coda.
    fn foglio(&mut self, n: u8) {
        self.menu = Some(crate::sopra::Menu { r: Rect::default(), voci: vec![], foglio: n });
    }
    pub(crate) fn disegna_foglio(&mut self, d: &mut Penna, n: u8) {
        let w = self.largo * 256 / self.s;
        let guaio = self.controlli().into_iter().find(|c| !c.0);
        let q = if n == 2 {
            Rect::new(12, 50, 320.min(w - 24), 58 + 42 * self.coda.len() as i32)
        } else {
            Rect::new((w - 319).max(8), 53, 310.min(w - 16), 268 + if guaio.is_some() { 34 } else { 0 })
        };
        d.p.shadow(q, 12, 24, 8, rgba(0, 150));
        d.p.rrect(q, 12, rgb(0x262626));
        d.p.stroke(q, 12, 1, SCELTA);
        d.zona(q, Cosa::Niente);
        if n == 2 {
            let y = self.disegna_coda(d, q.inset(14));
            let dice = if self.coda.iter().all(|c| c.pronta) { "Fatto: manca solo salvare" } else { "Escono com'era il film: intanto puoi montare" };
            d.testo(Rect::new(q.x + 14, y - 2, q.w - 28, 34), 11, dice, INK3, false);
            return;
        }
        let mut y = q.y + 10;
        for k in SEMPLICE {
            let r = self.riga(d, Rect::new(q.x + 10, y, q.w - 20, 48), k, 9);
            d.destra(r, 11, &quanto_pesa(self.pesa(k)), INK3);
            y += 50;
        }
        if let Some((_, s, Some((nome, cosa)))) = guaio {
            d.testo(Rect::new(q.x + 20, y + 4, q.w - 104, 26), 11, &s, rgb(0xD9A441), false);
            d.bottone(Rect::new(q.r() - 74, y + 5, 58, 24), nome, cosa, false);
            y += 34;
        }
        d.bottone(Rect::new(q.x + 16, y + 8, q.w - 32, 34), "Esporta", Cosa::Cmd("esci", 0), true);
    }

    /// L'elenco di chi può ricevere il film. Un clic la guarda, la casella la fa uscire insieme alle altre.
    pub(crate) fn disegna_consegne(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        d.testo(Rect::new(r.x + 14, r.y + 7, r.w - 28, 18), 13, "Consegne", INK, true);
        d.testo(Rect::new(r.x + 14, r.y + 24, r.w - 28, 16), 11, "Più d'una insieme, se vuoi", INK3, false);
        let corpo = Rect::new(r.x, r.y + 44, r.w, r.h - 44);
        let vecchio = d.p.clip_to(corpo);
        let mut y = corpo.y - self.v.mat_giu;
        for k in 0..CONSEGNE.len() {
            if let Some(g) = GRUPPI.iter().find(|g| g.1 == k) {
                d.testo(Rect::new(r.x + 14, y + 6, r.w - 28, 22), 10, g.0, INK3, true);
                y += 30;
            }
            let q = self.riga(d, Rect::new(r.x + 6, y, r.w - 12, 42), k, 8);
            let (c, su) = (Rect::new(q.r() - 16, q.cy() - 8, 16, 16), self.v.escono >> k & 1 == 1);
            d.p.rrect(c, 4, if su { ACCENTO } else { VIVA });
            if su {
                d.segno(c, 11, Sym::Check, SU_ACCENTO);
            } else {
                d.p.stroke(c, 4, 1, SCELTA);
            }
            d.zona(c.inset(-8), Cosa::Cmd("esce", k as i64));
            y += 44;
        }
        self.mat_lungo = y + 8 + self.v.mat_giu - corpo.y;
        d.p.restore(vecchio);
    }

    /// La consegna che si guarda: come si chiama, com'è, che cosa controllare, la coda e ciò che è già uscito.
    pub(crate) fn disegna_dettagli(&mut self, d: &mut Penna, r: Rect) {
        self.leggi_usciti();
        self.guarda_perde();
        d.p.fill(r, CARTA);
        let (k, (da, a)) = (self.v.consegna, self.tratto());
        let (_, nome, dice, come, _) = CONSEGNE[k];
        d.testo(Rect::new(r.x + 14, r.y + 7, r.w - 28, 18), 13, nome, INK, true);
        d.testo(Rect::new(r.x + 14, r.y + 24, r.w - 28, 16), 11, dice, INK3, false);
        let corpo = Rect::new(r.x, r.y + 44, r.w, r.h - 44);
        d.p.fill(Rect::new(corpo.x, corpo.y, corpo.w, 1), LINEA);
        let vecchio = d.p.clip_to(Rect::new(corpo.x, corpo.y + 1, corpo.w, corpo.h - 1));
        let (x, l) = (r.x + 14, r.w - 28);
        let mut y = corpo.y + 10 - self.v.asp_giu;
        d.testo(Rect::new(x, y, l, 20), 13, &self.nome_di(k), INK, true);
        let peso = self.pesa(k);
        d.testo(Rect::new(x, y + 18, l, 18), 11, &if peso > 0.0 { format!("{come}, {}", quanto_pesa(peso)) } else { come.into() }, INK3, false);
        y += 44;
        let f = self.formato();
        let i = self.v.misure[k];
        let mut righe = vec![];
        if k == TAGLI {
            righe.push(("Formato", if i == 0 { "Tutti".into() } else { FORMATI[(i - 1).min(FORMATI.len() - 1)].1.to_uppercase() }, true));
        } else {
            let m = self.misure_di(k);
            let m = m[i.min(m.len() - 1)];
            righe.push((if k == SUONO { "Filmato guida" } else { "Immagine" }, format!("{} × {}", m.0, m.1), true));
            righe.push(("Fotogrammi", format!("{} al secondo", crate::aspetto::tondo(f.fps.n as f64 / f.fps.d.max(1) as f64, 3)), false));
            righe.push(("Suono", if k == SUONO { format!("{} tracce", self.ordini(k).iter().filter(|o| matches!(o.come, Come::Wav(_))).count()) } else { "Stereo, 48 kHz".into() }, false));
        }
        let tutto = self.v.entrata.is_none() && self.v.uscita.is_none();
        righe.push(("Tratto", format!("{}, {}", if tutto { "Tutto il film" } else { "Fra i segni" }, ora(a - da, None)), false));
        for (n, v, si_cambia) in righe {
            d.testo(Rect::new(x, y, 100, 28), 12, n, INK2, false);
            if si_cambia {
                d.tendina(Rect::new(x, y + 2, l, 24), "", &v, Cosa::Cmd("menu", 3));
            } else {
                d.destra(Rect::new(x, y, l - 10, 28), 12, &v, INK);
            }
            y += 28;
        }
        let titolo = |d: &mut Penna, y: i32, s: &str| {
            d.p.fill(Rect::new(r.x, y + 8, r.w, 1), LINEA);
            d.testo(Rect::new(x, y + 15, l, 22), 10, s, INK3, true);
            y + 42
        };
        y = titolo(d, y, "PRIMA DI CONSEGNARE");
        for (bene, s, fa) in self.controlli() {
            d.p.circle(x + 7, y + 10, 7, if bene { SCELTA } else { rgb(0xD9A441) });
            d.segno(Rect::new(x, y + 3, 14, 14), 10, if bene { Sym::Check } else { Sym::Minus }, if bene { INK } else { GIUNTO });
            // Se è lunga va su due righe.
            let largo = l - 24 - if fa.is_some() { 66 } else { 0 };
            for s in a_capo(d, &s, largo) {
                d.testo(Rect::new(x + 24, y, largo, 20), 12, &s, INK2, false);
                y += 17;
            }
            if let Some((n, c)) = fa {
                d.bottone(Rect::new(r.r() - 14 - 58, y - 19, 58, 24), n, c, false);
            }
            y += 11;
        }
        let quante = self.v.escono.count_ones().max(1);
        let s = if quante > 1 { format!("Esporta {quante} consegne") } else { "Esporta".into() };
        let largo = d.p.width_raw(12, &s, desk::text::Face::Ui, desk::text::Weight::Bold) + 32;
        d.bottone(Rect::new(x, y + 8, largo, 30), &s, Cosa::Cmd("esci", 0), true);
        let escono = if self.v.escono == 0 { 1 << k } else { self.v.escono };
        let peso: f64 = (0..CONSEGNE.len()).filter(|k| escono >> k & 1 == 1).map(|k| self.pesa(k)).sum();
        if peso > 0.0 {
            d.testo(Rect::new(x + largo + 12, y + 8, l - largo - 12, 30), 11, &quanto_pesa(peso), INK3, false);
        }
        y += 52;
        y = self.disegna_coda(d, Rect::new(x, y, l, 0));
        let usciti = self.usciti.as_deref().unwrap_or(&[]);
        if !usciti.is_empty() {
            y = titolo(d, y, "USCITE");
            for u in usciti.iter().rev().take(8) {
                let q = Rect::new(r.x + 6, y, r.w - 12, 38);
                let sopra = d.p.tocco(q) > 0;
                if sopra {
                    d.p.rrect(q, 7, VIVA);
                }
                d.segno(Rect::new(x, y, 16, 38), 15, CONSEGNE[u.k].4, INK2);
                d.testo(Rect::new(x + 28, y + 3, l - 28, 18), 12, &format!("{}, versione {}", CONSEGNE[u.k].1, u.v), INK, true);
                let altra = u.capo != self.diario.capo();
                d.testo(Rect::new(x + 28, y + 19, l - 28, 16), 11, &if sopra && altra { "Riporta il film com'era".into() } else { quando(self.data.saturating_sub(u.ora)) }, INK3, false);
                if altra {
                    d.zona(q, Cosa::Cmd("torna-a", u.capo as i64));
                }
                y += 40;
            }
        }
        self.asp_lungo = y + 10 + self.v.asp_giu - corpo.y;
        d.p.restore(vecchio);
    }
}

/// Quanto tempo fa.
fn quando(s: u64) -> String {
    let n = |n: u64, uno: &str, tanti: &str| if n == 1 { format!("{uno} fa") } else { format!("{n} {tanti} fa") };
    match s {
        0..60 => "Adesso".into(),
        60..3600 => n(s / 60, "Un minuto", "minuti"),
        3600..86400 => n(s / 3600, "Un'ora", "ore"),
        _ => n(s / 86400, "Un giorno", "giorni"),
    }
}
/// `s` in righe larghe al massimo `l`.
fn a_capo(d: &mut Penna, s: &str, l: i32) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for p in s.split(' ') {
        match v.last_mut() {
            Some(u) if d.p.width_raw(12, &format!("{u} {p}"), desk::text::Face::Ui, desk::text::Weight::Regular) <= l => *u += &format!(" {p}"),
            _ => v.push(p.into()),
        }
    }
    v
}
