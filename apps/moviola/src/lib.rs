//! Moviola, il programma (docs/moviola.md). Non sa dove gira: i file, il suono, l'orologio e la finestra li dà il guscio.
//!
//! Il guscio crea [`Moviola::nuova`], le dice la misura, le passa mano e tasti, e a ogni giro chiama nell'ordine
//! [`Moviola::giro`], [`Moviola::suono`] quando la coda si accorcia, [`Moviola::disegna`] e svuota `uscite`.
#![no_std]
extern crate alloc;

pub mod aspetto;
pub mod banco;
pub mod comandi;
pub mod componi;
pub mod consegna;
pub mod esporta;
mod linea;
mod mano;
pub mod materiale;
pub mod mescola;
pub mod pellicola;
pub mod prova;
#[cfg(test)]
mod prove;
mod ricorda;
mod sala;
mod sopra;
mod visore;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec, vec::Vec};
use banco::*;
use desk::{
    geom::{rgb, Rect},
    icons::{AppIcon, Icons, Sym},
    paint::{Bitmap, Mano, Painter},
    text::Fonts,
};
use haiku_moviola::{
    diario::{self, Carta, Diario},
    film::{Film, Id, Passaggio, Pezzo, Ripresa, Serie},
    taglio::Lato,
    tempo::Tempo,
};
pub use mano::Modi;
use mano::Presa;
use mescola::{Mescola, HZ, PASSO};
use sala::Sala;
use sopra::{Campo, Menu};
use visore::Spia;

/// Che cosa il programma chiede al guscio.
#[derive(Clone, Debug, PartialEq)]
pub enum Uscita {
    /// Far scegliere dei file: arrivano con [`Moviola::arriva_file`].
    Scegli,
    /// Salvare un file: come si chiama e che cosa c'è dentro.
    Salva(String, Vec<u8>),
    /// Buttare il suono già dato e non ancora sentito.
    Zitto,
    /// Chiudere questo film e aprirne un altro: 0 uno nuovo, poi quelli di [`Moviola::altri`].
    Film(usize),
    /// Mettere in coda una consegna: il suo numero, come si chiama tutta insieme, e la richiesta per [`esporta::Consegna`].
    /// Il guscio dice a che punto è con [`Moviola::esportando`] e [`Moviola::esportata`].
    Esporta(u32, String, String),
    /// Quella consegna non serve più.
    Basta(u32),
    /// Salvare una consegna che è pronta.
    Prendi(u32),
    /// Ciò che dice [`Moviola::app`].
    App,
}

/// Come si guarda il film: è di chi monta, non sta nel film.
#[derive(Clone, Debug)]
pub struct Vista {
    /// 0 Semplice, 1 Avanzata, 2 Pro.
    pub modo: usize,
    pub t: Tempo,
    pub scelti: Vec<Id>,
    pub taglio: Option<(Id, Lato, bool)>,
    pub passa: Option<Id>,
    pub spinge: bool,
    pub unito: bool,
    pub aggancio: bool,
    /// 0 sceglie, 1 taglia, 2 scivola.
    pub attrezzo: u8,
    pub entrata: Option<Tempo>,
    pub uscita: Option<Tempo>,
    /// Entrata e uscita di ogni ripresa.
    pub segni: BTreeMap<Id, (Option<Tempo>, Option<Tempo>)>,
    pub ripresa: Option<Id>,
    /// Come è arrivata l'ultima: Invio lo rifà.
    pub arrivo: i64,
    /// La veduta della linea del tempo in ogni modalità.
    pub veduta: [usize; 3],
    /// Dove comincia la linea che si vede, quanti punti è un secondo, e quanto è scesa.
    pub da: Tempo,
    pub scala: f64,
    pub giu: i32,
    pub scheda_m: u8,
    pub mat_giu: i32,
    pub scheda_a: u8,
    pub asp_giu: i32,
    /// I gruppi chiusi dell'Aspetto, un bit per uno.
    pub chiusi: u32,
    /// Il verbo aperto in Semplice, da 1; 0 = nessuno.
    pub verbo: u8,
    /// Sotto l'immagine il tempo passato invece del timecode.
    pub scheda_tempo: bool,
    /// La pagina, in Avanzata e in Pro: 0 il montaggio, 1 esportare.
    pub pagina: u8,
    /// La consegna che si guarda, quelle che escono insieme (un bit per una), e la misura scelta per ognuna: 0 la sua.
    pub consegna: usize,
    pub escono: u32,
    pub misure: [usize; consegna::CONSEGNE.len()],
}

