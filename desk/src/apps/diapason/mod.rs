//! Diapason (docs/diapason.md): scrivere, registrare e mixare musica. Il brano e il motore stanno in
//! `suite::diapason`; qui ci sono la finestra, i gesti e il suono che esce. Prima tappa della 0.1: il
//! brano con le tracce e il pannello di lato.
mod armonia;
mod automa;
mod canta;
pub mod consegna;
mod facile;
mod finestra;
mod mixer;
mod musica;
pub mod nastri;
mod note;
mod registra;
mod segna;
mod strumento;
mod suona;
mod tavola;
mod finito;
mod testo;
pub mod suoni;
mod vista;
mod vivo;

use crate::app::{App, AppKind, Chiede, Ctx, Cursor, Menu, MenuItem, Req, Stato};
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::raster::Mask;
use core::cell::RefCell;
use alloc::{collections::BTreeMap, format, string::String, sync::Arc, vec, vec::Vec};
use suite::diapason::{monta::Pezzo, scrivi::Mossa, studio, vento, Body, Groove, Kind as Suona, Player, Region, Song, CATS, PATCHES, TPQ, USCITA};
#[cfg(test)]
use suite::diapason::SALA;

/// Quante mosse si possono annullare.
const PASSI: usize = 60;

const SUONA: u16 = 4200;
const INIZIO: u16 = 4201;
const CICLO: u16 = 4202;
const METRONOMO: u16 = 4203;
const ANNULLA: u16 = 4204;
const RIPETI: u16 = 4205;
const TAGLIA: u16 = 4206;
const COPIA: u16 = 4207;
const INCOLLA: u16 = 4208;
const DOPPIA: u16 = 4209;
const DIVIDI: u16 = 4210;
const TOGLI: u16 = 4211;
const TUTTI: u16 = 4212;
const ADATTA: u16 = 4213;
const PIU: u16 = 4214;
const MENO: u16 = 4215;
const LATO: u16 = 4216;
const MUTO: u16 = 4217;
const SOLO: u16 = 4218;
const VIA: u16 = 4219;
const REGISTRATI: u16 = 4220;
const NOTE: u16 = 4221;
const ATEMPO: u16 = 4222;
const LEGATE: u16 = 4223;
const STACCATE: u16 = 4224;
const SCALA: u16 = 4225;
const OTTAVA_SU: u16 = 4226;
const OTTAVA_GIU: u16 = 4227;
const VIVO: u16 = 4228;
/// Da qui in poi, uno per voce: griglia delle note, traccia nuova, aggancio, tonalità, suono, traccia in trasparenza.
const GRIGLIA: u16 = 4230;
const NUOVA: u16 = 4240;
/// Registrare: il tasto rosso, la battuta di conteggio, tenere ciò che si è già suonato; la cartella delle prove.
const REGISTRA: u16 = 4250;
const CONTA: u16 = 4251;
const TIENI: u16 = 4252;
const CARTELLA: u16 = 4253;
const BUTTA: u16 = 4254;
const BUTTATE: u16 = 4255;
const AGGANCIO: u16 = 4260;
const TONO: u16 = 4270;
const SUONO: u16 = 4300;
const VELO: u16 = 4400;
/// La prova che si sente nel pezzo scelto, da 1; e quante ne stanno nel menu.
/// «Rifai solo quelle», e i tre colori (più 1, 2, 3).
const RIFAI: u16 = 4256;
const VOTO: u16 = 4256;
const PROVA: u16 = 4464;
const PROVE_MENU: usize = 35;
/// Da 4500 gli effetti (`mixer`); poi il momento e le scelte di un valore.
const CREA: u16 = 4530;
const MIXA: u16 = 4531;
const SCELTA: u16 = 4540;
/// Le linee sopra le corsie: volume, direzione, nessuna.
const LINEE_VOL: u16 = 4532;
const LINEE_PAN: u16 = 4533;
const LINEE_NO: u16 = 4534;

/// Ogni quanto si aggancia, in tick; `None` segue lo zoom.
const AGGANCI: [(&str, Option<u32>); 5] = [("Da sé", None), ("Battuta", Some(4 * TPQ)), ("Movimento", Some(TPQ)), ("Sedicesimo", Some(TPQ / 4)), ("Libero", Some(1))];

/// Che cosa c'è in un punto della finestra.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Zona {
    Voce(u16),
    Tempo,
    Tono,
    Agganci,
    Attrezzo(bool),
    Sezioni,
    Numeri,
    Testa(usize),
    Muto(usize),
    Solo(usize),
    /// R: la traccia risponde alle mani, pronta a registrare.
    Arma(usize),
    /// La cartella delle prove di una traccia, una sua riga (traccia e prova), un suo blocco, la prova scritta su un pezzo.
    Cartella(usize),
    Fila(usize, u8),
    Blocco(usize, u8, usize),
    /// Uno dei tre colori su un blocco, e una frase da rifare.
    Voto(usize, u8, usize, u8),
    Rifai(usize),
    Quale(Pezzo),
    Corsa(usize),
    Pan(usize),
    Nuova,
    // Il mixer: un canale, i suoi effetti, le mandate, il volume del brano (e quanti tick copre).
    Canale(usize),
    Piastra(usize, usize),
    Punto(usize, usize),
    Piu(usize),
    Mandata(usize, usize),
    Volume(Rect, u32),
    Fin(finestra::Fin),
    Armo(armonia::Cosa),
    Musi(musica::Cosa),
    /// Il pannello «Suono»: lo strumento da suonare.
    Stru(strumento::Cosa),
    Faci(facile::Cosa),
    Canta(canta::Cosa),
    /// Il brano che esce.
    Dai(consegna::Cosa),
    /// Il brano finito.
    Fine(finito::Cosa),
    Corsia(usize),
    /// La linea di volume o direzione di una traccia, e un suo punto; col posto della corsia.
    Linea(usize, Rect),
    Nodo(usize, usize, Rect),
    Pezzo(Pezzo),
    Suono,
    Cursore(usize),
    Guadagno,
    /// La barra che porta avanti e indietro nel brano, quando è ingrandito.
    Scorri,
    // Il pannello delle note: attrezzo, griglia, traccia in trasparenza, righello, le righe, una nota, la forza.
    Penna(bool),
    Griglia,
    Velo,
    Accordi,
    Rullo,
    Nota(usize),
    Forza,
    /// La forza delle note scelte, nel pannello di lato.
    ForzaScelte,
    /// Un tasto disegnato: di che traccia, e che nota.
    Tasto(usize, u8),
}

/// Che cosa sta facendo la mano.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Gesto {
    No,
    Testina,
    /// Il ciclo disegnato sulle sezioni, dalla battuta.
    Giro(u32),
    /// Un valore tirato su e giù: quale, da dove, da quanto.
    Tira(Zona, i32, i32),
    /// Un volume, dove la mano è.
    Volume(usize, Rect, bool),
    Sposta { x: i32, y: i32, dt: i64, di: i32, copia: bool, vivo: bool },
    Bordo { p: Pezzo, da: bool, at: u32 },
    Lazo { x: i32, y: i32, x1: i32, y1: i32 },
    /// La barra in fondo: da dove è partita la mano e dove si era.
    Scorri(i32, u32),
    /// Una mossa sulle note scelte: `i` è quella sotto la mano, `nuova` se è appena nata.
    Nota { m: Mossa, x: i32, y: i32, i: usize, copia: bool, nuova: bool, vivo: bool },
    LazoNote { x: i32, y: i32, x1: i32, y1: i32 },
    /// Il puntatore che suona i tasti disegnati.
    Dito,
    /// Un effetto preso per la piastra: si apre se si lascia fermo, se no va dove lo si posa.
    Piastra { c: usize, i: usize, x: i32, y: i32, copia: bool, vivo: bool },
    Mandata(usize, usize, Rect),
    /// Nella finestra di un effetto: la si sposta, o si tira un punto, la soglia, quanto effetto, un valore.
    Finestra { x: i32, y: i32 },
    Punto(usize),
    Soglia,
    Quanto(Rect),
    Valore { k: usize, y: i32, v: f32 },
    Differenza,
    /// Un punto di una linea in mano.
    Nodo(usize, usize, Rect),
    /// Il confine fra due accordi: dov'era, e dove la mano lo porta.
    Confine { at: u32, dove: u32 },
    /// Quanto forte e quanto ricco suona qualcuno: sul quadrato, o sulla sua traccia (il riquadro della corsia).
    Musica(musica::Cosa, Rect),
    /// Una corsa di Semplice.
    Corsa(facile::Quale, Rect),
    /// L'evidenziatore passato su una prova: quale, da dove, fin dove.
    Penna { n: u8, da: u32, a: u32 },
    /// Una frase del testo tirata per spostarla, o premuta per riscriverla.
    Verso { i: usize, x: i32, at: u32, vivo: bool },
    /// Un valore del brano finito.
    Fine(finito::Cosa),
}

pub struct Diapason {
    song: Song,
    file: Option<Id>,
    nome: String,
    modificato: bool,
    fatte: Vec<Song>,
    rifare: Vec<Song>,
    scelti: Vec<Pezzo>,
    /// I pezzi copiati, con la traccia da cui vengono.
    presi: Vec<(usize, Region)>,
    traccia: usize,
    testina: u32,
    /// Da dove si è partiti: fermando si torna lì.
    da: u32,
    motore: suona::Motore,
    suoni: suoni::Suoni,
    nastri: nastri::Nastri,
    rullo: note::Rullo,
    arm: armonia::Armonia,
    mus: musica::Musica,
    sn: strumento::Strumento,
    /// Semplice, e quello che le serve.
    facile: bool,
    /// Le linee che si vedono: di direzione (vero), di volume (falso), nessuna. E il punto su cui si è aperto il menu.
    auto: Option<bool>,
    nodo: (usize, Option<usize>),
    fac: facile::Facile,
    dita: vivo::Dita,
    presa: registra::Presa,
    /// La traccia di cui si vedono le prove, e la prova su cui si è aperto il menu.
    aperta: Option<usize>,
    fila: u8,
    /// Il blocco sotto il puntatore (traccia, prova, blocco), e a che cosa va il colore scelto dal menu.
    sopra: core::cell::Cell<Option<(usize, u8, usize)>>,
    mira_voto: Option<segna::Tratto>,
    prima: u32,
    /// Punti per battuta (in 1/64), primo tick che si vede, quanto si è scesi.
    zoom: i32,
    x0: u32,
    y0: i32,
    adattato: bool,
    forbici: bool,
    aggancio: usize,
    lato: bool,
    gesto: Gesto,
    zone: Vec<(Rect, Zona)>,
    titolo: Vec<(Rect, Zona)>,
    corsie: Rect,
    area: Rect,
    notte: bool,
    /// Le note di ogni pezzo già disegnate, finché il brano o lo zoom non cambiano.
    forme: RefCell<BTreeMap<(usize, usize, i32, i32), Arc<Mask>>>,
    chiede: Option<Chiede>,
    can: canta::Canto,
    con: consegna::Consegna,
    /// Che cosa si sta facendo: 0 si crea, 1 si mixa, 2 si registra a finestra intera.
    momento: u8,
    mx: mixer::Mixer,
    fin: Option<finestra::Finestra>,
    /// Quante volte il brano è cambiato: chi ne fa i conti sa quando rifarli.
    versione: u32,
    /// Il valore di cui è aperto il menu delle parole.
    scelta: usize,
    curve: RefCell<BTreeMap<Vec<u32>, Vec<f32>>>,
}

