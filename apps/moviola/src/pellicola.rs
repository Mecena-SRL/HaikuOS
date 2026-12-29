//! Una ripresa aperta: il fotogramma giusto a ogni istante, e il suo suono. Del file si legge solo ciò che serve.
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    vec,
    vec::Vec,
};
use core::cell::{Cell, RefCell};
use haiku_moviola::tempo::{Cadenza, Tempo, SECONDO};
use prisma::{
    audio::{self, Stream},
    codec::{self, AudioDecoder},
    container::{self, Codec, Place, Reader, Track},
    image::{self, ops},
    video::{Decoder, Shot},
    Error, Image, Result,
};

/// Un file dato da chi usa il programma: si legge a pezzi, da dove si vuole.
pub trait File {
    fn lungo(&self) -> u64;
    /// Riempie `b` da `da`; dice quanti byte ha letto.
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize;
    /// Il numero che gli ha dato il guscio: chi esporta lo riapre altrove.
    fn chi(&self) -> u32 {
        0
    }
}

impl File for Vec<u8> {
    fn lungo(&self) -> u64 {
        self.len() as u64
    }
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize {
        container::from_slice(self)(da, b)
    }
}

/// Chi decodifica: noi ([`Nostro`]), o la scheda video. Prende i pacchetti uno alla volta; i fotogrammi escono quando può, e li
/// tiene lui finché non si buttano.
pub trait Scheda {
    /// Il prossimo pacchetto sta da sé, e ciò che non è ancora uscito non serve più. I fotogrammi si tengono grandi `m`.
    fn riparti(&mut self, m: (u32, u32));
    /// C'è posto per un altro pacchetto?
    fn posto(&self) -> bool {
        true
    }
    /// Il pacchetto del fotogramma `n`. Se non `serve`, il fotogramma si butta appena esce.
    fn dai(&mut self, n: usize, serve: bool, b: &[u8]);
    /// Per ora non arriva altro: escano anche quelli che aspettano il seguito. Se non è `subito`, solo quando è ferma da un po'.
    /// Vero se l'ha fatto: il prossimo pacchetto dovrà stare da sé.
    fn svuota(&mut self, subito: bool) -> bool;
    /// Il prossimo fotogramma uscito, e se è venuto bene; `usize::MAX`: si è svuotata, non ne esce altro. `Eof`: ha perso tutto, si
    /// riparte. Altri errori: questo filmato non lo sa leggere.
    fn esce(&mut self) -> Result<Option<(usize, bool)>>;
    /// Il fotogramma `n`, grande `m`.
    fn immagine(&mut self, n: usize, m: (u32, u32)) -> Image;
    fn butta(&mut self, n: usize);
}
/// Dà una scheda per una traccia, se ce n'è una che la sa leggere e conviene; o anche se non conviene, quando noi non ci riusciamo.
pub type Schede = Rc<dyn Fn(&Track, bool) -> Option<Box<dyn Scheda>>>;

/// Un file che non si può leggere a pezzi entra tutto in memoria, se è più piccolo di così.
const INTERO: u64 = 1 << 30;

fn intero(f: &dyn File) -> Result<Vec<u8>> {
    if f.lungo() > INTERO {
        return Err(Error::Unsupported);
    }
    let mut b = vec![0; f.lungo() as usize];
    let n = f.leggi(0, &mut b);
    b.truncate(n);
    Ok(b)
}

/// Com'è fatto un filmato, e dove stanno i suoi pacchetti.
pub struct Filmato {
    file: Rc<dyn File>,
    /// 0 = un'immagine ferma.
    pub lungo: Tempo,
    /// L'ora del primo fotogramma, come l'ha scritta la camera.
    pub tc: Tempo,
    pub immagini: Option<Immagini>,
    pub suono: Option<Suono>,
    /// Il formato delle immagini, se non si sa leggere.
    pub ignoto: Option<&'static str>,
    /// Chi lo può decodificare al posto nostro, finché non dice che non lo sa leggere.
    pub schede: RefCell<Option<Schede>>,
    /// Noi non lo sappiamo leggere.
    difficile: Cell<bool>,
    /// Le immagini ci sono ma non le legge nessuno.
    pub muto: Cell<bool>,
}

pub struct Immagini {
    pub traccia: Track,
    pub fps: Cadenza,
    /// Come si vedono, già girate dritte.
    pub larga: u32,
    pub alta: u32,
    /// In ordine di decodifica; `tempo` dice che posto ha ognuno in `ordine`.
    posti: Vec<Place>,
    tempo: Vec<u32>,
    /// In ordine di tempo: l'istante e il posto in `posti`.
    ordine: Vec<(Tempo, u32)>,
    /// Da dove si può ripartire, in ordine di decodifica.
    chiavi: Vec<u32>,
    ferma: Option<Rc<Shot>>,
}

pub struct Suono {
    pub traccia: Track,
    pub hz: u32,
    pub canali: usize,
    /// Campioni per canale.
    pub lungo: i64,
    posti: Vec<Place>,
    /// Campioni d'avvio che non si ascoltano, quando li dice il formato e non i tempi dei pacchetti.
    avvio: i64,
    /// Campioni di un pacchetto, se il file arrotonda i tempi ai millesimi: si rimettono in fila contando quelli, se no a ogni
    /// taglio si sente uno scatto. 0 = i tempi sono precisi.
    passo: i64,
    /// Il file intero, per i formati che non si leggono a pezzi.
    tutto: Option<Rc<Vec<u8>>>,
}