/// Il film che va: da dove è partito, quanto veloce (−8…8) e quanti campioni si sono già dati al guscio.
pub(crate) struct Suona {
    pub da: Tempo,
    pub velo: i64,
    pub dati: i64,
}

pub struct Moviola {
    pub film: Film,
    pub(crate) diario: Diario,
    /// Le copie del diario: la prima è quella buona.
    pub(crate) carte: Vec<Box<dyn Carta>>,
    pub(crate) sala: Sala,
    pub v: Vista,
    pub uscite: Vec<Uscita>,
    /// I secondi dal 1970: lo dice il guscio, serve alla storia.
    pub data: u64,
    /// La finestra ha una barra del titolo sua? Se no la disegna Moviola.
    pub titolo: bool,
    /// Una tastiera del Mac: i tasti si scrivono coi suoi segni.
    pub mac: bool,
    /// L'ultima cosa da dire, nella riga in fondo.
    pub dice: String,
    /// Gli altri film di questa persona: li dice il guscio, che apre quello scelto.
    pub altri: Vec<String>,
    /// Quanti punti il titolo lascia a sinistra, ai pallini della finestra di chi ci ospita.
    pub pallini: i32,
    /// Due righe del menu Moviola, che dice il guscio: installarla come app, e dov'è salvato il film. Vuote non ci sono.
    pub app: String,
    pub salvato: String,

    pub px: Vec<u32>,
    pub largo: i32,
    pub alto: i32,
    /// Quanti pixel è un punto, su 256.
    pub(crate) s: i32,
    fonts: Option<Fonts>,
    icone: Option<Icons>,
    banchi: [Nodo; 3],
    posti: Vec<(Quale, Rect)>,
    giunti: Vec<Giunto>,
    zone: Vec<(Quale, Rect, Cosa)>,
    /// Le tessere da ridisegnare, un bit per una.
    pub(crate) rifai: u32,
    /// Dov'è disegnata la testina, e che cosa copre.
    coperto: Option<(Rect, Vec<u32>)>,
    pub(crate) mat_lungo: i32,
    /// Al prossimo disegno il Materiale scorre fino alla ripresa scelta.
    pub(crate) mostra: bool,
    pub(crate) asp_lungo: i32,

    pub(crate) spia: Option<Spia>,
    quadro: Bitmap,
    /// Di che cosa è l'immagine nel visore; e se non è ancora quella giusta, quanti fotogrammi erano usciti quando si è fatta.
    pub(crate) fatta: Option<((u64, Id, Tempo, i32, i32), Option<u32>)>,
    mescola: Mescola,
    pub(crate) suona: Option<Suona>,
    pub(crate) livelli: [f32; 2],
    prima: f64,

    pub(crate) appunti: Vec<Pezzo>,
    pub(crate) campo: Option<Campo>,
    pub(crate) menu: Option<Menu>,
    presa: Presa,
    /// In pixel: dov'è la mano e dove ha premuto; con che modificatori.
    dove: Option<(i32, i32)>,
    premuto: Option<(i32, i32)>,
    modi: Modi,
    /// Ciò che sta sotto la mano adesso.
    sotto: Option<(Quale, Rect, Cosa)>,
    pub(crate) fermate: Vec<Tempo>,
    pub(crate) guida: Option<Tempo>,
    pub(crate) lazo: Option<((i32, i32), (i32, i32))>,
    /// Mentre si tira un bordo si guarda il suo fotogramma, non la testina.
    pub(crate) sbircia: Option<Tempo>,

    /// Le consegne chieste e non ancora pronte, quante se ne sono chieste, ciò che è già uscito, e l'avviso di quella pronta.
    pub(crate) coda: Vec<consegna::InCoda>,
    pub(crate) chieste: u32,
    pub(crate) usciti: Option<Vec<consegna::Uscito>>,
    /// Che cosa non passa agli altri programmi, file per file; e com'erano il film e la consegna quando si è guardato.
    pub(crate) perde: ((u32, usize, usize), Vec<(String, haiku_scambio::Resoconto)>),
    pub(crate) pillola: String,
    pub(crate) ora: f64,
}

/// L'icona, per chi ci ospita: `lato` pixel per `lato`.
pub fn icona(lato: i32) -> Bitmap {
    Icons::new().app(AppIcon::Moviola, lato).clone()
}