impl Diapason {
    pub fn new(fs: &Fs, file: Option<Id>) -> Diapason {
        let letto = file.and_then(|f| match &fs.node(f).kind {
            Kind::Text(t) => Song::from_text(t).ok(),
            _ => None,
        });
        let nome = file.filter(|_| letto.is_some()).map_or_else(|| "Brano".into(), |f| String::from(fs.node(f).name.trim_end_matches(".diapason")));
        // Un file che non si legge non si tocca: si apre un brano nuovo, col file lasciato dov'è.
        let file = file.filter(|_| letto.is_some());
        let mut d = Diapason {
            song: letto.unwrap_or_else(|| suite::diapason::gen::template("Progetto vuoto")),
            file, nome, modificato: false, fatte: Vec::new(), rifare: Vec::new(), scelti: Vec::new(), presi: Vec::new(), traccia: 0, testina: 0, da: 0,
            motore: suona::Motore::default(), suoni: suoni::Suoni::default(), nastri: nastri::Nastri::default(), rullo: note::Rullo::default(), arm: armonia::Armonia::default(), mus: musica::Musica::default(), sn: strumento::Strumento::default(), auto: None, nodo: (0, None), facile: false, fac: facile::Facile::default(), dita: vivo::Dita::default(), presa: registra::Presa::default(), aperta: None, fila: 0, sopra: Default::default(), mira_voto: None, prima: 0, zoom: 0, x0: 0, y0: 0, adattato: false, forbici: false, aggancio: 0, lato: true, gesto: Gesto::No,
            zone: Vec::new(), titolo: Vec::new(), corsie: Rect::default(), area: Rect::default(), notte: false, forme: RefCell::default(), chiede: None,
            can: canta::Canto::default(), con: Default::default(), momento: 0, mx: mixer::Mixer::default(), fin: None, versione: 1, scelta: 0, curve: RefCell::default(),
        };
        d.song.click = false;
        // Gli effetti di ogni canale si vedono tutti, e suonano come prima.
        d.song.esplicito();
        d
    }

    fn scegli_canale(&mut self, c: usize) {
        if c < self.song.tracks.len() {
            (self.traccia, self.mx.bus) = (c, None);
        } else if c <= USCITA {
            self.mx.bus = Some(c);
        }
    }
    /// Quanto manda il canale `c` alla sala (0) o all'eco (1), dove la mano è.
    fn manda(&mut self, c: usize, k: usize, r: Rect, x: i32) {
        let v = ((x - r.x) * 100 / r.w.max(1)).clamp(0, 100) as u8;
        if let Some(t) = self.song.canale_mut(c) {
            *[&mut t.fx.reverb, &mut t.fx.echo][k] = v;
            (self.motore.vecchio, self.modificato) = (true, true);
        }
    }

    /// Una mossa sul brano, che si può annullare.
    fn cambia(&mut self, f: impl FnOnce(&mut Song)) {
        self.ricorda();
        f(&mut self.song);
        self.song.esplicito();
        self.toccato();
    }
    fn ricorda(&mut self) {
        if self.fatte.len() == PASSI {
            self.fatte.remove(0);
        }
        self.fatte.push(self.song.clone());
        self.rifare.clear();
    }
    fn toccato(&mut self) {
        self.modificato = true;
        (self.motore.vecchio, self.motore.chiede) = (true, true);
        self.forme.get_mut().clear();
        self.curve.get_mut().clear();
        self.versione = self.versione.wrapping_add(1);
        self.traccia = self.traccia.min(self.song.tracks.len().saturating_sub(1));
        self.aperta = self.aperta.filter(|&t| self.song.tracks.get(t).is_some_and(|k| !k.prove.is_empty()));
        let song = &self.song;
        self.scelti.retain(|&p| song.pezzo(p).is_some());
    }
    fn torna(&mut self, avanti: bool) {
        let (da, a) = if avanti { (&mut self.rifare, &mut self.fatte) } else { (&mut self.fatte, &mut self.rifare) };
        if let Some(s) = da.pop() {
            a.push(core::mem::replace(&mut self.song, s));
            self.rullo.scelte.clear();
            self.toccato();
            self.ascolta();
        }
    }

    // ------------------------------------------------------------ il tempo sullo schermo

    fn x_di(&self, t: u32) -> i32 {
        self.corsie.x + ((t as i64 - self.x0 as i64) * self.zoom as i64 / (64 * self.song.bar() as i64)) as i32
    }
    fn tick_di(&self, x: i32) -> i64 {
        self.x0 as i64 + (x - self.corsie.x) as i64 * 64 * self.song.bar() as i64 / self.zoom.max(1) as i64
    }
    /// Il passo dell'aggancio: da sé è la suddivisione che a questo zoom si riesce a mirare.
    fn passo(&self) -> u32 {
        AGGANCI[self.aggancio].1.unwrap_or_else(|| {
            let bar = self.song.bar();
            [TPQ / 4, self.song.beat(), bar].into_iter().find(|&g| self.zoom as i64 * g as i64 / (64 * bar as i64) >= 12).unwrap_or(bar)
        })
    }
    fn mira(&self, x: i32) -> u32 {
        self.song.aggancia(self.tick_di(x), self.passo())
    }
    /// Quante battute si mostrano: il brano e un po' di posto dopo.
    fn lungo(&self) -> u32 {
        (self.song.end().div_ceil(self.song.bar()) + 4).max(16)
    }
    fn adatta(&mut self) {
        let n = self.song.end().div_ceil(self.song.bar()).max(16) as i32;
        self.zoom = (self.corsie.w * 64 / n.max(1)).max(64);
        self.x0 = 0;
    }
    fn ingrandisci(&mut self, piu: bool, x: i32) {
        let t = self.tick_di(x).max(0);
        self.zoom = (if piu { self.zoom * 5 / 4 } else { self.zoom * 4 / 5 }).clamp(6 * 64, 960 * 64);
        let sotto = (x - self.corsie.x) as i64 * 64 * self.song.bar() as i64 / self.zoom as i64;
        self.scorri_a(t - sotto);
    }
    fn scorri_a(&mut self, t: i64) {
        let vista = self.corsie.w as i64 * 64 * self.song.bar() as i64 / self.zoom.max(1) as i64;
        self.x0 = t.clamp(0, (self.lungo() as i64 * self.song.bar() as i64 - vista).max(0)) as u32;
    }

    // ------------------------------------------------------------ verbi

    fn vai(&mut self, t: u32) {
        self.smetti();
        self.testina = t;
        self.da = t;
        if self.motore.suona() {
            self.motore.parti(t);
        }
    }
    fn suona(&mut self, cx: &mut Ctx) {
        if self.motore.suona() {
            self.smetti();
            self.motore.ferma();
            self.testina = self.da;
        } else {
            // Una cosa sola suona: la Musica si mette in pausa.
            cx.media.playing = false;
            self.da = self.testina;
            self.motore.parti(self.testina);
        }
    }
    fn copia(&mut self) {
        self.presi = self.scelti.iter().filter_map(|&p| Some((p.0, self.song.pezzo(p)?.clone()))).collect();
    }
    fn incolla(&mut self) {
        let Some(primo) = self.presi.iter().map(|p| p.1.at).min() else { return };
        let (presi, t) = (self.presi.clone(), self.testina);
        let mut messi = Vec::new();
        self.cambia(|s| for (k, mut r) in presi {
            (r.at, r.prova) = (r.at - primo + t, 0);
            if k < s.tracks.len() {
                messi.push(s.metti(k, r));
            }
        });
        self.scelti = messi;
    }
    /// Taglia i pezzi scelti alla testina; senza niente di scelto, quello della traccia.
    fn dividi(&mut self) {
        let t = self.testina;
        let sotto = |p: &Pezzo| self.song.pezzo(*p).is_some_and(|r| r.at < t && t < r.end());
        let mut v: Vec<Pezzo> = self.scelti.iter().copied().filter(sotto).collect();
        if v.is_empty() {
            v = self.song.tracks.get(self.traccia).into_iter().flat_map(|k| (0..k.regions.len()).map(|i| (self.traccia, i))).filter(sotto).collect();
        }
        if !v.is_empty() {
            v.sort_unstable();
            let mut nuovi = Vec::new();
            self.cambia(|s| v.iter().rev().for_each(|&p| nuovi.extend(s.taglia(p, t))));
            self.scelti = nuovi;
        }
    }
    /// Un pezzo nuovo dove si è fatto due clic: lungo la sezione, e chi lo suona segue gli accordi.
    fn nuovo_pezzo(&mut self, t: usize, x: i32) {
        let (bar, at) = (self.song.bar(), self.tick_di(x).max(0) as u32);
        let b = at / bar;
        let sez = self.song.markers.iter().find(|m| (m.at..m.at + m.len).contains(&b));
        let (a, len, nome) = sez.map_or((b, 4, String::new()), |m| (m.at, m.len, m.name.clone()));
        let (mut a, mut z) = (a * bar, (a + len) * bar);
        for r in &self.song.tracks[t].regions {
            if r.end() <= at { a = a.max(r.end()) } else if r.at > at { z = z.min(r.at) }
        }
        let k = &self.song.tracks[t];
        let corpo = match (k.kind, k.patch().cat) {
            (Suona::Drummer, _) => Body::Drums(Groove::default()),
            (Suona::Audio, _) => return,
            (_, 0..=2) => Body::Session(Player::new(1)),
            (_, 3) => Body::Session(Player::new(2)),
            (_, 4) => Body::Session(Player::new(0)),
            _ => Body::Session(Player { style: 4, ..Player::new(1) }),
        };
        let mut messo = None;
        self.cambia(|s| messo = Some(s.metti(t, Region::new(a, z - a, &nome, corpo))));
        self.scelti = messo.into_iter().collect();
    }
    fn nuova_traccia(&mut self, cat: usize) {
        let kind = match cat { 7 => Suona::Drummer, 8.. => Suona::Audio, _ => Suona::Inst };
        let suono = PATCHES.iter().position(|p| p.cat as usize == cat).map(|i| i as u16);
        self.cambia(|s| {
            let t = s.add_track(kind, suono);
            s.tracks[t].name = ["Pianoforte", "Tastiera", "Sintetizzatore", "Chitarra", "Basso", "Archi", "Fiati", "Batteria", "Voce", "Chitarra"][cat.min(9)].into();
        });
        self.traccia = self.song.tracks.len() - 1;
        self.scelti.clear();
        if self.canta_su() {
            self.su_traccia(self.traccia);
        }
    }