fn tempo(pts: i64, ticks: u32) -> Tempo {
    let t = ticks.max(1) as i128;
    ((pts as i128 * SECONDO as i128 + t / 2).div_euclid(t)) as Tempo
}

/// Le cadenze che si incontrano; un filmato fatto col telefono ci gira attorno.
const CADENZE: [(u32, u32); 12] = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (48000, 1001), (48, 1), (50, 1), (60000, 1001), (60, 1), (100, 1), (120, 1)];

fn cadenza(ordine: &[(Tempo, u32)]) -> Cadenza {
    let n = ordine.len() as i64 - 1;
    let lungo = ordine.last().map_or(0, |x| x.0) - ordine.first().map_or(0, |x| x.0);
    if n < 1 || lungo <= 0 {
        return Cadenza { n: 25, d: 1 };
    }
    let v = n as f64 * SECONDO as f64 / lungo as f64;
    let vicina = |&&(n, d): &&(u32, u32)| (v * d as f64 / n as f64 - 1.0).abs();
    let c = CADENZE.iter().min_by(|a, b| vicina(a).total_cmp(&vicina(b))).unwrap();
    // Fra 24 e 23,976 passa un millesimo: con pochi fotogrammi scritti in millisecondi non si distinguono, e va bene il più vicino.
    if vicina(&c) < 0.004 {
        return Cadenza { n: c.0, d: c.1 };
    }
    Cadenza { n: ((v * 100.0 + 0.5) as u32).clamp(1, 1_000_000), d: 100 }
}

impl Filmato {
    fn vuoto(file: Rc<dyn File>) -> Filmato {
        Filmato { file, lungo: 0, tc: 0, immagini: None, suono: None, ignoto: None, schede: RefCell::default(), difficile: Cell::new(false), muto: Cell::new(false) }
    }
    pub fn apri(file: Rc<dyn File>) -> Result<Filmato> {
        let mut testa = [0; 64];
        let n = file.leggi(0, &mut testa);
        let testa = &testa[..n];
        let mut leggi = |da: u64, b: &mut [u8]| file.leggi(da, b);
        if let Ok((t, da, byte, ora)) = audio::wav::open(file.lungo(), &mut leggi) {
            let uno = t.bits.div_ceil(8) as u64 * t.channels as u64;
            let pezzo = uno * 4096;
            let posti = (0..byte.div_ceil(pezzo)).map(|i| {
                let pts = (i * 4096) as i64;
                Place { track: 0, pts, dts: pts, key: true, off: da + i * pezzo, len: pezzo.min(byte - i * pezzo) as usize }
            });
            let suono = Suono { hz: t.rate, canali: t.channels as usize, lungo: (byte / uno) as i64, posti: posti.collect(), avvio: 0, passo: 0, tutto: None, traccia: t };
            return Ok(Filmato { lungo: tempo(suono.lungo, suono.hz), tc: tempo(ora as i64, suono.hz), suono: Some(suono), ..Filmato::vuoto(file) });
        }
        if image::sniff(testa).is_some() && !matches!(container::sniff(testa), Some(container::Format::Mp4 | container::Format::Avi)) {
            let i = image::decode(&intero(&*file)?)?;
            let (larga, alta) = (i.w, i.h);
            let traccia = Track { video: true, w: larga, h: alta, codec: Codec::Png, ..Default::default() };
            let immagini = Immagini { traccia, fps: Cadenza { n: 25, d: 1 }, larga, alta, posti: vec![], tempo: vec![], ordine: vec![(0, 0)], chiavi: vec![], ferma: Some(Rc::new(Shot::Rgb(i))) };
            return Ok(Filmato { immagini: Some(immagini), ..Filmato::vuoto(file) });
        }
        if container::sniff(testa).is_none() {
            // MP3, FLAC, AIFF…
            return Filmato::solo_suono(file);
        }
        let aperto = Reader::open(file.lungo(), &mut leggi).ok().and_then(|mut r| r.places().map(|v| (r.tracks, v, r.time)));
        let (tracce, posti, tc, file) = match aperto {
            Some((t, v, tc)) => (t, v, tc, file),
            // Gli altri contenitori si scorrono una volta: dei pacchetti si fa un file solo, in memoria.
            None => {
                let d = container::demux(&intero(&*file)?)?;
                let mut m = Vec::with_capacity(d.packets.iter().map(|p| p.data.len()).sum());
                let posti = d.packets.iter().map(|p| {
                    m.extend_from_slice(&p.data);
                    Place { track: p.track, pts: p.pts, dts: p.dts, key: p.key, off: (m.len() - p.data.len()) as u64, len: p.data.len() }
                });
                let posti: Vec<_> = posti.collect();
                (d.tracks, posti, None, Rc::new(m) as Rc<dyn File>)
            }
        };
        let di = |t: &Track| posti.iter().filter(|p| p.track == t.id).copied().collect::<Vec<_>>();
        let immagini = tracce.iter().find(|t| t.video && codec::can_decode(t.codec)).and_then(|t| Immagini::nuove(t, di(t)));
        let suono = tracce.iter().filter(|t| !t.video).find_map(|t| Suono::nuovo(t, di(t), &*file));
        let lungo = match &immagini {
            Some(i) => i.lungo(),
            None => suono.as_ref().map_or(tracce.first().ok_or(Error::Format)?.duration_ms as Tempo * (SECONDO / 1000), |s| tempo(s.lungo, s.hz)),
        };
        let ignoto = tracce.iter().find(|t| t.video && immagini.is_none()).map(|t| codec::name(t.codec));
        let tc = tc.map_or(0, |c| c.frame as Tempo * (SECONDO / c.rate.0.max(1) as Tempo) * c.rate.1 as Tempo);
        Ok(Filmato { lungo, tc, immagini, suono, ignoto, ..Filmato::vuoto(file) })
    }