impl Moviola {
    /// Apre il film scritto nelle `carte` (due copie dello stesso diario, o una), o ne comincia uno.
    pub fn nuova(mut carte: Vec<Box<dyn Carta>>, data: u64) -> Moviola {
        let aperto = {
            let mut v: Vec<&mut dyn Carta> = carte.iter_mut().map(|c| &mut **c as &mut dyn Carta).collect();
            diario::apri(&mut v)
        };
        let nuovo = aperto.is_none();
        let (i, d, film) = aperto.unwrap_or_else(|| (0, Diario::nuovo(), Film::nuovo("Il mio film", Serie { nome: "Film".into(), larga: 1920, alta: 1080, hz: HZ, ..Default::default() })));
        carte.swap(0, i);
        let v = Vista {
            modo: 0,
            t: 0,
            scelti: vec![],
            taglio: None,
            passa: None,
            spinge: true,
            unito: true,
            aggancio: true,
            attrezzo: 0,
            entrata: None,
            uscita: None,
            segni: BTreeMap::new(),
            ripresa: None,
            arrivo: 3,
            veduta: [0, 1, 2],
            da: 0,
            scala: 30.0,
            giu: 0,
            scheda_m: 0,
            mat_giu: 0,
            scheda_a: 0,
            asp_giu: 0,
            chiusi: 1 << 1,
            verbo: 0,
            scheda_tempo: false,
            pagina: 0,
            consegna: 2,
            escono: 1 << 2,
            misure: Default::default(),
        };
        let mut m = Moviola {
            film,
            diario: d,
            carte,
            sala: Sala::default(),
            v,
            uscite: vec![],
            data,
            titolo: true,
            mac: false,
            dice: String::new(),
            altri: vec![],
            pallini: 0,
            app: String::new(),
            salvato: String::new(),
            px: vec![],
            largo: 0,
            alto: 0,
            s: 256,
            fonts: Some(Fonts::banco()),
            icone: Some(Icons::new()),
            banchi: [di_serie(0), di_serie(1), di_serie(2)],
            posti: vec![],
            giunti: vec![],
            zone: vec![],
            rifai: TUTTE,
            coperto: None,
            mat_lungo: 0,
            mostra: false,
            asp_lungo: 0,
            spia: None,
            quadro: Bitmap { w: 0, h: 0, px: vec![].into() },
            fatta: None,
            mescola: Mescola::default(),
            suona: None,
            livelli: [0.0; 2],
            prima: 0.0,
            appunti: vec![],
            campo: None,
            menu: None,
            presa: Presa::No,
            dove: None,
            premuto: None,
            modi: Modi::default(),
            sotto: None,
            fermate: vec![],
            guida: None,
            lazo: None,
            sbircia: None,
            coda: vec![],
            chieste: 0,
            usciti: None,
            perde: Default::default(),
            pillola: String::new(),
            ora: 0.0,
        };
        if nuovo {
            m.segna("Film nuovo");
        } else {
            m.pareggia();
        }
        m
    }

    /// Finisce il gesto: lo scrive nelle due copie.
    pub(crate) fn segna(&mut self, nome: &str) {
        if self.diario.segna(&mut self.film, nome, self.data, &mut *self.carte[0]) {
            self.pareggia();
        }
        self.dopo_un_gesto();
    }
    pub(crate) fn pareggia(&mut self) {
        let (a, b) = self.carte.split_at_mut(1);
        for c in b {
            if !diario::allinea(&mut *a[0], &mut **c) {
                self.dice = "La seconda copia del film non si riesce a scrivere: controlla lo spazio".into();
            }
        }
    }
    /// Il film è cambiato: via ciò che non c'è più.
    pub(crate) fn dopo_un_gesto(&mut self) {
        let f = &self.film;
        self.v.scelti.retain(|i| f.get::<Pezzo>(*i).is_some());
        self.v.taglio = self.v.taglio.filter(|t| f.get::<Pezzo>(t.0).is_some());
        self.v.passa = self.v.passa.filter(|p| f.get::<Passaggio>(*p).is_some());
        self.v.ripresa = self.v.ripresa.filter(|r| f.get::<Ripresa>(*r).is_some());
        if self.spia.as_ref().is_some_and(|s| f.get::<Ripresa>(s.ripresa).is_none()) {
            self.spia = None;
        }
        self.v.t = self.v.t.min(f.lunga(self.serie())).max(0);
        self.rifai = TUTTE;
    }

    // ---- la finestra