    fn salva(&mut self, cx: &mut Ctx) {
        if !self.modificato {
            return;
        }
        let testo = self.song.to_text();
        let f = match self.file.filter(|&f| cx.fs.exists(f)) {
            Some(f) => f,
            None => {
                let name = cx.fs.free_name(cx.fs.docs, &format!("{}.diapason", self.nome));
                let f = cx.fs.add(cx.fs.docs, &name, Kind::Text(String::new()), 0, cx.now_min);
                self.file = Some(f);
                f
            }
        };
        let disco = cx.fs.node(f).parent == cx.fs.docs;
        if disco && cx.office_store.is_some_and(|w| !w(&cx.fs.node(f).name, testo.as_bytes(), true)) {
            cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Diapason".into(), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
        }
        let n = cx.fs.node_mut(f);
        (n.size, n.mtime) = (testo.len() as u64, cx.now_min);
        n.kind = Kind::Text(testo);
        self.modificato = false;
    }

    fn zona(&self, x: i32, y: i32) -> Option<(Rect, Zona)> {
        self.zone.iter().rev().find(|z| z.0.contains(x, y)).copied()
    }
    /// Il bordo di un pezzo sotto la mano: vero il sinistro.
    fn bordo(&self, p: Pezzo, x: i32) -> Option<bool> {
        let r = self.song.pezzo(p)?;
        let (a, b) = (self.x_di(r.at), self.x_di(r.end()));
        let m = ((b - a) / 4).min(7);
        if x < a + m { Some(true) } else if x >= b - m { Some(false) } else { None }
    }

    /// Un volume dove la mano è: sdraiato nella testa, in piedi nel pannello.
    fn volume(&mut self, t: usize, r: Rect, sdraiato: bool, x: i32, y: i32) {
        let k = if sdraiato { (x - r.x) as f32 / r.w.max(1) as f32 } else { (r.b() - y) as f32 / r.h.max(1) as f32 };
        automa::porta_vol(&mut self.song, t, automa::volume_a(k), self.testina);
    }
    fn valore(&self, z: Zona) -> i32 {
        match z {
            Zona::Tempo => self.song.bpm as i32,
            Zona::Pan(t) => self.song.canale(t).map_or(0, |k| k.pan_at(self.testina) as i32),
            Zona::Musi(c) => self.valore_musica(c),
            Zona::Stru(c) => self.valore_strumento(c),
            Zona::Faci(c) => self.valore_facile(c),
            Zona::Guadagno => self.scelti.first().and_then(|&p| self.song.pezzo(p)).map_or(0, |r| r.gain as i32),
            _ => 0,
        }
    }
    fn tira(&mut self, z: Zona, v: i32) {
        match z {
            Zona::Tempo => self.song.bpm = v.clamp(30, 300) as u32,
            Zona::Pan(t) => automa::porta_pan(&mut self.song, t, v.clamp(-50, 50) as i8, self.testina),
            Zona::Musi(c) => self.tira_valore(c, v),
            Zona::Stru(c) => self.tira_strumento(c, v),
            Zona::Faci(c) => self.tira_manda(c, v),
            Zona::Guadagno => {
                for &(t, i) in &self.scelti {
                    self.song.tracks[t].regions[i].gain = v.clamp(-24, 12) as i8;
                }
            }
            _ => {}
        }
    }

    fn fai(&mut self, cx: &mut Ctx, z: Zona, r: Rect) {
        let sotto = |v: Vec<MenuItem>| Some(Chiede::Menu(v, r.x, r.b() + 4));
        match z {
            Zona::Voce(id) => self.menu(cx, id),
            Zona::Muto(t) => self.cambia(|s| s.canale_mut(t).into_iter().for_each(|k| k.mute ^= true)),
            Zona::Solo(t) => self.cambia(|s| s.canale_mut(t).into_iter().for_each(|k| k.solo ^= true)),
            Zona::Arma(t) if !self.presa.su => {
                self.traccia = t;
                self.dal_vivo(!self.dita.su);
            }
            Zona::Cartella(t) => self.aperta = if self.aperta == Some(t) { None } else { Some(t) },
            Zona::Fila(t, n) => {
                self.scelti.clear();
                self.cambia(|s| s.scegli_tutta(t, n));
            }
            Zona::Blocco(t, n, j) => self.blocco(t, n, j),
            Zona::Voto(t, n, j, v) => self.vota_blocco(t, n, j, v),
            Zona::Rifai(k) => self.rifai(cx, k),
            Zona::Quale(q) => {
                (self.traccia, self.scelti) = (q.0, vec![q]);
                self.chiede = sotto(self.menu_prove(q));
            }
            Zona::Attrezzo(f) => self.forbici = f,
            Zona::Faci(c) => self.giu_facile(c, r, r.x, r.y),
            Zona::Agganci => self.chiede = sotto(AGGANCI.iter().enumerate().map(|(i, a)| MenuItem::new(a.0, "", AGGANCIO + i as u16).on(i == self.aggancio)).collect()),
            Zona::Nuova => self.chiede = sotto(CATS[..9].iter().chain(&["Chitarra dal vivo"]).enumerate().map(|(i, c)| MenuItem::new(c, "", NUOVA + i as u16).sym(vista::segno(i as u8))).collect()),
            Zona::Tono => {
                let nomi = (0..24u16).map(|k| MenuItem::vera(suite::diapason::key_name((k % 12) as u8, k > 11), TONO + k).on(k == self.song.key as u16 + 12 * self.song.minor as u16));
                self.chiede = sotto(nomi.collect());
            }
            Zona::Suono => {
                let Some(t) = self.song.tracks.get(self.traccia) else { return };
                let cat = t.patch().cat;
                let v = PATCHES.iter().enumerate().filter(|p| p.1.cat == cat);
                let pronti = self.suoni.stato() == suoni::Stato::Pronti;
                self.chiede = sotto(v.map(|(i, p)| MenuItem::new(p.name, if pronti && p.recorded().is_some() { "dal vero" } else { "" }, SUONO + i as u16).on(i as u16 == t.patch)).collect());
            }
            Zona::Penna(su) => self.rullo.penna = su,
            Zona::Griglia => self.chiede = sotto(note::GRIGLIE.iter().enumerate().map(|(i, g)| MenuItem::new(g.0, "", GRIGLIA + i as u16).on(i == self.rullo.griglia)).collect()),
            Zona::Velo => {
                let altre = self.song.tracks.iter().enumerate().take(63).filter(|(t, k)| self.rullo.pezzo.is_none_or(|q| q.0 != *t) && k.kind != Suona::Audio);
                let mut v = vec![MenuItem::new("Nessuna", "", VELO).on(self.rullo.velo.is_none())];
                v.extend(altre.map(|(t, k)| MenuItem::vera(k.name.clone(), VELO + 1 + t as u16).on(self.rullo.velo == Some(t))));
                self.chiede = sotto(v);
            }
            _ => {}
        }
    }
}