    fn solo_suono(file: Rc<dyn File>) -> Result<Filmato> {
        let b = Rc::new(intero(&*file)?);
        let s = Stream::open(Tutto(b.clone()))?;
        let traccia = Track { rate: s.rate, channels: s.channels, timescale: s.rate, ..Default::default() };
        let suono = Suono { hz: s.rate, canali: s.channels as usize, lungo: s.frames as i64, posti: vec![], avvio: 0, passo: 0, tutto: Some(b), traccia };
        Ok(Filmato { lungo: tempo(suono.lungo, suono.hz), suono: Some(suono), ..Filmato::vuoto(file) })
    }

    /// Per ritrovarlo se si sposta: i primi byte, quelli in mezzo e gli ultimi.
    pub fn impronta(&self) -> u64 {
        let n = self.file.lungo();
        let mut b = [0; 4096];
        [0, n / 2, n.saturating_sub(4096)].iter().fold(0xcbf2_9ce4_8422_2325, |h, &da| {
            let k = self.file.leggi(da, &mut b);
            b[..k].iter().fold(h, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
        })
    }
    pub fn byte(&self) -> u64 {
        self.file.lungo()
    }
    /// Il numero del suo file.
    pub fn chi(&self) -> u32 {
        self.file.chi()
    }
}

impl Immagini {
    fn nuove(t: &Track, mut posti: Vec<Place>) -> Option<Immagini> {
        if posti.windows(2).any(|w| w[1].dts < w[0].dts) {
            posti.sort_by_key(|p| p.dts);
        }
        let mut ordine: Vec<_> = posti.iter().enumerate().map(|(i, p)| (tempo(p.pts, t.timescale), i as u32)).collect();
        ordine.sort_by_key(|x| x.0);
        let mut tempo = vec![0; posti.len()];
        ordine.iter().enumerate().for_each(|(i, x)| tempo[x.1 as usize] = i as u32);
        let chiavi = (0..posti.len() as u32).filter(|&i| i == 0 || posti[i as usize].key).collect();
        let (larga, alta) = if t.turns % 2 == 1 { (t.h, t.w) } else { (t.w, t.h) };
        (!posti.is_empty() && larga > 0 && alta > 0).then(|| Immagini { traccia: t.clone(), fps: cadenza(&ordine), larga, alta, posti, tempo, ordine, chiavi, ferma: None })
    }
    fn lungo(&self) -> Tempo {
        self.ordine.last().map_or(0, |x| x.0 + self.fps.fot())
    }
    /// Il fotogramma che si vede all'istante `t`. Chi scrive i tempi in millesimi arrotonda: gliene si concede uno.
    pub fn numero(&self, t: Tempo) -> usize {
        self.ordine.partition_point(|x| x.0 <= t + SECONDO / 900).saturating_sub(1)
    }
    /// L'istante del fotogramma `n`.
    pub fn quando(&self, n: usize) -> Tempo {
        self.ordine[n.min(self.ordine.len() - 1)].0
    }
    /// Il fotogramma `n` sta da sé, o il più vicino prima di lui che ci sta.
    pub fn chiave(&self, n: usize) -> usize {
        self.tempo.get(self.riparti(n)).map_or(0, |&k| k as usize)
    }
    /// Da che pacchetto si riparte per arrivare al fotogramma `n`.
    fn riparti(&self, n: usize) -> usize {
        let Some(&(t, posto)) = self.ordine.get(n) else { return 0 };
        let i = self.chiavi.partition_point(|&k| k <= posto);
        self.chiavi[..i].iter().rev().find(|&&k| self.ordine[self.tempo[k as usize] as usize].0 <= t).map_or(0, |&k| k as usize)
    }
}

/// Il nostro decodificatore: fa tutto subito.
struct Nostro {
    traccia: Track,
    dec: Decoder,
    uscito: Result<Option<(usize, bool)>>,
    foto: BTreeMap<usize, Shot>,
}

impl Scheda for Nostro {
    fn riparti(&mut self, _: (u32, u32)) {
        // Nuovo, non azzerato: qualche decodificatore si porta dietro qualcosa da dove stava.
        if let Ok(d) = Decoder::new(&self.traccia) {
            self.dec = d;
        }
    }
    fn dai(&mut self, n: usize, serve: bool, b: &[u8]) {
        if !serve && self.dec.skip(b) {
            return;
        }
        self.uscito = match self.dec.decode(b) {
            Err(Error::Unsupported) => Err(Error::Unsupported),
            _ if !serve => Ok(None),
            Ok(Some(s)) => {
                self.foto.insert(n, s);
                Ok(Some((n, true)))
            }
            _ => Ok(Some((n, false))),
        };
    }
    fn svuota(&mut self, _: bool) -> bool {
        false
    }
    fn esce(&mut self) -> Result<Option<(usize, bool)>> {
        core::mem::replace(&mut self.uscito, Ok(None))
    }
    fn immagine(&mut self, n: usize, m: (u32, u32)) -> Image {
        self.foto[&n].image(m.0, m.1)
    }
    fn butta(&mut self, n: usize) {
        self.foto.remove(&n);
    }
}

/// Com'è andato un passo di [`Proiettore::verso`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Passo {
    /// Il fotogramma c'è.
    Fatto,
    /// Ne servono altri.
    Ancora,
    /// Tocca alla scheda: si torna più tardi.
    Aspetta,
    /// Non c'è posto per i pacchetti che servono: più tardi, e prima di quelli che vengono dopo.
    Pieno,
}