    /// Chi può decodificare al posto nostro: va detto prima di dare i file.
    pub fn schede(&mut self, s: pellicola::Schede) {
        self.sala.schede = Some(s);
    }
    /// La finestra è larga e alta così, in pixel; `s` = quanti pixel è un punto, su 256.
    pub fn misura(&mut self, w: i32, h: i32, s: i32) {
        if (w, h, s) != (self.largo, self.alto, self.s) && w > 0 && h > 0 {
            (self.largo, self.alto, self.s) = (w, h, s.max(64));
            self.px = vec![0xFF00_0000 | FONDO; (w * h) as usize];
            let prima = self.posto(Quale::Tempo).is_none();
            self.ricalcola();
            if prima {
                self.tutto_in_vista();
            }
        }
    }
    /// Quanti byte ha il diario del film.
    pub fn lungo(&mut self) -> u64 {
        self.carte[0].lunga()
    }
    /// In pixel, la barra del titolo e poi ciò che dentro si tocca: altrove, chi ci ospita può spostare la finestra.
    /// Niente finché c'è un menu, che si chiude toccando ovunque.
    pub fn appigli(&self) -> Vec<Rect> {
        let t = self.posto(Quale::Titolo).filter(|_| self.menu.is_none());
        let zone = self.zone.iter().filter(|z| z.0 == Quale::Titolo).map(|z| z.1);
        let d = |v: i32| v * self.s / 256;
        t.into_iter().flat_map(|t| core::iter::once(t).chain(zone.clone())).map(|r| Rect::new(d(r.x), d(r.y), d(r.w), d(r.h))).collect()
    }
    /// Tutto da capo, al prossimo [`Moviola::disegna`].
    pub fn ridisegna(&mut self) {
        self.rifai = TUTTE;
    }
    pub fn in_moto(&self) -> bool {
        self.suona.is_some()
    }
    pub(crate) fn posto(&self, q: Quale) -> Option<Rect> {
        self.posti.iter().find(|p| p.0 == q).map(|p| p.1)
    }
    /// Rimette le tessere al loro posto.
    pub(crate) fn ricalcola(&mut self) {
        let (w, h) = (self.largo * 256 / self.s, self.alto * 256 / self.s);
        (self.posti, self.giunti) = (vec![], vec![]);
        self.zone.clear();
        self.coperto = None;
        let su = if self.titolo { 45 } else { 0 };
        if self.titolo {
            self.posti.push((Quale::Titolo, Rect::new(0, 0, w, su - 1)));
        }
        self.posti.push((Quale::Stato, Rect::new(0, h - 24, w, 24)));
        let (g, m) = if self.v.modo == 0 { (6, 6) } else { (1, 0) };
        let area = Rect::new(m, su + m, w - 2 * m, h - su - m - 25);
        stendi(&self.banchi[self.v.modo], area, g, &mut vec![], &mut self.posti, &mut self.giunti);
        self.fatta = None;
        self.rifai = TUTTE;
    }