impl App for Diapason {
    fn kind(&self) -> AppKind {
        AppKind::Diapason
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| self.nome.clone(), |f| fs.node(f).name.trim_end_matches(".diapason").into())
    }
    fn stato(&self) -> Stato {
        Stato::da(self.file.is_some(), self.modificato)
    }
    fn size(&self) -> (i32, i32) {
        (1240, 740)
    }
    fn min_size(&self) -> (i32, i32) {
        (640, 380)
    }
    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&["Brano vuoto", "Vento di mare", "Songwriter", "Collezione tastiere", "Elettronica", "Hip hop"], (230, 144))
    }
    fn modello(&mut self, k: usize, _ora: u32) {
        let nome = self.modelli().0[k];
        self.song = if k == 1 { vento::brano() } else { suite::diapason::gen::template(nome) };
        self.song.esplicito();
        self.nome = nome.into();
        (self.fin, self.mx) = (None, mixer::Mixer::default());
        self.versione = self.versione.wrapping_add(1);
        self.adattato = false;
        (self.motore, self.dita) = (suona::Motore::default(), vivo::Dita::default());
        (self.presa, self.aperta) = (registra::Presa::default(), None);
        self.forme.get_mut().clear();
    }
    fn in_piccolo(&self, p: &mut Painter, r: Rect, th: &crate::theme::Theme) {
        vista::piccolo(&self.song, p, r, th);
    }
    fn head_color(&self) -> Option<u32> {
        Some(crate::geom::rgb(if self.notte { 0x1D1F22 } else { 0xF6F7F8 }))
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        if self.facile {
            return [None; 3];
        }
        [None, Some((LATO, self.lato)), Some((NOTE, self.rullo.su))]
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn riga(&self, _p: &mut Painter, th: &crate::theme::Theme) -> Option<[i32; 5]> {
        Some([0, 0, 470, th.title_h.min(th.head_h - 4), th.title_h])
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.titolo(cx, p, r);
    }
    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(r, z)) = self.titolo.iter().find(|z| z.0.contains(x, y)) else { return false };
        if self.con.foglio && z != Zona::Voce(SUONA) {
            self.chiudi_foglio();
        }
        if z == Zona::Tempo {
            self.ricorda();
            self.gesto = Gesto::Tira(z, y, self.valore(z));
        } else {
            self.fai(cx, z, r);
        }
        true
    }
    fn chiede(&mut self) -> Option<Chiede> {
        self.chiede.take()
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        // Senza la tastiera non si saprebbe quando un tasto torna su.
        if !focus {
            self.lascia();
        }
        self.notte = cx.th.dark;
        self.vedi(cx.cfg.dia_facile);
        self.area = r;
        self.disegna(cx, p, r);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.mira_voto = None;
        // Premere altrove tiene la frase scritta fin lì.
        self.frase_scritta();
        let Some((r, z)) = self.zona(x, y) else { return };
        // I tasti vanno dove si è premuto per ultimo: ai pezzi o alle note. Il pannello di lato non cambia niente.
        let sotto = matches!(z, Zona::Armo(_) | Zona::Musi(_) | Zona::Stru(_) | Zona::Faci(_) | Zona::Accordi | Zona::Rullo | Zona::Nota(_) | Zona::Forza | Zona::Penna(_) | Zona::Griglia | Zona::Velo);
        let chiede = matches!(z, Zona::Tono) && self.con_accordi();
        if self.momento == 0 && x < self.corsie.r() && !chiede && !matches!(z, Zona::Tasto(..)) {
            self.rullo.fuoco = sotto;
        }
        match z {
            Zona::Accordi | Zona::Rullo | Zona::Nota(_) | Zona::Forza => self.giu_note(z, x, y, clicks, m),
            Zona::ForzaScelte => self.gesto = Gesto::Nota { m: Mossa::Forza(0), x, y, i: self.rullo.scelte[0], copia: false, nuova: false, vivo: false },
            Zona::Numeri => {
                self.vai(self.mira(x));
                self.gesto = Gesto::Testina;
            }
            Zona::Sezioni => {
                let b = (self.tick_di(x).max(0) / self.song.bar() as i64) as u32;
                // Un clic su una sezione la fa girare, un altro la lascia; tirando si sceglie da dove a dove.
                let sez = self.song.markers.iter().find(|m| (m.at..m.at + m.len).contains(&b)).map(|m| (m.at, m.at + m.len));
                let giro = sez.unwrap_or((b, b + 1));
                self.song.cycle_on = !(self.song.cycle_on && self.song.cycle == giro);
                self.song.cycle = giro;
                self.motore.vecchio = true;
                self.gesto = Gesto::Giro(b);
            }
            Zona::Corsa(t) | Zona::Pan(t) | Zona::Testa(t) | Zona::Muto(t) | Zona::Solo(t) | Zona::Arma(t) | Zona::Cartella(t) => {
                self.scegli_canale(t);
                match z {
                    Zona::Testa(_) => {}
                    Zona::Corsa(_) if clicks == 2 => {
                        let at = self.testina;
                        self.cambia(|s| automa::porta_vol(s, t, 80, at));
                    }
                    Zona::Pan(_) if clicks == 2 => {
                        let at = self.testina;
                        self.cambia(|s| automa::porta_pan(s, t, 0, at));
                    }
                    Zona::Corsa(_) => {
                        self.ricorda();
                        self.gesto = Gesto::Volume(t, r, true);
                        self.volume(t, r, true, x, y);
                    }
                    Zona::Pan(_) => {
                        self.ricorda();
                        self.gesto = Gesto::Tira(z, y, self.valore(z));
                    }
                    _ => self.fai(cx, z, r),
                }
            }
            Zona::Cursore(t) if clicks == 2 => {
                self.scegli_canale(t);
                let at = self.testina;
                self.cambia(|s| automa::porta_vol(s, t, 80, at));
            }
            Zona::Cursore(t) => {
                self.scegli_canale(t);
                self.ricorda();
                self.gesto = Gesto::Volume(t, r, false);
                self.volume(t, r, false, x, y);
            }
            Zona::Fin(f) => self.giu_finestra(f, r, x, y, clicks),
            Zona::Armo(a) => self.giu_accordi(a, r, x, y, clicks),
            Zona::Musi(c) => self.giu_musica(c, r, y),
            Zona::Stru(c) => self.giu_strumento(c, y, clicks),
            Zona::Canta(c) => self.giu_canta(cx, c, r, x),
            Zona::Dai(c) => self.giu_consegna(cx, c, r),
            Zona::Fine(c) => self.giu_finito(c, r, x, y, clicks),
            Zona::Faci(c) => self.giu_facile(c, r, x, y),
            Zona::Canale(c) => self.scegli_canale(c),
            Zona::Piastra(c, i) => {
                self.scegli_canale(c);
                self.mx.preso = (c, i);
                self.gesto = Gesto::Piastra { c, i, x, y, copia: m.alt, vivo: false };
            }
            Zona::Punto(c, i) => {
                self.scegli_canale(c);
                self.cambia(|s| s.canale_mut(c).and_then(|t| t.fxs.get_mut(i)).into_iter().for_each(|e| e.on ^= true));
            }
            Zona::Piu(c) => {
                self.scegli_canale(c);
                self.mx.preso = (c, 0);
                self.chiede = Some(Chiede::Menu(Diapason::voci_effetti(), r.x, r.b() + 4));
            }
            Zona::Mandata(c, k) => {
                self.scegli_canale(c);
                if clicks == 2 {
                    self.cambia(|s| s.canale_mut(c).into_iter().for_each(|t| *[&mut t.fx.reverb, &mut t.fx.echo][k] = 0));
                } else {
                    self.ricorda();
                    self.gesto = Gesto::Mandata(c, k, r);
                    self.manda(c, k, r, x);
                }
            }
            Zona::Volume(q, fine) => {
                self.vai(((x - q.x).max(0) as i64 * fine as i64 / q.w.max(1) as i64) as u32);
                self.gira_pagina();
                self.segui();
            }
            Zona::Guadagno => {
                self.ricorda();
                self.gesto = Gesto::Tira(z, y, self.valore(z));
            }
            Zona::Pezzo(q) if self.forbici => {
                let at = self.mira(x);
                let mut d = None;
                self.cambia(|s| d = s.taglia(q, at));
                if d.is_none() {
                    self.fatte.pop();
                }
                self.traccia = q.0;
                self.scelti = d.into_iter().collect();
            }
            Zona::Pezzo(q) if clicks == 2 => {
                (self.traccia, self.scelti) = (q.0, vec![q]);
                (self.rullo.su, self.rullo.scheda, self.rullo.fuoco) = (true, 0, true);
            }
            Zona::Pezzo(q) => {
                self.traccia = q.0;
                if m.shift || m.cmd() {
                    match self.scelti.iter().position(|&p| p == q) {
                        Some(i) => drop(self.scelti.remove(i)),
                        None => self.scelti.push(q),
                    }
                } else if !self.scelti.contains(&q) {
                    self.scelti = vec![q];
                }
                self.gesto = match self.bordo(q, x) {
                    Some(da) => Gesto::Bordo { p: q, da, at: if da { self.song.tracks[q.0].regions[q.1].at } else { self.song.tracks[q.0].regions[q.1].end() } },
                    None => Gesto::Sposta { x, y, dt: 0, di: 0, copia: m.alt, vivo: false },
                };
            }
            Zona::Linea(..) | Zona::Nodo(..) => self.giu_linea(z, x, y, clicks),
            Zona::Corsia(t) => {
                self.traccia = t.min(self.song.tracks.len().saturating_sub(1));
                if clicks == 2 && t < self.song.tracks.len() {
                    return self.nuovo_pezzo(t, x);
                }
                if !m.shift {
                    self.scelti.clear();
                }
                self.gesto = Gesto::Lazo { x, y, x1: x, y1: y };
            }
            Zona::Scorri => self.gesto = Gesto::Scorri(x, self.x0),
            Zona::Tasto(..) => {
                self.gesto = Gesto::Dito;
                self.tocca_tasto(x, y);
            }
            _ => self.fai(cx, z, r),
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        match self.gesto {
            Gesto::No => {}
            Gesto::Dito => self.tocca_tasto(x, y),
            Gesto::Differenza => {}
            Gesto::Confine { .. } => self.tira_confine(x),
            Gesto::Musica(z, r) => self.tira_musica(z, r, x, y),
            Gesto::Corsa(t, r) => self.tira_facile(t, r, x),
            Gesto::Fine(_) => self.tira_fine(x, y),
            Gesto::Verso { .. } => self.tira_verso(x),
            Gesto::Penna { n, da, .. } => self.gesto = Gesto::Penna { n, da, a: self.tick_di(x).max(0) as u32 },
            Gesto::Piastra { c, i, x: x0, y: y0, copia, vivo } => {
                self.gesto = Gesto::Piastra { c, i, x: x0, y: y0, copia, vivo: vivo || (x - x0).abs() + (y - y0).abs() > 4 };
            }
            Gesto::Mandata(c, k, r) => self.manda(c, k, r, x),
            Gesto::Finestra { .. } | Gesto::Punto(_) | Gesto::Soglia | Gesto::Quanto(_) | Gesto::Valore { .. } => self.tira_finestra(x, y),
            Gesto::Nota { .. } | Gesto::LazoNote { .. } => self.tira_note(x, y),
            Gesto::Testina if self.rullo.fuoco => self.giu_note(Zona::Accordi, x, y, 1, Mods::NONE),
            Gesto::Testina => {
                let t = self.mira(x);
                if t != self.testina {
                    self.vai(t);
                }
            }
            Gesto::Giro(da) => {
                let b = (self.tick_di(x).max(0) / self.song.bar() as i64) as u32;
                if b != da {
                    self.song.cycle = (da.min(b), da.max(b) + 1);
                    self.song.cycle_on = true;
                    self.motore.vecchio = true;
                }
            }
            Gesto::Tira(z, y0, v0) => self.tira(z, v0 + (y0 - y) / if matches!(z, Zona::Pan(_)) { 1 } else { 3 }),
            Gesto::Volume(t, r, sdraiato) => self.volume(t, r, sdraiato, x, y),
            Gesto::Sposta { x: x0, y: y0, copia, vivo, .. } => {
                let vivo = vivo || (x - x0).abs() + (y - y0).abs() > 4;
                let primo = self.scelti.iter().filter_map(|&p| self.song.pezzo(p)).map(|r| r.at).min().unwrap_or(0) as i64;
                let dove = primo + self.tick_di(x) - self.tick_di(x0);
                let dt = self.song.aggancia(dove, self.passo()) as i64 - primo;
                let di = self.traccia_a(y) - self.traccia_a(y0);
                self.gesto = Gesto::Sposta { x: x0, y: y0, dt: if vivo { dt } else { 0 }, di: if vivo { di } else { 0 }, copia, vivo };
            }
            Gesto::Nodo(..) => self.tira_nodo(x, y),
            Gesto::Bordo { p, da, .. } => self.gesto = Gesto::Bordo { p, da, at: self.mira(x) },
            Gesto::Scorri(x0, da) => self.scorri_a(da as i64 + (x - x0) as i64 * self.lungo() as i64 * self.song.bar() as i64 / self.corsie.w.max(1) as i64),
            Gesto::Lazo { x: x0, y: y0, .. } => {
                self.gesto = Gesto::Lazo { x: x0, y: y0, x1: x, y1: y };
                let r = Rect::new(x0.min(x), y0.min(y), (x - x0).abs() + 1, (y - y0).abs() + 1);
                self.scelti = self.zone.iter().filter_map(|z| match z.1 {
                    Zona::Pezzo(p) if !z.0.intersect(&r).is_empty() => Some(p),
                    _ => None,
                }).collect();
            }
        }
    }

    fn up(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if !self.lascia_corde() {
            self.tocca(0, None);
        }
        match core::mem::replace(&mut self.gesto, Gesto::No) {
            Gesto::Differenza => {
                if let Some(f) = &mut self.fin {
                    f.tenuta = false;
                }
                self.ascolta();
            }
            Gesto::Piastra { c, i, copia, vivo, .. } => {
                let sopra = self.zona(x, y).map(|z| z.1);
                let dove = match sopra {
                    Some(Zona::Piastra(c, i) | Zona::Punto(c, i)) => Some((c, i)),
                    _ => self.mx.posti.iter().find(|q| q.0.contains(x, y)).map(|q| (q.1, 16)),
                };
                match dove {
                    _ if !vivo => self.apri(c, i),
                    Some(a) if a != (c, i) => self.sposta_effetto((c, i), a, copia),
                    _ => {}
                }
            }
            Gesto::Tira(..) | Gesto::Volume(..) | Gesto::Musica(..) | Gesto::Corsa(..) | Gesto::Fine(_) | Gesto::Mandata(..) | Gesto::Punto(_) | Gesto::Soglia | Gesto::Quanto(_) | Gesto::Valore { .. } | Gesto::Nodo(..) | Gesto::Verso { vivo: true, .. } => {
                if self.fatte.last() == Some(&self.song) {
                    self.fatte.pop();
                } else {
                    self.toccato();
                }
            }
            Gesto::Sposta { dt, di, copia, vivo: true, .. } if dt != 0 || di != 0 => {
                let v = self.scelti.clone();
                let mut messi = Vec::new();
                self.cambia(|s| messi = s.sposta(&v, dt, di, copia));
                self.scelti = messi;
                self.traccia = self.scelti.first().map_or(self.traccia, |p| p.0);
            }
            Gesto::Bordo { p, da, at } if self.song.pezzo(p).is_some_and(|r| at != if da { r.at } else { r.end() }) => {
                let mut q = p;
                self.cambia(|s| q = s.rifila(p, da, at));
                self.scelti = vec![q];
            }
            Gesto::Giro(_) => self.modificato = true,
            Gesto::Confine { at, dove } => self.su_confine(at, dove),
            Gesto::Verso { i, .. } => {
                if let Some(v) = self.song.versi.get(i) {
                    self.scrivi_frase(v.at, v.len);
                }
            }
            Gesto::Penna { n, da, a } => self.su_penna(n, da, a),
            // Portata fuori, si toglie.
            Gesto::Nota { m: Mossa::Sposta { .. }, vivo: true, .. } if self.facile && !self.rullo.area.inset(-14).contains(x, y) => self.via_note(),
            Gesto::Nota { m, copia, nuova, vivo: true, i, .. } => self.su_note(m, copia, nuova, i),
            // Premuta e lasciata ferma: resta scelta solo lei.
            Gesto::Nota { m: Mossa::Sposta { .. }, i, .. } => self.rullo.scelte = vec![i],
            _ => {}
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        match self.zona(x, y) {
            Some((_, Zona::Pezzo(_))) if self.forbici => Cursor::Cross,
            Some((_, Zona::Armo(armonia::Cosa::Confine(_)))) => Cursor::ResizeH,
            Some((_, Zona::Musi(musica::Cosa::Linea(..) | musica::Cosa::Numero(_)) | Zona::Stru(strumento::Cosa::Manopola(_)) | Zona::Faci(facile::Cosa::Manda(..)))) => Cursor::ResizeV,
            Some((_, Zona::Pezzo(q))) if self.bordo(q, x).is_some() => Cursor::ResizeH,
            Some((_, Zona::Nota(i))) if self.rullo.pezzo.is_some_and(|q| self.bordo_nota(q, i, x).is_some()) => Cursor::ResizeH,
            Some((_, Zona::Forza | Zona::Fin(finestra::Fin::Soglia))) => Cursor::ResizeV,
            Some((_, Zona::Rullo)) if self.rullo.penna || self.facile => Cursor::Cross,
            _ => Cursor::Arrow,
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.con.foglio {
            return;
        }
        if self.sopra_finestra(x, y) {
            return self.rotella_finestra(y, d);
        }
        if self.in_finito() {
            return self.rotella_fine(d);
        }
        if self.momento == 1 {
            return self.rotella_mixer(d);
        }
        if self.canta_su() {
            return self.rotella_canta(d);
        }
        if let Some((_, z @ (Zona::Accordi | Zona::Rullo | Zona::Nota(_) | Zona::Forza))) = self.zona(x, y) {
            return self.rotella_note(z, x, d);
        }
        if self.con_accordi() && y > self.corsie.b() {
            return self.rotella_accordi(d);
        }
        if self.con_musica() && y > self.corsie.b() {
            return self.rotella_musica(x, y, d);
        }
        if self.con_strumento() && y > self.corsie.b() {
            return self.rotella_strumento(x, y, d);
        }
        // Sul righello ingrandisce; sulle tracce scende, e se ci stanno tutte va avanti nel brano.
        let tutte = self.giu_di(self.song.tracks.len()) + 44;
        if y < self.corsie.y {
            self.ingrandisci(d > 0, x.max(self.corsie.x));
        } else if tutte > self.corsie.h {
            self.y0 = (self.y0 - d * 8).clamp(0, tutte - self.corsie.h);
        } else {
            let passo = 64 * self.song.bar() as i64 * 12 / self.zoom.max(1) as i64;
            self.scorri_a(self.x0 as i64 - d as i64 * passo.max(1));
        }
    }

    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char(c) if "zyxcvadkr+-=".contains(c.to_ascii_lowercase()))
    }
    fn typing(&self) -> bool {
        self.can.scrive.is_some() || self.con.scrive.is_some()
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.can.scrive.as_mut().map(|s| &mut s.2).into_iter().chain(self.con.scrive.as_mut().map(|s| &mut s.1)).collect()
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.tasto_foglio(cx, k, m) || self.tasto_testo(k, m) {
            return true;
        }
        let k = if let Key::Char(c) = k { Key::Char(c.to_ascii_lowercase()) } else { k };
        if self.gesto == Gesto::No && (self.tasto_vivo(k, m) || self.tasto_accordi(k, m) || self.tasto_musica(k, m) || self.tasto_note(k, m)) {
            return true;
        }
        let id = match k {
            Key::Char('z') if m.cmd() && m.shift => RIPETI,
            Key::Char('y') if m.cmd() => RIPETI,
            Key::Char('z') if m.cmd() => ANNULLA,
            Key::Char('x') if m.cmd() => TAGLIA,
            Key::Char('c') if m.cmd() => COPIA,
            Key::Char('v') if m.cmd() => INCOLLA,
            Key::Char('d') if m.cmd() => DOPPIA,
            Key::Char('a') if m.cmd() => TUTTI,
            Key::Char('k') if m.cmd() => VIVO,
            Key::Char('r') => REGISTRA,
            Key::Char(c @ '1'..='3') if !m.cmd() && !m.alt && self.si_segna() => {
                self.mira_voto = None;
                VOTO + c as u16 - '0' as u16
            }
            Key::Up | Key::Down if m.alt && self.altra_prova(k == Key::Up) => return true,
            Key::Char('+' | '=') => PIU,
            Key::Char('-') => MENO,
            _ if m.cmd() || m.alt => return false,
            Key::Char(' ') => SUONA,
            Key::Enter => INIZIO,
            Key::Char('c') => CICLO,
            Key::Char('k') => METRONOMO,
            Key::Char('t') => DIVIDI,
            Key::Char('n') => NOTE,
            Key::Char('a') => armonia::ACCORDI,
            Key::Char('p') => musica::MUSICISTI,
            Key::Char('u') => strumento::SUONI,
            Key::Char('x') => if self.momento == 0 { MIXA } else { CREA },
            Key::Char('v') if self.momento == 0 && !self.facile => [LINEE_VOL, LINEE_PAN, LINEE_NO][self.auto.map_or(0, |p| 1 + p as usize)],
            Key::Char('z') => ADATTA,
            Key::Char('m') => MUTO,
            Key::Char('s') => SOLO,
            Key::Delete | Key::Backspace => TOGLI,
            Key::Esc if self.gesto != Gesto::No => {
                if matches!(self.gesto, Gesto::Tira(..) | Gesto::Volume(..) | Gesto::Musica(..) | Gesto::Corsa(..) | Gesto::Nodo(..) | Gesto::Verso { vivo: true, .. }) {
                    self.torna(false);
                    self.rifare.pop();
                }
                self.gesto = Gesto::No;
                return true;
            }
            Key::Esc if self.fin.is_some() => {
                self.chiudi();
                return true;
            }
            Key::Esc if self.forbici || !self.scelti.is_empty() => {
                self.forbici = false;
                self.scelti.clear();
                return true;
            }
            Key::Up | Key::Down if self.canta_su() => {
                self.su_traccia(if k == Key::Up { self.traccia.saturating_sub(1) } else { self.traccia + 1 });
                return true;
            }
            Key::Up | Key::Down => {
                let n = self.song.tracks.len().saturating_sub(1);
                self.traccia = if k == Key::Up { self.traccia.saturating_sub(1) } else { (self.traccia + 1).min(n) };
                self.mostra_traccia();
                return true;
            }
            Key::Left | Key::Right => {
                let g = if m.shift { self.song.beat() } else { self.song.bar() };
                let t = if k == Key::Left { self.testina.saturating_sub(1) / g * g } else { (self.testina / g + 1) * g };
                self.vai(t.min(self.lungo() * self.song.bar()));
                self.segui();
                return true;
            }
            _ => return false,
        };
        self.menu(cx, id);
        true
    }

    fn su(&mut self, _cx: &mut Ctx, k: Option<Key>, _m: Mods) {
        if let Some(Key::Char(c)) = k {
            self.tasto_su(c);
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let dt = cx.now_ms.wrapping_sub(self.prima).min(500);
        self.prima = cx.now_ms;
        if self.facile != cx.cfg.dia_facile {
            self.vedi(cx.cfg.dia_facile);
            return true;
        }
        let esce = self.passo_consegna(cx, dt);
        let arriva = matches!(self.suoni.stato(), suoni::Stato::Arriva(_));
        if arriva && self.suoni.passo(dt) {
            self.motore.riprova();
        }
        let mut apre = self.motore.prepara(&self.song, self.intero(), &mut self.suoni);
        if self.nastri.passo(&self.song, &mut self.motore.bank) {
            self.forme.get_mut().clear();
            (self.motore.vecchio, apre) = (true, true);
        }
        if let Some(a) = self.nastri.avviso.take() {
            cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Diapason".into(), body: crate::lang::tr(a).into() });
        }
        if apre {
            // Il volume di tutto il brano si conta con gli strumenti veri: da capo, quando ci sono tutti.
            // Registrando si guarda quello di prima: si riconta quando si mixa.
            if self.canta_su() && self.mx.volume.tutto.is_some() { self.mx.volume.di = !self.versione } else { self.mx.volume = Default::default() }
        }
        let vivo = self.passo_vivo(cx.tiene);
        if !self.motore.suona() {
            self.passo_presa();
        }
        if !self.motore.suona() {
            // Un conto per volta: prima i file, se non si sta guardando proprio la misura.
            let conta = !apre && (!self.con.lavora() || self.in_finito()) && self.passo_volume(dt);
            return esce || arriva || apre || vivo || conta;
        }
        // Ciò che la mano gira si sente subito; il tempo, che rimonta tutto, quando lo lascia.
        if let Gesto::Volume(..) | Gesto::Tira(..) | Gesto::Musica(..) | Gesto::Corsa(..) = self.gesto {
            self.motore.vecchio = !matches!(self.gesto, Gesto::Tira(Zona::Tempo, ..));
        }
        self.prima_del_passo();
        if self.motore.vecchio && self.fac.era.is_some() {
            self.fac.era = self.ascolto();
        }
        if let Some(t) = self.motore.passo(self.presa.sotto.as_ref().or(self.arm.provato()).or(self.fac.era.as_ref()).unwrap_or(&self.song), dt) {
            self.testina = t;
            self.passo_presa();
            self.misura_effetto();
            if !self.presa.su && !self.song.cycle_on && t > self.song.end() + self.song.bar() {
                self.motore.ferma();
                self.testina = self.da;
            }
            self.segui();
            self.segui_note();
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let (s, c) = (!self.scelti.is_empty(), &self.song);
        vec![
            ("Modifica", vec![
                MenuItem::new("Annulla", "Ctrl+Z", ANNULLA).enabled(!self.fatte.is_empty()), MenuItem::new("Ripeti", "Ctrl+Maiusc+Z", RIPETI).enabled(!self.rifare.is_empty()), MenuItem::sep(),
                MenuItem::new("Taglia", "Ctrl+X", TAGLIA).enabled(s), MenuItem::new("Copia", "Ctrl+C", COPIA).enabled(s), if self.canta_su() { MenuItem::new("Incolla il testo da cantare", "Ctrl+V", INCOLLA) } else { MenuItem::new("Incolla", "Ctrl+V", INCOLLA).enabled(!self.presi.is_empty()) },
                MenuItem::new("Duplica", "Ctrl+D", DOPPIA).enabled(s), MenuItem::new("Dividi alla testina", "T", DIVIDI), MenuItem::new("Elimina", "Canc", TOGLI).enabled(s), MenuItem::sep(),
                MenuItem::new("Seleziona tutto", "Ctrl+A", TUTTI),
            ]),
            ("Brano", vec![
                MenuItem::new(if self.motore.suona() { "Ferma" } else { "Riproduci" }, "Spazio", SUONA), MenuItem::new("Torna all'inizio", "Invio", INIZIO),
                MenuItem::new("Ripeti il ciclo", "C", CICLO).on(c.cycle_on), MenuItem::new("Metronomo", "K", METRONOMO).on(c.click), MenuItem::sep(),
                MenuItem::new(if self.presa.su { "Smetti di registrare" } else { "Registra" }, "R", REGISTRA).enabled(self.presa.su || self.si_registra()),
                MenuItem::new("Una battuta prima di registrare", "", CONTA).on(c.count_in),
                MenuItem::new("Tieni quello che hai suonato", "", TIENI).enabled(self.da_tenere()), MenuItem::sep(),
                MenuItem::new("Nuova traccia di voce", "", NUOVA + 8), MenuItem::new("Nuova chitarra dal vivo", "", NUOVA + 9),
                MenuItem::new("Suona dal vivo", "Ctrl+K", VIVO).enabled(!c.tracks.is_empty()).on(self.dita.su),
                MenuItem::new("Muta la traccia", "M", MUTO), MenuItem::new("Solo questa traccia", "S", SOLO), MenuItem::new("Elimina la traccia", "", VIA).enabled(!c.tracks.is_empty()), MenuItem::sep(),
                MenuItem::new("Condividi il brano", "", consegna::CONDIVIDI).enabled(!c.tracks.is_empty()),
            ]),
            ("Prove", {
                let (t, si) = (self.traccia, self.si_segna());
                let ce = c.tracks.get(t).is_some_and(|k| !k.prove.is_empty());
                let mut v = segna::voci_voti(si, 0);
                v.extend([
                    MenuItem::sep(), MenuItem::new("Rifai solo quelle senza verde o giallo", "", RIFAI).enabled(ce && !self.presa.su), MenuItem::sep(),
                    MenuItem::new("Apri la cartella delle prove", "", CARTELLA).enabled(ce).on(ce && self.aperta == Some(t)), MenuItem::new("Tieni solo quello che si sente", "", BUTTATE).enabled(ce),
                ]);
                v
            }),
            ("Accordi", self.menu_accordi()),
            ("Musicisti", self.menu_musica()),
            ("Note", self.menu_note()),
            ("Vista", vec![
                MenuItem::new("Tutto il brano", "Z", ADATTA), MenuItem::new("Ingrandisci", "+", PIU), MenuItem::new("Riduci", "-", MENO), MenuItem::sep(),
                MenuItem::new(if self.passi_su() { "Passi" } else { "Note" }, "N", NOTE).on(self.sotto() == Some(0)), MenuItem::new("Accordi", "A", armonia::ACCORDI).on(self.con_accordi()), MenuItem::new("Musicisti", "P", musica::MUSICISTI).on(self.con_musica()), MenuItem::new("Suono", "U", strumento::SUONI).on(self.con_strumento()), MenuItem::new("Aspetto", "Ctrl+Alt+I", LATO).enabled(!self.facile).on(self.lato && !self.facile), MenuItem::sep(),
                MenuItem::new("Crea", "X", CREA).on(self.momento == 0), MenuItem::new("Registra a finestra intera", "", canta::CANTA).on(self.canta_su()), MenuItem::new("Mixa", "X", MIXA).on(self.momento == 1), MenuItem::new("Brano finito", "", finito::VISTE + 1).on(self.in_finito()), MenuItem::new("Consegna", "", finito::VISTE + 2).on(self.in_consegna()), MenuItem::sep(),
                MenuItem::new("Linee del volume", "V", LINEE_VOL).enabled(!self.facile).on(self.auto == Some(false)), MenuItem::new("Linee della direzione", "V", LINEE_PAN).enabled(!self.facile).on(self.auto == Some(true)), MenuItem::new("Nessuna linea", "", LINEE_NO).enabled(self.auto.is_some()), MenuItem::sep(),
                MenuItem::new("Semplice", "", facile::FACILE).on(self.facile), MenuItem::new("Avanzata", "", facile::AVANZATA).on(!self.facile),
            ]),
        ]
    }
    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let z = self.zona(x, y)?.1;
        match z {
            Zona::Linea(t, _) => Some(self.voci_linea(t, None)),
            Zona::Nodo(t, i, _) => Some(self.voci_linea(t, Some(i))),
            Zona::Piastra(c, i) | Zona::Punto(c, i) => {
                self.scegli_canale(c);
                self.mx.preso = (c, i);
                Some(self.voci_piastra())
            }
            Zona::Pezzo(q) => {
                if !self.scelti.contains(&q) {
                    self.scelti = vec![q];
                }
                self.traccia = q.0;
                let mut v = self.menu_prove(q);
                if !v.is_empty() {
                    v.push(MenuItem::sep());
                }
                v.extend([
                    MenuItem::new("Dividi alla testina", "T", DIVIDI), MenuItem::new("Duplica", "Ctrl+D", DOPPIA), MenuItem::new("Copia", "Ctrl+C", COPIA), MenuItem::sep(),
                    MenuItem::new("Elimina", "Canc", TOGLI),
                ]);
                Some(v)
            }
            Zona::Canta(canta::Cosa::Verso(i)) if !self.presa.su => Some(self.voci_verso(i)),
            Zona::Fila(t, n) | Zona::Blocco(t, n, _) | Zona::Voto(t, n, ..) => {
                (self.traccia, self.fila) = (t, n);
                let j = if let Zona::Blocco(_, _, j) | Zona::Voto(_, _, j, _) = z { Some(j) } else { None };
                let mut v = self.menu_voti(t, n, j);
                v.extend([MenuItem::sep(), MenuItem::new("Elimina questa prova", "", BUTTA), MenuItem::new("Tieni solo quello che si sente", "", BUTTATE)]);
                Some(v)
            }
            Zona::Testa(t) | Zona::Corsa(t) | Zona::Muto(t) | Zona::Solo(t) | Zona::Arma(t) | Zona::Cartella(t) => {
                self.traccia = t;
                let mut v = vec![MenuItem::new("Muta la traccia", "M", MUTO), MenuItem::new("Solo questa traccia", "S", SOLO), MenuItem::sep()];
                if self.quante(t) > 0 {
                    v.extend([MenuItem::new("Prove", "", CARTELLA).on(self.aperta == Some(t)), MenuItem::new("Tieni solo quello che si sente", "", BUTTATE), MenuItem::sep()]);
                }
                v.push(MenuItem::new("Elimina la traccia", "", VIA));
                Some(v)
            }
            Zona::Armo(a @ armonia::Cosa::Accordo(_)) => {
                self.giu_accordi(a, Rect::default(), x, y, 1);
                self.tocca(0, None);
                Some(self.menu_accordi())
            }
            z @ (Zona::Nota(_) | Zona::Rullo) => {
                self.rullo.fuoco = true;
                if let Zona::Nota(i) = z {
                    if !self.rullo.scelte.contains(&i) {
                        self.rullo.scelte = vec![i];
                    }
                }
                let mut v = self.menu_note();
                v.push(MenuItem::sep());
                v.push(MenuItem::new("Elimina", "Canc", TOGLI).enabled(!self.rullo.scelte.is_empty()));
                Some(v)
            }
            _ => None,
        }
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let t = self.traccia;
        let ce = t < self.song.tracks.len();
        // Copia, Elimina e gli altri vanno alle note, se è lì che si lavora.
        let tasto = [(COPIA, 'c'), (TAGLIA, 'x'), (INCOLLA, 'v'), (DOPPIA, 'd'), (TUTTI, 'a')].into_iter().find(|v| v.0 == id).map(|v| (Key::Char(v.1), Mods { ctrl: true, ..Mods::NONE }));
        if let Some((k, m)) = tasto.or((id == TOGLI).then_some((Key::Delete, Mods::NONE))) {
            if self.tasto_note(k, m) {
                return;
            }
        }
        match id {
            SUONA => self.suona(cx),
            INIZIO => {
                self.vai(0);
                self.scorri_a(0);
            }
            CICLO => {
                self.song.cycle_on ^= true;
                self.gira_pagina();
                (self.motore.vecchio, self.modificato) = (true, true);
            }
            METRONOMO => {
                self.song.click ^= true;
                (self.motore.vecchio, self.modificato) = (true, true);
            }
            ANNULLA => self.torna(false),
            RIPETI => self.torna(true),
            COPIA => self.copia(),
            TAGLIA | TOGLI if !self.scelti.is_empty() => {
                if id == TAGLIA {
                    self.copia();
                }
                let v = core::mem::take(&mut self.scelti);
                self.cambia(|s| s.togli(&v));
            }
            INCOLLA if self.canta_su() => self.incolla_parole(cx, self.pagina().0),
            INCOLLA => self.incolla(),
            testo::CAMBIA..=testo::VIA_TESTO => self.menu_verso(id),
            consegna::CONDIVIDI => self.condividi(),
            id if (1..=2).contains(&id.wrapping_sub(finito::VISTE)) => {
                self.menu(cx, facile::AVANZATA);
                self.menu(cx, MIXA);
                self.giu_consegna(cx, consegna::Cosa::Vista((id - finito::VISTE) as u8), Rect::default());
            }
            tavola::PRONTE..=tavola::FINE => self.menu_tavola(id),
            finito::CARATTERE..=finito::FINE => self.menu_finito(id),
            DOPPIA if !self.scelti.is_empty() => {
                let v = self.scelti.clone();
                let mut messi = Vec::new();
                self.cambia(|s| messi = s.doppia(&v));
                self.scelti = messi;
            }
            DIVIDI => self.dividi(),
            TUTTI => self.scelti = self.song.tracks.iter().enumerate().flat_map(|(t, k)| (0..k.regions.len()).map(move |i| (t, i))).collect(),
            ADATTA => self.adatta(),
            PIU | MENO => self.ingrandisci(id == PIU, self.x_di(self.testina).clamp(self.corsie.x, self.corsie.r())),
            LATO => self.lato ^= true,
            LINEE_VOL | LINEE_PAN | LINEE_NO => {
                self.auto = (id != LINEE_NO).then_some(id == LINEE_PAN);
                if self.auto.is_some() && self.momento != 0 {
                    self.menu(cx, CREA);
                }
            }
            automa::VIA_NODO => self.via_nodo(self.nodo.0, self.nodo.1),
            automa::VIA_LINEA => self.via_nodo(self.nodo.0, None),
            CREA | MIXA | canta::CANTA => {
                self.fac.era = None;
                self.motore.vecchio = true;
                self.va_a(match id { MIXA => 1, canta::CANTA => 2, _ => 0 });
                self.mx.bus = None;
                (self.rullo.fuoco, self.forbici) = (false, false);
                self.scelti.clear();
                self.rullo.scelte.clear();
            }
            canta::TRACCE..=canta::FINE => self.su_traccia((id - canta::TRACCE) as usize),
            mixer::AGGIUNGI..=mixer::VIA_FX => _ = self.menu_effetti(id),
            SCELTA..=4555 => self.scegli(id - SCELTA),
            VIVO if !self.presa.su => self.dal_vivo(!self.dita.su),
            REGISTRA => self.registra(cx),
            CONTA => (self.song.count_in, self.modificato) = (!self.song.count_in, true),
            TIENI => self.tieni(),
            CARTELLA if ce => self.fai(cx, Zona::Cartella(t), Rect::default()),
            BUTTA if ce => {
                let n = self.fila;
                self.cambia(|s| s.butta_prova(t, n));
            }
            BUTTATE if ce => self.cambia(|s| s.butta_prove(t)),
            RIFAI => self.rifai(cx, 0),
            4257..=4259 => self.vota((id - VOTO) as u8),
            PROVA..SCELTA if id < mixer::AGGIUNGI => {
                if let Some(&p) = self.scelti.first() {
                    self.cambia_prova(p, (id - PROVA) as u8);
                }
            }
            NOTE => {
                let su = self.sotto() != Some(0);
                (self.rullo.su, self.rullo.scheda, self.rullo.fuoco) = (su, 0, su);
            }
            armonia::ACCORDI..=armonia::FINE => self.verbo_accordi(id),
            musica::MUSICISTI..=musica::FINE => self.verbo_musica(id),
            strumento::SUONI => self.verbo_strumento(),
            facile::FACILE | facile::AVANZATA => {
                cx.cfg.dia_facile = id == facile::FACILE;
                self.vedi(cx.cfg.dia_facile);
            }
            ATEMPO..=OTTAVA_GIU => self.verbo_note(id),
            GRIGLIA..NUOVA => self.rullo.griglia = ((id - GRIGLIA) as usize).min(note::GRIGLIE.len() - 1),
            REGISTRATI => {
                self.suoni.chiedi();
                self.motore.riprova();
            }
            MUTO if ce => self.cambia(|s| s.tracks[t].mute ^= true),
            SOLO if ce => self.cambia(|s| s.tracks[t].solo ^= true),
            VIA if ce => {
                self.smetti();
                self.aperta = None;
                self.scelti.clear();
                self.cambia(|s| drop(s.tracks.remove(t)));
            }
            NUOVA..AGGANCIO => self.nuova_traccia((id - NUOVA) as usize),
            AGGANCIO..TONO => self.aggancio = ((id - AGGANCIO) as usize).min(AGGANCI.len() - 1),
            TONO..SUONO => self.cambia(|s| (s.key, s.minor) = (((id - TONO) % 12) as u8, id - TONO > 11)),
            VELO.. => self.rullo.velo = (id > VELO).then(|| (id - VELO - 1) as usize),
            SUONO.. if ce && ((id - SUONO) as usize) < PATCHES.len() => self.cambia(|s| s.cambia_suono(t, id - SUONO)),
            _ => {}
        }
    }

    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        self.salva(cx);
        self.file.filter(|&f| cx.fs.exists(f))
    }
}