/// Le immagini di un filmato, una dopo l'altra. Ne serve uno per ogni punto che si guarda insieme: in una dissolvenza fra due
/// pezzi della stessa ripresa sono due.
pub struct Proiettore {
    di: Rc<Filmato>,
    /// Nessuno, se è un'immagine sola o non la sa leggere nessuno.
    chi: Option<Box<dyn Scheda>>,
    nostro: bool,
    /// Il prossimo pacchetto. In fondo a tutto: si deve ripartire da uno che sta da sé.
    a: usize,
    /// Il fotogramma da cui si è ripartiti: a quelli prima di lui manca qualcosa.
    da: usize,
    /// I fotogrammi usciti, e a quanti quarti della misura intera; `None` = rovinato.
    pronti: BTreeMap<usize, Option<u32>>,
    /// Quelli dati e non ancora usciti.
    attesi: BTreeSet<usize>,
    /// Quanti se ne tengono, e quanto grandi.
    tengo: usize,
    quarti: u32,
    /// Il fotogramma che si guarda.
    n: usize,
    /// Quanti pacchetti si danno dopo il suo: alcuni escono solo quando arrivano i seguenti. Zero = si guarda un fotogramma qua e
    /// uno là, e dopo ognuno la scheda si svuota.
    pub avanti: usize,
}