    /// Ridisegna ciò che è cambiato. Torna i rettangoli di pixel da portare sullo schermo.
    pub fn disegna(&mut self) -> Vec<Rect> {
        let mut rifai = core::mem::take(&mut self.rifai);
        if (self.menu.is_some() || self.portata().is_some()) && rifai != 0 {
            rifai = TUTTE;
        }
        let (w, h) = (self.largo, self.alto);
        let (Some(mut fonts), Some(mut icone), true) = (self.fonts.take(), self.icone.take(), w > 0) else { return vec![] };
        let mut px = core::mem::take(&mut self.px);
        let mut sporchi: Vec<Rect> = vec![];
        // Quelli che si toccano fanno uno solo; gli altri no, perché portarli costa quanto sono grandi.
        let mut unisci = |r: Rect| match sporchi.iter_mut().find(|s| !s.intersect(&r).is_empty()) {
            Some(s) => *s = s.union(&r),
            None => sporchi.push(r),
        };
        let mano: Mano = self.dove.map(|m| (m, self.premuto)).filter(|_| self.menu.is_none() && !self.in_mano());
        let (s, mac, modo) = (self.s, self.mac, self.v.modo);
        // Ciò che la testina copriva torna al suo posto prima di toccare altro.
        if let Some((r, sotto)) = self.coperto.take() {
            for (y, riga) in sotto.chunks_exact(r.w as usize).enumerate() {
                let i = (r.y as usize + y) * w as usize + r.x as usize;
                px[i..i + r.w as usize].copy_from_slice(riga);
            }
            unisci(r);
        }
        macro_rules! penna {
            ($q:expr) => {{
                let mut p = Painter::new(&mut px, w, h, w as usize, s, Some(&mut fonts));
                p.mano = mano;
                Penna { p, ic: &mut icone, quale: $q, zone: vec![], mac }
            }};
        }
        if rifai == TUTTE {
            penna!(Quale::Stato).p.fill(Rect::new(0, 0, w * 256 / s + 1, h * 256 / s + 1), if modo == 0 { FONDO } else { GIUNTO });
        }
        self.zone.retain(|z| z.0 != Quale::Sopra && rifai >> z.0 as u32 & 1 == 0);
        for (q, r) in self.posti.clone() {
            if rifai >> q as u32 & 1 == 0 {
                continue;
            }
            let mut d = penna!(q);
            let dev = d.p.dev(r);
            d.p.clip_to(r);
            let tonda = modo == 0 && !matches!(q, Quale::Titolo | Quale::Stato);
            if tonda {
                d.p.prendi(r, 8);
            }
            match q {
                Quale::Titolo => self.disegna_titolo(&mut d, r),
                Quale::Materiale if modo > 0 && self.v.pagina == 1 => self.disegna_consegne(&mut d, r),
                Quale::Aspetto if self.v.pagina == 1 => self.disegna_dettagli(&mut d, r),
                Quale::Materiale => self.disegna_materiale(&mut d, r),
                Quale::Visore => self.disegna_visore(&mut d, r),
                Quale::Aspetto => self.disegna_aspetto(&mut d, r),
                Quale::Verbi => self.disegna_verbi(&mut d, r),
                Quale::Tempo => self.disegna_tempo(&mut d, r),
                Quale::Misure => self.disegna_misure(&mut d, r),
                Quale::Stato => self.disegna_stato(&mut d, r),
                Quale::Sopra => {}
            }
            if tonda {
                d.p.rendi();
            }
            self.zone.append(&mut d.zone);
            unisci(dev);
        }
        // La testina sta sopra la linea: di ciò che copre si tiene una copia.
        if let Some(t) = self.posto(Quale::Tempo) {
            let mut d = penna!(Quale::Tempo);
            let r = d.p.dev(self.testina_a()).intersect(&d.p.dev(t));
            drop(d);
            if !r.is_empty() {
                let riga = |y: i32| { let i = (y * w + r.x) as usize; i..i + r.w as usize };
                self.coperto = Some((r, (r.y..r.b()).flat_map(|y| px[riga(y)].iter().copied()).collect()));
                d = penna!(Quale::Tempo);
                d.p.clip_to(t);
                self.testina(&mut d);
                unisci(r);
            }
        }
        if self.menu.is_some() {
            let mut d = penna!(Quale::Sopra);
            d.p.mano = self.dove.map(|m| (m, self.premuto));
            self.disegna_menu(&mut d);
            // Finché c'è un menu si tocca solo lui.
            self.zone = core::mem::take(&mut d.zone);
            unisci(Rect::new(0, 0, w, h));
        } else if let Some((id, p)) = self.portata().filter(|_| rifai == TUTTE) {
            self.disegna_portata(&mut penna!(Quale::Sopra), id, p);
        }
        (self.px, self.fonts, self.icone) = (px, Some(fonts), Some(icone));
        if rifai == TUTTE {
            return vec![Rect::new(0, 0, w, h)];
        }
        sporchi.iter().map(|r| r.intersect(&Rect::new(0, 0, w, h))).filter(|r| !r.is_empty()).collect()
    }

    // ---- il tempo che passa

    /// Un giro: `ora` in millisecondi, `coda` = i campioni dati e non ancora sentiti. Lavora finché `fine` non dice basta.
    /// Vero se c'è altro da fare subito.
    pub fn giro(&mut self, ora: f64, coda: usize, fine: &dyn Fn() -> bool) -> bool {
        let passati = (ora - self.prima).clamp(0.0, 100.0) as f32;
        self.prima = ora;
        if let Some(s) = &self.suona {
            let (velo, t) = (s.velo, s.da + (s.dati - coda as i64).max(0) * PASSO * s.velo);
            let (film, serie, _) = self.in_vista();
            let lungo = film.lunga(serie);
            self.porta(t.clamp(0, lungo));
            if (velo > 0 && t >= lungo) || (velo < 0 && t <= 0) {
                self.ferma();
            }
            self.rifai |= 1 << Quale::Misure as u32;
        } else if self.livelli != [0.0; 2] {
            // Le colonnine scendono da sole.
            self.livelli = self.livelli.map(|l| if l < 0.01 { 0.0 } else { l * (1.0 - passati / 150.0).max(0.0) });
            self.rifai |= 1 << Quale::Misure as u32 | 1 << Quale::Visore as u32;
        }
        self.scorri_da_se(passati);
        let mut nuova = self.componi_ora();
        if self.fatta.is_none_or(|f| f.1.is_some()) && self.sala.raggiungi(fine) {
            nuova |= self.componi_ora();
        }
        if nuova {
            self.rifai |= 1 << Quale::Visore as u32;
        }
        if self.suona.is_some() {
            self.prepara();
            self.sala.raggiungi(fine);
        }
        if self.sala.lavora(fine) {
            self.rifai |= 1 << Quale::Tempo as u32 | 1 << Quale::Materiale as u32;
        }
        self.suona.is_some() || self.rifai != 0 || self.sala.aspetta() || self.livelli != [0.0; 2]
    }