impl Diapason {
    /// Scorre quanto basta perché la traccia scelta si veda tutta.
    fn mostra_traccia(&mut self) {
        let (y, h) = (self.giu_di(self.traccia), self.alta(self.traccia).min(self.corsie.h));
        self.y0 = self.y0.clamp((y + h - self.corsie.h).max(0), y.max(0));
    }
    /// La testina che esce dalla vista se la porta dietro.
    fn segui(&mut self) {
        if !self.canta_su() && self.corsie.w > 0 && self.gesto == Gesto::No && !(self.corsie.x..self.corsie.r() - 8).contains(&self.x_di(self.testina)) {
            self.scorri_a(self.testina as i64 - (self.corsie.w as i64 / 12) * 64 * self.song.bar() as i64 / self.zoom.max(1) as i64);
        }
    }
    /// Come si chiama lo stile di chi suona un pezzo.
    fn stile(r: &Region) -> Option<String> {
        Some(match &r.body {
            Body::Session(p) => studio::STYLES[p.style as usize % studio::STYLES.len()].1.into(),
            Body::Drums(g) => suite::diapason::drummers()[g.who as usize % suite::diapason::drummers().len()].genre.into(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gli stessi gesti della mano, dalla scrivania: spostare, tagliare, accorciare, tornare indietro.
    #[test]
    fn i_gesti_sui_pezzi() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn posto(d: &mut crate::Desk, id: u32, bar: u32, t: i32) -> (i32, i32) {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            let a = io(d, id);
            (a.x_di(bar * a.song.bar()), a.corsie.y - a.y0 + t * vista::ALTA + 40)
        }
        let bar = io(&mut d, id).song.bar();
        let intero = io(&mut d, id).song.clone();
        // La seconda chitarra del primo ritornello, quattro battute avanti e una traccia sotto: copre il pianoforte.
        let (a, b) = (posto(&mut d, id, 14, 4), posto(&mut d, id, 18, 5));
        d.drag_mouse(a.0, a.1, b.0, b.1);
        let s = &io(&mut d, id).song;
        assert_eq!((s.tracks[4].regions.len(), s.tracks[5].regions.iter().find(|r| r.at == 16 * bar).map(|r| r.len)), (1, Some(8 * bar)));
        assert!(s.tracks[5].regions.windows(2).all(|w| w[0].end() <= w[1].at), "niente si sovrappone");
        d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
        assert!(io(&mut d, id).song == intero);
        // Il bordo destro del basso della strofa, due battute più corto.
        let (a, b) = (posto(&mut d, id, 12, 2), posto(&mut d, id, 10, 2));
        d.drag_mouse(a.0 - 3, a.1, b.0, b.1);
        assert_eq!(io(&mut d, id).song.tracks[2].regions[0].len, 6 * bar);
        // Le forbici sulla chitarra, poi la metà nuova via con Canc.
        io(&mut d, id).forbici = true;
        let a = posto(&mut d, id, 8, 3);
        d.click(a.0, a.1);
        assert_eq!(io(&mut d, id).song.tracks[3].regions.len(), 7);
        d.key(Key::Delete, Mods::NONE);
        assert_eq!(io(&mut d, id).song.tracks[3].regions.iter().map(|r| r.at / bar).collect::<Vec<_>>(), [0, 4, 12, 20, 28, 36]);
        // Ingrandito, la barra in fondo porta alla fine del brano; il brano si salva da sé e si rilegge uguale.
        d.key(Key::Char('z'), Mods::NONE);
        (0..6).for_each(|_| d.key(Key::Char('+'), Mods::NONE));
        posto(&mut d, id, 0, 0);
        let c = io(&mut d, id).corsie;
        d.drag_mouse(c.x + 10, c.b() - 12, c.r() - 4, c.b() - 12);
        assert!(io(&mut d, id).x0 > 20 * bar);
        d.settle();
        let (f, s) = (io(&mut d, id).file.expect("salvato"), io(&mut d, id).song.clone());
        assert!(matches!(&d.fs.node(f).kind, Kind::Text(t) if Song::from_text(t).unwrap() == s) && d.fs.node(f).name == "Vento di mare.diapason");
    }

    /// Le note sotto il brano: due clic sul pezzo le aprono, poi si portano, si scrivono, si allungano, si tolgono.
    #[test]
    fn i_gesti_sulle_note() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn note(d: &mut crate::Desk, id: u32) -> Vec<suite::diapason::Note> {
            let a = io(d, id);
            a.song.suonate(a.rullo.pezzo.unwrap())
        }
        /// Dove si vede la nota `i` del pezzo.
        fn dove(d: &mut crate::Desk, id: u32, i: usize) -> Rect {
            io(d, id).zone.iter().find(|z| z.1 == Zona::Nota(i)).expect("la nota si vede").0
        }
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let a = io(&mut d, id);
        let (x, y) = (a.x_di(14 * a.song.bar()), a.corsie.y + 6 * vista::ALTA + 40);
        d.double_click(x, y);
        let a = io(&mut d, id);
        assert_eq!((a.rullo.su, a.rullo.pezzo, a.traccia), (true, Some((6, 0)), 6));
        let prima = note(&mut d, id);
        // Una nota due righe più su e un movimento avanti, sulla griglia.
        let i = prima.iter().position(|n| n.at < TPQ / 4 && n.key < 70).unwrap();
        let (z, a) = (dove(&mut d, id, i), io(&mut d, id));
        let (alta, mov) = (a.rullo.alta, a.nx(TPQ) - a.nx(0));
        d.drag_mouse(z.cx(), z.cy(), z.cx() + mov, z.cy() - 2 * alta);
        let ora = note(&mut d, id);
        assert_eq!((ora[i].at, ora[i].key, ora.len()), (TPQ, prima[i].key + 2, prima.len()));
        d.key(Key::Char('z'), ctrl);
        assert!(note(&mut d, id) == prima);
        // Il bordo destro, un movimento più corta; poi Canc, e Annulla la riporta.
        let z = dove(&mut d, id, i);
        d.drag_mouse(z.r() - 2, z.cy(), z.r() - 2 - mov, z.cy());
        let fine = note(&mut d, id)[i].end();
        assert!(fine % (TPQ / 4) == 0 && fine.abs_diff(prima[i].end() - TPQ) < TPQ / 4, "{fine} da {}", prima[i].end());
        d.key(Key::Delete, Mods::NONE);
        assert_eq!(note(&mut d, id).len(), prima.len() - 1);
        (0..2).for_each(|_| d.key(Key::Char('z'), ctrl));
        assert!(note(&mut d, id) == prima && io(&mut d, id).scelti == [(6, 0)], "Canc ha tolto la nota, non il pezzo");
        // La matita: mettere e tirare è una mossa sola.
        d.key(Key::Char('b'), Mods::NONE);
        let a = io(&mut d, id).rullo.area;
        let (x, y) = (a.x + 3 * mov + 6, a.b() - 3);
        d.drag_mouse(x, y, x + 2 * mov - 5, y);
        let ora = note(&mut d, id);
        assert_eq!((ora.len(), ora.last().map(|n| (n.at, n.len % TPQ))), (prima.len() + 1, Some((3 * TPQ, 0))));
        d.key(Key::Char('z'), ctrl);
        assert!(note(&mut d, id) == prima);
        // La forza, tirando lo stelo; tutte più su di un semitono con la freccia.
        d.key(Key::Char('b'), Mods::NONE);
        let z = dove(&mut d, id, i);
        d.click(z.cx(), z.cy());
        let (a, x) = (io(&mut d, id).rullo.area, z.x + 2);
        d.drag_mouse(x, a.b() + 30, x, a.b() + 20);
        assert!(note(&mut d, id)[i].vel > prima[i].vel);
        d.key(Key::Char('a'), ctrl);
        d.key(Key::Up, Mods::NONE);
        assert!(note(&mut d, id).iter().zip(&prima).all(|(a, b)| a.key == b.key + 1));
    }

    /// Il mixer: si accende un effetto, se ne aggiunge uno, lo si porta altrove, lo si toglie; ogni volta si torna.
    #[test]
    fn i_gesti_sul_mixer() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn zona(d: &mut crate::Desk, id: u32, z: Zona) -> Rect {
            io(d, id).zone.iter().rev().find(|q| q.1 == z).unwrap_or_else(|| panic!("{z:?} si vede")).0
        }
        let nomi = |d: &mut crate::Desk, c: usize| io(d, id).song.canale(c).unwrap().fxs.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        d.key(Key::Char('x'), Mods::NONE);
        let intero = io(&mut d, id).song.clone();
        // Il punto della piastra spegne l'effetto.
        let z = zona(&mut d, id, Zona::Punto(0, 0));
        d.click(z.cx(), z.cy());
        assert!(!io(&mut d, id).song.tracks[0].fxs[0].on);
        d.key(Key::Char('z'), ctrl);
        assert!(io(&mut d, id).song == intero);
        // La piastra si apre con un clic, Esc la chiude.
        let z = zona(&mut d, id, Zona::Piastra(0, 1));
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).fin.is_some());
        zona(&mut d, id, Zona::Fin(finestra::Fin::Soglia));
        d.key(Key::Esc, Mods::NONE);
        assert!(io(&mut d, id).fin.is_none());
        // Tirata su un altro canale, ci va.
        let (a, b) = (zona(&mut d, id, Zona::Piastra(0, 1)), zona(&mut d, id, Zona::Piu(SALA)));
        d.drag_mouse(a.cx(), a.cy(), b.cx(), b.cy());
        assert_eq!((nomi(&mut d, 0).len(), nomi(&mut d, SALA)), (intero.tracks[0].fxs.len() - 1, vec![String::from("riverbero"), "compressore".into()]));
        d.key(Key::Char('z'), ctrl);
        assert!(io(&mut d, id).song == intero);
        // La mandata dell'eco e il volume dell'uscita, con la mano.
        let z = zona(&mut d, id, Zona::Mandata(0, 1));
        d.drag_mouse(z.x + 2, z.cy(), z.cx(), z.cy());
        assert!((45..55).contains(&io(&mut d, id).song.tracks[0].fx.echo));
        let z = zona(&mut d, id, Zona::Cursore(USCITA));
        // «Vento di mare» ha già una linea sull'uscita: il cursore la sposta tutta, se no non farebbe niente.
        let linea = io(&mut d, id).song.master.auto_vol.clone();
        d.drag_mouse(z.cx(), z.y + z.h / 6, z.cx(), z.y + z.h / 4);
        let a = io(&mut d, id);
        assert!(a.song.master.vol < 80 && a.song.master.auto_vol[0].1 < linea[0].1);
        // Il volume di tutto il brano arriva in fondo.
        (0..2000).for_each(|_| _ = io(&mut d, id).passo_volume(16));
        let (lufs, picco) = io(&mut d, id).mx.volume.tutto.expect("contato");
        let s = &io(&mut d, id).song;
        assert!(lufs > -30.0 && lufs < -8.0 && picco <= 0.1, "{lufs} {picco} {} {:?}", s.master.vol, s.tracks.iter().map(|t| (t.vol, t.auto_vol.len(), t.mute, t.solo)).collect::<Vec<_>>());
    }

    /// Le linee: un punto si mette, si tira, si toglie; il cursore alza tutta la linea.
    #[test]
    fn le_linee_di_volume() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        d.key(Key::Char('v'), Mods::NONE);
        let intero = io(&mut d, id).song.clone();
        let q = io(&mut d, id).zone.iter().find(|z| matches!(z.1, Zona::Linea(0, _))).unwrap().0;
        d.click(q.x + 40, q.cy());
        d.click(q.x + 240, q.b() - 8);
        let v = io(&mut d, id).song.tracks[0].auto_vol.clone();
        assert!(v.len() == 2 && v[0].0 < v[1].0 && v[1].1 < v[0].1, "{v:?}");
        // Il primo punto tirato oltre il secondo si ferma prima.
        let n = io(&mut d, id).zone.iter().find(|z| matches!(z.1, Zona::Nodo(0, 0, _))).unwrap().0;
        d.drag_mouse(n.cx(), n.cy(), q.x + 500, n.cy());
        assert_eq!(io(&mut d, id).song.tracks[0].auto_vol[0].0, v[1].0 - 1);
        d.key(Key::Char('z'), ctrl);
        assert_eq!(io(&mut d, id).song.tracks[0].auto_vol, v);
        // Con la linea, il volume del canale la sposta tutta.
        let at = io(&mut d, id).testina;
        automa::porta_vol(&mut io(&mut d, id).song, 0, 90, at);
        let w = io(&mut d, id).song.tracks[0].auto_vol.clone();
        assert_eq!(w[0].1 - v[0].1, w[1].1 - v[1].1);
        io(&mut d, id).via_nodo(0, None);
        assert!(io(&mut d, id).song.tracks[0].auto_vol.is_empty());
        (0..3).for_each(|_| d.key(Key::Char('z'), ctrl));
        assert!(io(&mut d, id).song.tracks[0].auto_vol == intero.tracks[0].auto_vol);
    }
}