impl Proiettore {
    pub fn nuovo(di: Rc<Filmato>) -> Option<Proiettore> {
        let ferma = di.immagini.as_ref()?.ferma.is_some();
        let mut p = Proiettore { di, chi: None, nostro: false, a: usize::MAX, da: 0, pronti: BTreeMap::new(), attesi: BTreeSet::new(), tengo: 0, quarti: 1, n: 0, avanti: 6 };
        if !ferma {
            p.scegli();
        }
        Some(p)
    }
    /// Chi se ne occupa da qui in poi.
    fn scegli(&mut self) {
        let t = &self.di.immagini.as_ref().unwrap().traccia;
        let difficile = self.di.difficile.get();
        self.chi = self.di.schede.borrow().as_ref().and_then(|f| f(t, difficile));
        self.nostro = self.chi.is_none();
        if self.nostro {
            let dec = if difficile { None } else { Decoder::new(t).ok() };
            self.chi = dec.map(|dec| Box::new(Nostro { dec, traccia: t.clone(), uscito: Ok(None), foto: BTreeMap::new() }) as _);
            self.quarti = 4;
        }
        self.di.muto.set(self.chi.is_none());
        self.pronti.clear();
        self.ricomincia();
    }
    /// Il prossimo pacchetto sarà uno che sta da sé.
    fn ricomincia(&mut self) {
        let t = &self.di.immagini.as_ref().unwrap().traccia;
        // Tanti quanti stanno in 64 MB dei nostri o 160 della scheda; mai meno di quanti ne servono a rimetterli in ordine.
        let (mega, punto, meno) = if self.nostro { (64, 24, 8) } else { (160, 4 * self.quarti * self.quarti, 10) };
        self.tengo = ((mega << 20) / (t.w as usize * t.h as usize * punto as usize / 16).max(1)).clamp(meno, 48).max(self.avanti + 2);
        self.a = usize::MAX;
        self.attesi.clear();
    }
    /// Si guarda il fotogramma `n`.
    pub fn guarda(&mut self, n: usize) {
        self.n = n;
    }
    /// Le immagini servono grandi `m`: la scheda ne tiene quanto basta, a quarti, per non ricominciare a ogni ritocco.
    pub fn grandi(&mut self, m: (u32, u32)) {
        let t = &self.di.immagini.as_ref().unwrap().traccia;
        let m = coricata(t.turns, m);
        let q = (m.0 * 4).div_ceil(t.w).max((m.1 * 4).div_ceil(t.h)).clamp(1, 4);
        if q > self.quarti {
            self.quarti = q;
            self.ricomincia();
        }
    }
    /// Il fotogramma `n` c'è, e abbastanza grande.
    fn ce(&self, n: usize) -> bool {
        self.pronti.get(&n).is_some_and(|q| q.is_none_or(|q| q >= self.quarti))
    }
    /// Quanti pacchetti mancano al fotogramma `n`.
    pub fn manca(&self, n: usize) -> usize {
        let i = self.di.immagini.as_ref().unwrap();
        if self.chi.is_none() || self.ce(n) {
            return 0;
        }
        if self.attesi.contains(&n) {
            return 1;
        }
        let (posto, da) = (i.ordine.get(n).map_or(0, |x| x.1 as usize), i.riparti(n));
        posto + 1 - if posto < self.a || da > self.a { da } else { self.a }
    }
    /// Per arrivare a `n` si passa da quello che si guarda, o al contrario: ripartono dallo stesso fotogramma.
    pub fn stesso_gruppo(&self, n: usize) -> bool {
        self.di.immagini.as_ref().is_some_and(|i| i.riparti(n) == i.riparti(self.n))
    }
    /// Un passo verso il fotogramma `n`: legge al più un pacchetto.
    pub fn verso(&mut self, n: usize) -> Passo {
        let di = self.di.clone();
        let i = di.immagini.as_ref().unwrap();
        let Some(&(_, posto)) = i.ordine.get(n) else { return Passo::Fatto };
        if self.raccogli(n) {
            return Passo::Fatto;
        }
        let Some(s) = &mut self.chi else { return Passo::Fatto };
        let (posto, da, ultimo) = (posto as usize, i.riparti(n), i.posti.len());
        let guardato = n == self.n;
        // Se da qui a dove si riparte manca poco si va in fila: ripartire costa, e quelli in mezzo servono a chi viene prima.
        let salto = if guardato && self.nostro { 0 } else { 8 };
        if (posto < self.a || da > self.a.saturating_add(salto)) && !self.attesi.contains(&n) {
            if !guardato && !self.attesi.is_empty() {
                // Prima esca ciò che è già dentro: serve prima di questo.
                if self.a != usize::MAX {
                    s.svuota(true);
                    self.a = usize::MAX;
                }
                return Passo::Pieno;
            }
            s.riparti((i.traccia.w * self.quarti / 4, i.traccia.h * self.quarti / 4));
            self.attesi.clear();
            (self.a, self.da) = (da, i.tempo[da] as usize);
        }
        if self.a >= ultimo || self.a > posto + if guardato { self.avanti } else { 0 } {
            // Dato tutto. Se ci pensa troppo aspettava altri pacchetti: la prossima volta gliene si danno di più.
            if self.a <= ultimo && s.svuota(self.avanti == 0 || self.a == ultimo) {
                self.avanti = (self.avanti * 2).min(16);
                self.tengo = self.tengo.max(self.avanti + 2);
                self.a = usize::MAX;
            }
            return Passo::Aspetta;
        }
        // Quelli preparati per dopo non devono scacciare quelli di adesso.
        if !s.posto() || !guardato && self.attesi.len() + self.pronti.range(self.n..).count() >= self.tengo {
            return Passo::Pieno;
        }
        let (p, k) = (&i.posti[self.a], i.tempo[self.a] as usize);
        self.a += 1;
        // Quelli lontani da ciò che si cerca servono solo ai prossimi: non se ne fa un'immagine.
        let serve = k + self.tengo >= n;
        if let Some(b) = pacchetto(&*di.file, p) {
            if serve && k >= self.da {
                self.attesi.insert(k);
            }
            s.dai(k, serve, &b);
        } else {
            self.pronti.insert(k, None);
        }
        if self.raccogli(n) { Passo::Fatto } else { Passo::Ancora }
    }
    /// Prende i fotogrammi usciti e butta quelli che non servono più. Vero se `n` c'è.
    fn raccogli(&mut self, n: usize) -> bool {
        while let Some(s) = &mut self.chi {
            match s.esce() {
                Ok(None) => break,
                Ok(Some((k, buono))) => {
                    // Escono in fila: chi doveva uscire prima di lui e non s'è visto è rovinato.
                    let dopo = self.attesi.split_off(&k);
                    self.pronti.extend(core::mem::replace(&mut self.attesi, dopo).into_iter().map(|q| (q, None)));
                    self.attesi.remove(&k);
                    if buono || k >= self.da && k != usize::MAX {
                        self.pronti.insert(k, buono.then_some(self.quarti));
                    }
                }
                Err(Error::Eof) => self.ricomincia(),
                Err(_) => {
                    if self.nostro {
                        self.di.difficile.set(true);
                    } else {
                        self.di.schede.replace(None);
                    }
                    self.scegli();
                }
            }
        }
        let (da, a) = (n.min(self.n), n.max(self.n));
        while self.pronti.len() > self.tengo {
            // Prima quelli già passati, poi i più lontani da qui a dove si va.
            let peso = |k: usize| (n > self.n && k < da || n < self.n && k > a, da.saturating_sub(k) + k.saturating_sub(a), k.abs_diff(self.n));
            let via = [self.pronti.keys().next(), self.pronti.keys().next_back()].into_iter().flatten().copied().max_by_key(|&k| peso(k)).unwrap();
            self.pronti.remove(&via);
            self.chi.as_mut().map(|s| s.butta(via));
        }
        self.ce(n)
    }
    /// Il fotogramma che si ha più vicino a `n`.
    pub fn vicino(&self, n: usize) -> Option<usize> {
        if self.di.immagini.as_ref()?.ferma.is_some() {
            return Some(0);
        }
        let buono = |(k, q): (&usize, &Option<u32>)| q.map(|_| *k);
        self.pronti.range(..=n).rev().find_map(buono).or(self.pronti.range(n..).find_map(buono))
    }
    /// Il fotogramma `k`, uno di quelli che si hanno, dritto e grande `m`.
    pub fn immagine(&mut self, k: usize, m: (u32, u32)) -> Image {
        let i = self.di.immagini.as_ref().unwrap();
        let l = coricata(i.traccia.turns, m);
        let mut g = match (&i.ferma, &mut self.chi) {
            (Some(s), _) => s.image(l.0, l.1),
            (_, Some(s)) => s.immagine(k, l),
            _ => return Image::new(m.0, m.1),
        };
        match i.traccia.turns {
            1 => return ops::rotate90(&g),
            2 => ops::rotate180(&mut g),
            3 => return ops::rotate270(&g),
            _ => {}
        }
        g
    }
}

/// Com'è scritta nel file un'immagine che dritta è grande `m`.
fn coricata(giri: u8, m: (u32, u32)) -> (u32, u32) {
    if giri % 2 == 1 { (m.1, m.0) } else { m }
}

// ------------------------------------------------------------ il suono