    /// Il suono dei prossimi istanti, sinistra e destra alternati, a 48 kHz. Falso se il film è fermo.
    pub fn suono(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let Some(s) = &mut self.suona else { return false };
        let t = s.da + s.dati * PASSO * s.velo;
        s.dati += out.len() as i64 / 2;
        let velo = s.velo;
        let (film, serie) = self.spia.as_ref().map_or((&self.film, self.film.titolo().serie), |s| (&s.film, s.film.titolo().serie));
        let sala = &mut self.sala;
        self.mescola.somma(film, serie, 0, t, PASSO * velo, out, &mut |r, p, q, v| sala.suono_di(film, r, p, q, v), &mut |_, _| {});
        for (i, l) in self.livelli.iter_mut().enumerate() {
            *l = out.iter().skip(i).step_by(2).fold(*l * 0.8, |m, x| m.max(x.abs()));
        }
        true
    }

    /// Porta la testina di ciò che si guarda a `t`, senza fermare.
    fn porta(&mut self, t: Tempo) {
        match &mut self.spia {
            Some(s) => {
                s.t = t;
                self.rifai |= 1 << Quale::Visore as u32;
            }
            None if self.v.t != t => {
                self.v.t = t;
                self.rifai |= 1 << Quale::Visore as u32;
                if self.suona.is_some() {
                    self.segui_testina();
                }
            }
            None => {}
        }
    }
    /// Porta la testina a `t`, su un fotogramma. Se il film andava, continua da lì.
    pub(crate) fn vai(&mut self, t: Tempo) {
        let (film, serie, _) = self.in_vista();
        let t = film.get::<Serie>(serie).map_or(t, |s| s.fps.posa(t)).clamp(0, film.lunga(serie));
        let velo = self.suona.as_ref().map(|s| s.velo);
        self.porta(t);
        if let Some(v) = velo {
            self.va(v);
        }
        if self.spia.is_none() && matches!(self.presa, Presa::No) {
            self.segui_testina();
        }
        // I valori che cambiano nel tempo e i pezzi sotto la testina.
        self.rifai |= 1 << Quale::Aspetto as u32 | 1 << Quale::Verbi as u32;
    }
    pub(crate) fn va(&mut self, velo: i64) {
        let t = self.in_vista().2;
        self.uscite.push(Uscita::Zitto);
        self.suona = Some(Suona { da: t, velo, dati: 0 });
        self.rifai |= 1 << Quale::Visore as u32;
    }
    pub(crate) fn ferma(&mut self) {
        if self.suona.take().is_some() {
            self.uscite.push(Uscita::Zitto);
            let t = self.in_vista().2;
            self.vai(t);
        }
    }
    pub(crate) fn suona_o_ferma(&mut self) {
        if self.suona.is_some() {
            return self.ferma();
        }
        let (film, serie, t) = self.in_vista();
        // Dalla fine si ricomincia da capo.
        if t + film.get::<Serie>(serie).map_or(1, |s| s.fps.fot()) >= film.lunga(serie) {
            self.vai(0);
        }
        if self.in_vista().0.lunga(self.in_vista().1) > 0 {
            self.va(1);
        }
    }

    // ---- le tessere che non hanno un file loro