/// I byte di un file intero, divisi fra chi li legge.
struct Tutto(Rc<Vec<u8>>);
impl AsRef<[u8]> for Tutto {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Suono {
    fn nuovo(t: &Track, posti: Vec<Place>, file: &dyn File) -> Option<Suono> {
        let mut t = t.clone();
        let pcm = matches!(t.codec, Codec::Pcm | Codec::PcmBe | Codec::PcmF32);
        // Dolby Digital si descrive da sé: canali e frequenza stanno in ogni pacchetto.
        if matches!(t.codec, Codec::Ac3 | Codec::Eac3) {
            t.codec_private = pacchetto(file, posti.first()?)?;
        }
        let ultimo = *posti.last()?;
        let (hz, canali, dopo, avvio, passo) = if pcm {
            (t.rate, t.channels as usize, ultimo.len as i64 / (t.bits.div_ceil(8) as i64 * t.channels as i64).max(1), 0, 0)
        } else {
            let d = codec::audio_decoder(&t).ok()?;
            let n = |p: &Place| Some(d.samples(&pacchetto(file, p)?) as i64);
            (d.rate(), d.channels() as usize, n(&ultimo)?, d.delay() as i64, if t.timescale < d.rate() { n(&posti[0])? } else { 0 })
        };
        if hz == 0 || canali == 0 {
            return None;
        }
        let mut s = Suono { traccia: t, hz, canali, lungo: 0, posti, avvio, passo, tutto: None };
        let tutto = s.dove(&ultimo) + dopo;
        // La coda dell'ultimo pacchetto può non essere suono. Una fine che toglie più di un secondo è scritta male.
        let fine = s.traccia.end.map_or(tutto, |e| s.campione(e, 0)).min(tutto);
        s.lungo = if tutto - fine < hz as i64 { fine.max(0) } else { tutto };
        Some(s)
    }
    /// A che campione comincia un pacchetto.
    fn dove(&self, p: &Place) -> i64 {
        self.campione(p.pts, self.passo)
    }
    /// A che campione cade un tempo del file. L'avvio di alcuni formati sta prima dello zero.
    fn campione(&self, pts: i64, passo: i64) -> i64 {
        let primo = self.posti[0].pts;
        let campioni = |t: i64| (t as i128 * self.hz as i128).div_euclid(self.traccia.timescale.max(1) as i128) as i64;
        let da = campioni(if self.avvio > 0 { primo.max(0) } else { primo }) - self.avvio;
        let mut x = campioni(pts - primo);
        if passo > 0 {
            let y = (x + passo / 2).div_euclid(passo) * passo;
            x = if (x - y).abs() <= self.hz as i64 / 500 { y } else { x };
        }
        da + x
    }
}

fn pacchetto(f: &dyn File, p: &Place) -> Option<Vec<u8>> {
    let mut b = vec![0; p.len];
    (f.leggi(p.off, &mut b) == p.len).then_some(b)
}

enum Voce {
    Pacchi(Box<dyn AudioDecoder>),
    Pcm,
    Intero(Box<Stream<Tutto>>),
}

/// Chi legge il suono di un filmato. Costa poco se si va avanti; se si salta riparte da lì.
pub struct Lettore {
    di: Rc<Filmato>,
    voce: Voce,
    /// Il prossimo pacchetto.
    i: usize,
    /// Campioni interlacciati già decodificati, e a che campione comincia il primo.
    pronti: Vec<f32>,
    da: i64,
}

impl Lettore {
    pub fn nuovo(di: Rc<Filmato>) -> Option<Lettore> {
        let s = di.suono.as_ref()?;
        let voce = match (&s.tutto, s.traccia.codec) {
            (Some(b), _) => Voce::Intero(Stream::open(Tutto(b.clone())).ok()?.into()),
            (_, Codec::Pcm | Codec::PcmBe | Codec::PcmF32) => Voce::Pcm,
            _ => Voce::Pacchi(codec::audio_decoder(&s.traccia).ok()?),
        };
        Some(Lettore { voce, i: 0, pronti: Vec::new(), da: 0, di })
    }

    /// `n` campioni per canale da `da`, interlacciati; fuori dal filmato è silenzio.
    pub fn leggi(&mut self, da: i64, n: usize, out: &mut Vec<f32>) {
        let di = self.di.clone();
        let s = di.suono.as_ref().unwrap();
        let ch = s.canali;
        out.clear();
        out.resize(n * ch, 0.0);
        let (x, y) = (da.max(0), (da + n as i64).min(s.lungo));
        if x >= y {
            return;
        }
        let fine = |l: &Lettore| l.da + (l.pronti.len() / ch) as i64;
        if x < self.da || x > fine(self) + s.hz as i64 {
            // Chi va all'indietro chiede ogni volta un po' prima: gliene si prepara mezzo secondo.
            let indietro = x < self.da && y + s.hz as i64 > self.da;
            self.salta(s, if indietro { (x - s.hz as i64 / 2).max(0) } else { x });
        }
        while fine(self) < y && self.avanti(s, &*di.file) {}
        let (a, b) = (x.max(self.da), y.min(fine(self)));
        if a < b {
            let (p, q) = ((a - da) as usize * ch, (a - self.da) as usize * ch);
            let k = (b - a) as usize * ch;
            out[p..p + k].copy_from_slice(&self.pronti[q..q + k]);
        }
        // Se ne tiene un secondo, per chi torna un po' indietro.
        let via = (x - self.da - s.hz as i64).max(0) as usize;
        if via > s.hz as usize {
            self.pronti.drain(..via * ch);
            self.da += via as i64;
        }
    }