    fn disegna_titolo(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, if self.v.modo == 0 { FONDO } else { CARTA });
        d.p.fill(Rect::new(r.x, r.b() - 1, r.w, 1), LINEA);
        let y = r.y + 8;
        let q = Rect::new(r.x + 10 + self.pallini, y, 66, 28);
        d.p.rrect(q, if self.v.modo == 0 { 14 } else { 7 }, if self.v.modo == 0 { VIVA } else { rgb(0x242424) });
        let carta = &mut *self.carte[0];
        let (ann, rip) = (self.diario.prima(carta).is_some(), self.diario.dopo(carta).is_some());
        d.tasto(Rect::new(q.x + 2, y, 31, 28), Sym::Undo, Cosa::Cmd("annulla", 0), false, ann);
        d.tasto(Rect::new(q.x + 33, y, 31, 28), Sym::Redo, Cosa::Cmd("ripeti", 0), false, rip);
        self.anello(d, Rect::new(q.r() + 10, y, 84, 28));
        // A destra la modalità, poi il nome del film.
        let q = d.tendina(Rect::new(r.x, y, r.w - 12, 28), "Moviola", NOMI_MODI[self.v.modo], Cosa::Cmd("menu", 0));
        let nome = self.film.titolo().nome;
        let l = d.p.width_raw(13, &nome, desk::text::Face::Ui, desk::text::Weight::Bold).clamp(40, 260) + 16;
        let q = Rect::new(q.x - l - 10, y, l, 28);
        if !self.nel_campo(d, q, aspetto::Che::Film) {
            if d.p.tocco(q) > 0 {
                d.p.rrect(q, 7, VIVA);
            }
            d.centro(q, 13, &nome, INK, true);
            d.zona(q, Cosa::Numero(aspetto::Che::Film));
        }
        if self.v.modo > 0 {
            let l = |d: &mut Penna, s| d.p.width_raw(12, s, desk::text::Face::Ui, desk::text::Weight::Bold) + 24;
            let nomi = ["Montaggio", ["", "Esporta", "Finitura"][self.v.modo]];
            let x = r.cx() - (l(d, nomi[0]) + l(d, nomi[1])) / 2;
            let voci = [0, 1].map(|i| (None, nomi[i], Cosa::Cmd("pagina", i as i64)));
            d.segmenti(Rect::new(x, y, 0, 28), &voci, self.v.pagina as usize, (rgb(0x242424), ALZATA));
        } else if self.film.lunga(self.serie()) > 0 {
            d.bottone(Rect::new(q.x - 88, y, 78, 28), "Esporta", Cosa::Cmd("esporta", 0), true);
        }
    }

    fn disegna_verbi(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        let ids = self.scelti_ora();
        let Some(&id) = self.v.scelti.first().or(ids.first()) else {
            d.centro(r, 12, if self.film.tutti::<Ripresa>().next().is_none() { "" } else { "Tocca un pezzo del film per lavorarci" }, INK3, false);
            return;
        };
        let nome = self.detto(id);
        d.testo(Rect::new(r.x + 14, r.y + 10, 190, 20), 13, &nome, INK, true);
        d.testo(Rect::new(r.x + 14, r.y + 28, 190, 18), 11, &linea::ora(self.film.get::<Pezzo>(id).map_or(0, |p| p.lungo), None), INK3, false);
        if self.v.verbo == 4 {
            let q = Rect::new((r.cx() - 220).max(r.x + 210), r.cy() - 20, 440.min(r.w - 320), 40);
            if self.nel_campo(d, q, aspetto::Che::Testo) {
                d.bottone(Rect::new(q.r() + 10, r.cy() - 14, 68, 28), "Fatto", Cosa::Cmd("verbo", 0), false);
                return;
            }
        }
        if let Some((nome, voci)) = (self.v.verbo as usize).checked_sub(1).and_then(|i| APERTI.get(i)) {
            let l = voci.len() as i32 * 300;
            let mut x = (r.cx() - l / 2).max(r.x + 210);
            let _ = nome;
            for &c in *voci {
                self.riga_valore(d, Rect::new(x, r.cy() - 14, 300, 28), c, &ids);
                x += 300;
            }
            d.bottone(Rect::new((x + 6).min(r.r() - 80), r.cy() - 14, 68, 28), "Fatto", Cosa::Cmd("verbo", 0), false);
            return;
        }
        let suono = ids.iter().any(|i| self.suona_da_se(*i));
        let titolo = self.film.get::<Pezzo>(id).is_some_and(|p| p.genera == "titolo");
        let voci: Vec<_> = VERBI.iter().filter(|v| match v.2 { "Volume" => suono, "Velocità" => !titolo, "Inquadra" => self.vale(aspetto::Che::Scala, id).is_some(), "Testo" => titolo, _ => true }).collect();
        let largo: Vec<i32> = voci.iter().map(|v| d.p.width_raw(13, v.2, desk::text::Face::Ui, desk::text::Weight::Regular) + 38).collect();
        // Se non ci stanno, restano i segni.
        let solo_segni = largo.iter().sum::<i32>() > r.w - 420;
        let l: i32 = if solo_segni { 40 * voci.len() as i32 } else { largo.iter().sum() };
        let mut x = (r.cx() - l / 2).max(r.x + 200);
        for (v, l) in voci.into_iter().zip(largo) {
            let q = Rect::new(x, r.cy() - 16, if solo_segni { 38 } else { l }, 32);
            if d.p.tocco(q) > 0 {
                d.p.rrect(q, 8, VIVA);
            }
            d.segno(Rect::new(q.x + 8, q.y, 18, q.h), 16, v.1, INK);
            if !solo_segni {
                d.testo(Rect::new(q.x + 31, q.y, q.w - 32, q.h), 13, v.2, INK, false);
            }
            d.zona(q, Cosa::Cmd(v.0, v.3));
            x += if solo_segni { 40 } else { l };
        }
    }

    /// Quanto forte esce il suono, con la scala.
    fn disegna_misure(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        let q = Rect::new(r.x + 22, r.y + 16, 18, r.h - 46);
        let mut piu = -99.0f32;
        for (i, l) in self.livelli.into_iter().enumerate() {
            let c = Rect::new(q.x + 10 * i as i32, q.y, 8, q.h);
            d.p.fill(c, FONDO);
            let db = if l > 0.0 { 20.0 * libm::log10f(l) } else { -99.0 };
            piu = piu.max(db);
            for (da, a, colore) in [(-99.0, -6.0, rgb(0x8A8A8A)), (-6.0, 0.0, rgb(0xD9A441)), (0.0, 24.0, rgb(0xD0533F))] {
                if db > da {
                    let y = |db: f32| c.b() - (c.h as f32 * desk::banco::posto(db)) as i32;
                    let (y0, y1) = (y(db.min(a)), y(da));
                    d.p.fill(Rect::new(c.x, y0, c.w, y1 - y0), colore);
                }
            }
        }
        for db in [0, -6, -12, -18, -24, -30] {
            let y = q.b() - (q.h as f32 * desk::banco::posto(db as f32)) as i32;
            d.testo(Rect::new(q.r() + 8, y - 8, 30, 16), 11, &format!("{db}").replace('-', "−"), INK3, false);
        }
        d.centro(Rect::new(r.x, r.b() - 28, r.w, 22), 12, &desk::banco::in_db(piu), if piu > 0.0 { rgb(0xD0533F) } else { INK2 }, true);
    }

    fn disegna_stato(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, if self.v.modo == 0 { FONDO } else { CARTA });
        let f = self.formato();
        let s = format!("{} × {}, {} al secondo, {}", f.larga, f.alta, format!("{:.3}", f.fps.n as f64 / f.fps.d.max(1) as f64).trim_end_matches('0').trim_end_matches('.').replace('.', ","), linea::ora(self.film.lunga(self.serie()), None));
        let mut destra = r.r() - 12;
        if self.v.modo > 0 {
            destra = d.destra(Rect::new(r.x, r.y, r.w - 12, r.h), 11, &s, INK3) - 16;
        }
        let q = Rect::new(r.x + 14, r.y, destra - r.x - 14, r.h);
        if !self.dice.is_empty() {
            d.testo(q, 11, &self.dice, INK, false);
        } else if !materiale::vuoto(&self.film) {
            let t = |c: &str| d.scritto(c);
            let s = format!("{} riproduce    {} divide    {} annulla    {} tutto in vista", t("suona"), t("dividi"), t("annulla"), t("tutto"));
            d.testo(q, 11, &s, INK3, false);
        }
    }
}

const NOMI_MODI: [&str; 3] = ["Semplice", "Avanzata", "Pro"];
/// I verbi di Semplice: comando, segno, parola, numero.
const VERBI: [(&str, Sym, &str, i64); 7] = [
    ("dividi", Sym::Cut, "Dividi", 0),
    ("verbo", Sym::Volume, "Volume", 1),
    ("verbo", Sym::Clock, "Velocità", 2),
    ("verbo", Sym::Crop, "Inquadra", 3),
    ("scrivi", Sym::Edit, "Testo", 0),
    ("titolo", Sym::Testo, "Scritta", 0),
    ("elimina", Sym::Trash, "Elimina", 0),
];
/// Che cosa si regola dentro ognuno.
const APERTI: [(&str, &[aspetto::Che]); 3] = {
    use aspetto::Che;
    use haiku_moviola::valori::Par;
    [("Volume", &[Che::Par(Par::Volume)]), ("Velocità", &[Che::Velocita]), ("Inquadra", &[Che::Scala, Che::Par(Par::Giro)])]
};