    fn salta(&mut self, s: &Suono, t: i64) {
        self.pronti.clear();
        self.da = t;
        match &mut self.voce {
            Voce::Intero(x) => x.seek(t as u64),
            v => {
                let (prima, pacchi) = if let Voce::Pacchi(d) = v { d.warm() } else { (0, 0) };
                let i = s.posti.partition_point(|p| s.dove(p) <= t - prima as i64).saturating_sub(1);
                self.i = i.saturating_sub(pacchi);
                if let Voce::Pacchi(d) = v {
                    d.reset();
                }
            }
        }
    }

    /// Decodifica un altro pezzo in fondo a `pronti`. Falso alla fine.
    fn avanti(&mut self, s: &Suono, file: &dyn File) -> bool {
        const Q: f32 = 1.0 / 2_147_483_648.0;
        let ch = s.canali;
        let fine = self.da + (self.pronti.len() / ch) as i64;
        let mut w = Vec::new();
        let dove = match &mut self.voce {
            Voce::Intero(x) => {
                let Some(d) = x.next_q31() else { return false };
                self.pronti.extend(d.iter().map(|&v| v as f32 * Q));
                return true;
            }
            v => {
                let Some(p) = s.posti.get(self.i) else { return false };
                let dove = s.dove(p);
                self.i += 1;
                let b = pacchetto(file, p).unwrap_or_default();
                match v {
                    Voce::Pacchi(d) => {
                        if d.decode(&b, &mut w).is_err() {
                            // Un pacchetto rotto tace, ma il tempo passa lo stesso.
                            w.clear();
                            w.resize(d.samples(&b) * ch, 0);
                        }
                    }
                    _ => pcm(&s.traccia, &b, &mut w),
                }
                dove
            }
        };
        // Un buco fra due pacchetti è silenzio; ciò che c'è già, o sta prima del punto cercato, si salta.
        if dove > fine {
            self.pronti.resize(self.pronti.len() + (dove - fine).min(10 * s.hz as i64) as usize * ch, 0.0);
        }
        let via = ((fine - dove).max(0) as usize * ch).min(w.len());
        self.pronti.extend(w[via..].iter().map(|&v| v as f32 * Q));
        true
    }
}

fn pcm(t: &Track, b: &[u8], o: &mut Vec<i32>) {
    let n = t.bits.div_ceil(8).max(1) as usize;
    let int = |i: &mut dyn Iterator<Item = &u8>| i.fold(0u32, |v, &x| v >> 8 | (x as u32) << 24) as i32;
    o.extend(b.chunks_exact(n).map(|c| match t.codec {
        Codec::PcmF32 => (f32::from_le_bytes([c[0], c[1], c[2], c[3]]) * 2_147_483_648.0) as i32,
        _ if n == 1 && t.codec == Codec::Pcm => (c[0] as i32 - 128) << 24,
        Codec::PcmBe => int(&mut c.iter().rev()),
        _ => int(&mut c.iter()),
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use alloc::collections::VecDeque;
    use std::{format, fs, string::String};

    fn dati(n: &str) -> Vec<u8> {
        fs::read(format!("{}/../../prisma/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    /// Una scheda video finta: prende al più quattro pacchetti, lavora quando le pare, fa uscire i fotogrammi in fila e solo quando ne
    /// tiene più di `fondo`; dopo uno svuotamento pretende un pacchetto che stia da sé, e ogni tanto perde tutto.
    struct Finta {
        noi: Nostro,
        coda: VecDeque<(usize, bool, Vec<u8>)>,
        fermi: BTreeMap<usize, bool>,
        usciti: VecDeque<usize>,
        fondo: usize,
        s: u32,
        svuotata: bool,
        riparte: bool,
    }
    const INCAPACE: usize = 99;
    impl Finta {
        fn nuova(t: &Track, fondo: usize) -> Finta {
            let noi = Nostro { dec: Decoder::new(t).unwrap(), traccia: t.clone(), uscito: Ok(None), foto: BTreeMap::new() };
            Finta { noi, coda: VecDeque::new(), fermi: BTreeMap::new(), usciti: VecDeque::new(), fondo, s: 3, svuotata: false, riparte: true }
        }
    }
    impl Scheda for Finta {
        fn riparti(&mut self, m: (u32, u32)) {
            self.noi.riparti(m);
            self.coda.clear();
            self.fermi.clear();
            self.usciti.clear();
            (self.svuotata, self.riparte) = (false, false);
        }
        fn posto(&self) -> bool {
            self.coda.len() < 4
        }
        fn dai(&mut self, n: usize, serve: bool, b: &[u8]) {
            assert!(!self.riparte && self.posto());
            self.coda.push_back((n, serve, b.to_vec()));
        }
        fn svuota(&mut self, subito: bool) -> bool {
            let ora = subito || self.coda.is_empty() && dado(&mut self.s) % 4 == 0;
            self.svuotata |= ora;
            self.riparte |= ora;
            ora
        }
        fn esce(&mut self) -> Result<Option<(usize, bool)>> {
            match dado(&mut self.s) % 200 {
                _ if self.fondo == INCAPACE => return Err(Error::Unsupported),
                0 => {
                    self.riparti((0, 0));
                    self.riparte = true;
                    return Err(Error::Eof);
                }
                1..90 => {}
                _ => {
                    if let Some((n, serve, b)) = self.coda.pop_front() {
                        self.noi.dai(n, true, &b);
                        if matches!(self.noi.esce(), Ok(Some((_, true)))) {
                            self.fermi.insert(n, serve);
                        }
                    }
                }
            }
            while self.fermi.len() > if self.svuotata && self.coda.is_empty() { 0 } else { self.fondo } {
                let (n, serve) = self.fermi.pop_first().unwrap();
                if serve { self.usciti.push_back(n) } else { self.noi.butta(n) }
            }
            if self.usciti.is_empty() && self.coda.is_empty() && core::mem::take(&mut self.svuotata) {
                return Ok(Some((usize::MAX, false)));
            }
            Ok(self.usciti.pop_front().map(|n| (n, true)))
        }
        fn immagine(&mut self, n: usize, m: (u32, u32)) -> Image {
            self.noi.immagine(n, m)
        }
        fn butta(&mut self, n: usize) {
            self.noi.butta(n);
        }
    }
    fn dritta(mut g: Image, giri: u8) -> Image {
        (0..giri).for_each(|_| g = ops::rotate90(&g));
        g
    }
    fn dado(s: &mut u32) -> usize {
        *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*s >> 8) as usize
    }

    /// Saltando avanti e indietro a caso si vede sempre lo stesso fotogramma che si vedrebbe andando in fila.
    #[test]
    fn il_fotogramma_giusto() {
        let mut provati = 0;
        for f in fs::read_dir(format!("{}/../../prisma/tests/data", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            let nome: String = f.unwrap().file_name().into_string().unwrap();
            if !["mp4", "mov", "mkv", "webm", "avi", "ts"].iter().any(|e| nome.ends_with(&format!(".{e}"))) {
                continue;
            }
            let b = dati(&nome);
            let (Ok(d), Ok(di)) = (container::demux(&b), Filmato::apri(Rc::new(b.clone()))) else { continue };
            let di = Rc::new(di);
            let Some(i) = &di.immagini else { continue };
            let m = (i.larga, i.alta);
            let mut pk: Vec<_> = d.packets.into_iter().filter(|p| p.track == i.traccia.id).collect();
            pk.sort_by_key(|p| p.dts);
            let Ok(mut dec) = Decoder::new(&i.traccia) else { continue };
            let mut veri: Vec<_> = pk.iter().map(|p| (p.pts, dec.decode(&p.data).ok().flatten())).collect();
            veri.sort_by_key(|x| x.0);
            let n = veri.len();
            // Noi; la scheda finta, che ne trattiene pochi o tanti, chiesta in fila o a salti; e una che non sa leggere niente.
            for (fondo, avanti) in [(None, 6), (Some(3), 6), (Some(12), 6), (Some(2), 0), (Some(INCAPACE), 6)] {
                let mut s = 7;
                di.schede.replace(fondo.map(|fondo| Rc::new(move |t: &Track, _| Some(Box::new(Finta::nuova(t, fondo)) as Box<dyn Scheda>)) as Schede));
                let mut p = Proiettore::nuovo(di.clone()).unwrap();
                p.avanti = avanti;
                for k in 0..30 {
                    let q = if k < 8 { k % n } else { dado(&mut s) % n };
                    // A volte più piccole, a volte si comincia a prepararne altri.
                    p.grandi(if k < 5 { (1, 1) } else { m });
                    p.guarda(q);
                    let mut passi = 0;
                    while p.verso(q) != Passo::Fatto {
                        passi += 1;
                        assert!(passi <= if fondo.is_some() { 60 * n + 600 } else { n }, "{nome}: non arriva");
                    }
                    (1..5).for_each(|k| _ = p.verso((q + k).min(n - 1)));
                    if let Some(v) = &veri[q].1 {
                        assert!(p.vicino(q) == Some(q) && p.immagine(q, m) == dritta(v.image(i.traccia.w, i.traccia.h), i.traccia.turns), "{nome}: fotogramma {q} {fondo:?}");
                        assert_eq!(i.numero(i.quando(q)), q, "{nome}");
                    }
                }
                assert!(!di.muto.get() || veri.iter().all(|v| v.1.is_none()), "{nome}");
            }
            provati += 1;
        }
        assert!(provati > 10, "{provati}");
    }

    /// Un tratto di suono preso da un punto qualunque è uguale a quello che si sente andando in fila.
    #[test]
    fn il_suono_giusto() {
        for nome in ["ct_h264_aac.mp4", "ct_mjpeg_pcm.mov", "ct_vp8_opus.webm"] {
            let b = dati(nome);
            let di = Rc::new(Filmato::apri(Rc::new(b.clone())).unwrap());
            let s = di.suono.as_ref().unwrap();
            let mut vero = Vec::new();
            let mut st = Stream::track(&mut container::demux(&b).unwrap()).unwrap();
            while let Some(x) = st.next_q31() {
                vero.extend(x.iter().map(|&v| v as f32 / 2_147_483_648.0));
            }
            let (mut l, mut v, mut k) = (Lettore::nuovo(di.clone()).unwrap(), Vec::new(), 3);
            assert!((s.lungo - (vero.len() / s.canali) as i64).abs() <= 1, "{nome}: {} {}", s.lungo, vero.len() / s.canali);
            for giro in 0..80 {
                let da = if giro < 20 { giro * 700 } else { dado(&mut k) as i64 % (s.lungo + 2000) - 1000 };
                l.leggi(da, 900, &mut v);
                assert_eq!(v.len(), 900 * s.canali);
                for (i, x) in v.iter().enumerate() {
                    let q = da * s.canali as i64 + i as i64;
                    let y = if q < 0 { 0.0 } else { vero.get(q as usize).copied().unwrap_or(0.0) };
                    // I decodificatori che si portano dietro qualcosa dal pacchetto prima ci mettono poco a tornare uguali.
                    assert!((x - y).abs() < 0.02, "{nome}: campione {q}, {x} invece di {y}");
                }
            }
        }
    }
}
