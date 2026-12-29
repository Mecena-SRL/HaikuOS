//! Esportare: il film com'era quando lo si è chiesto, un fotogramma dietro l'altro. Chi lo fa andare chiama [`Consegna::passo`]
//! dove non dà noia (nella pagina, un secondo lavoratore) e scrive ciò che esce man mano: in memoria non resta niente.
use crate::{
    mescola::{Mescola, HZ, PASSO},
    pellicola::{File, Filmato, Passo, Schede},
    sala::Sala,
    visore::{prepara, quadro},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use desk::text::Fonts;
use haiku_moviola::{
    film::{Film, Id, Pezzo, Ripresa, Serie, Traccia},
    tempo::{Cadenza, Tempo},
};
use haiku_scambio::{
    aaf_scrive::{self, Suono},
    cfb::{Dato, Nastro},
};
use prisma::{
    audio::{aac::enc::AacEncoder, wav},
    container::{mp4, mxf, Codec, Packet, Place, Track},
    timecode::Timecode,
    video::{
        dnx::{DnxEncoder, Profile},
        h264::enc::{Config, H264Encoder},
        Colors, Frame, Matrix,
    },
    Error, Image, Result,
};

/// Quanti kbit al secondo di suono in un MP4.
pub(crate) const AAC: u32 = 320;

/// Che cosa si scrive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Come {
    /// H.264 e AAC, a tanti kbit al secondo.
    Mp4(u32),
    /// DNxHR HQ e suono a 24 bit.
    Mov,
    Mxf,
    /// Il suono a 24 bit: di una traccia, o di tutte insieme (0).
    Wav(Id),
    /// Il montaggio del suono per chi mixa, coi suoni dentro.
    Aaf,
    /// Il montaggio per un altro programma: quale, in `FORMATI`.
    Scambio(u32),
}

/// Un file da scrivere.
#[derive(Clone, Debug, PartialEq)]
pub struct Ordine {
    pub nome: String,
    pub come: Come,
    pub misura: (u32, u32),
    pub da: Tempo,
    pub a: Tempo,
}

impl Ordine {
    fn riga(&self) -> String {
        let (c, n) = match self.come {
            Come::Mp4(k) => ("mp4", k),
            Come::Mov => ("mov", 0),
            Come::Mxf => ("mxf", 0),
            Come::Wav(t) => ("wav", t),
            Come::Aaf => ("aaf", 0),
            Come::Scambio(i) => ("scambio", i),
        };
        format!("={c} {n} {} {} {} {} {}\n", self.misura.0, self.misura.1, self.da, self.a, self.nome)
    }
    fn da_riga(s: &str) -> Option<Ordine> {
        let v: Vec<&str> = s.splitn(7, ' ').collect();
        let n = |i: usize| v.get(i)?.parse::<i64>().ok();
        let k = n(1)? as u32;
        let come = match v[0] {
            "mp4" => Come::Mp4(k),
            "mov" => Come::Mov,
            "mxf" => Come::Mxf,
            "wav" => Come::Wav(k),
            "aaf" => Come::Aaf,
            _ => Come::Scambio(k),
        };
        Some(Ordine { nome: (*v.get(6)?).into(), come, misura: (n(2)? as u32, n(3)? as u32), da: n(4)?, a: n(5)? })
    }
}

/// Tutto ciò che serve a esportare, in un testo solo: gli ordini, l'ora (`@0`, in secondi dal 1970), i file delle riprese usate
/// (i numeri che ha dato il guscio) e il film.
pub(crate) fn richiesta(film: &Film, sala: &Sala, ordini: &[Ordine], ora: u64) -> String {
    let mut s: String = ordini.iter().map(Ordine::riga).collect();
    s += &format!("@0 {ora}\n");
    let mut usate: Vec<Id> = film.tutti::<Pezzo>().filter_map(|(_, p)| film.get::<Ripresa>(p.fonte).map(|r| if r.madre != 0 { r.madre } else { p.fonte })).collect();
    usate.sort();
    usate.dedup();
    for r in usate {
        if let Some(f) = sala.filmato(r) {
            s += &format!("@{r} {}\n", f.chi());
        }
    }
    s + &film.testo()
}

/// Che cosa esce, in ordine.
#[derive(Clone, Debug, PartialEq)]
pub enum Esce {
    /// Comincia un file, che si chiama così.
    File(String),
    /// I byte seguenti.
    Pezzo(Vec<u8>),
    /// Ciò che va in cima al file: si sa solo quando è finito.
    Testa(Vec<u8>),
    /// Questo file ricomincia: ciò che ne era uscito non vale.
    Daccapo,
}

/// Chi comprime i fotogrammi: noi, o la scheda video se il guscio ce la dà.
pub trait Stampa {
    /// C'è posto per un altro fotogramma?
    fn posto(&self) -> bool {
        true
    }
    /// Il fotogramma `n`; `chiave`: deve stare da sé.
    fn dai(&mut self, n: u64, chiave: bool, f: &Frame);
    /// Non ne arrivano altri: escano tutti.
    fn fine(&mut self) {}
    /// Il prossimo che è pronto: il suo numero, se sta da sé, i suoi byte. Un errore: non ce la fa.
    fn esce(&mut self) -> Result<Option<(u64, bool, Vec<u8>)>>;
    /// Ciò che serve a chi decodifica (`avcC`): si sa dopo il primo fotogramma.
    fn dati(&self) -> Vec<u8>;
}
/// Dà una scheda che comprime in H.264 un filmato così, se c'è.
pub type Stampe = Rc<dyn Fn(&Config) -> Option<Box<dyn Stampa>>>;

struct Nostra(H264Encoder, VecDeque<Result<(u64, bool, Vec<u8>)>>);
impl Stampa for Nostra {
    fn dai(&mut self, n: u64, _: bool, f: &Frame) {
        self.1.push_back(self.0.encode(f).map(|(b, k)| (n, k, b)));
    }
    fn esce(&mut self) -> Result<Option<(u64, bool, Vec<u8>)>> {
        self.1.pop_front().transpose()
    }
    fn dati(&self) -> Vec<u8> {
        self.0.avcc()
    }
}
struct Avid(DnxEncoder, VecDeque<Result<(u64, bool, Vec<u8>)>>);
impl Stampa for Avid {
    fn dai(&mut self, n: u64, _: bool, f: &Frame) {
        self.1.push_back(self.0.encode(f).map(|b| (n, true, b)));
    }
    fn esce(&mut self) -> Result<Option<(u64, bool, Vec<u8>)>> {
        self.1.pop_front().transpose()
    }
    fn dati(&self) -> Vec<u8> {
        self.0.track(1).codec_private
    }
}

/// Il file che si sta scrivendo.
struct Lavoro {
    o: Ordine,
    /// Nessuno se è solo suono.
    stampa: Option<Box<dyn Stampa>>,
    fps: Cadenza,
    rate: (u32, u32),
    tc: Timecode,
    /// I fotogrammi in tutto, quelli dati a chi comprime, quelli usciti. Se è solo suono, in secondi.
    tot: u64,
    dati: u64,
    usciti: u64,
    img: Image,
    aac: Option<AacEncoder>,
    /// Il suono già mescolato, in campioni; quello che non riempie ancora un pacchetto; e i pacchetti che aspettano il loro fotogramma.
    campioni: u64,
    avanzo: Vec<i32>,
    suoni: VecDeque<Packet>,
    posti: Vec<Place>,
    /// Ciò che va in cima e in fondo, se si sa già dal primo fotogramma.
    capi: Option<(Vec<u8>, Vec<u8>)>,
    aaf: Option<Aaf>,
}
/// I suoni di un AAF, uno per canale di ogni pezzo, com'erano nella ripresa: volume, pan e dissolvenze li regola chi lo apre.
struct Aaf {
    suoni: Vec<Suono>,
    fatti: Vec<Dato>,
    nastro: Nastro,
    /// Il film con una sequenza in più, che ha solo il suono che si sta scrivendo.
    film: Film,
    serie: Id,
    pezzo: Id,
}

impl Lavoro {
    /// Le immagini e il suono, per chi scrive il file.
    fn tracce(&self, stampa: &dyn Stampa) -> [Track; 2] {
        let codec = if let Come::Mp4(_) = self.o.come { Codec::H264 } else { Codec::Dnx };
        let v = Track { id: 1, codec, video: true, w: self.o.misura.0, h: self.o.misura.1, timescale: self.rate.0, codec_private: stampa.dati(), ..Default::default() };
        let pcm = Track { id: 2, codec: Codec::Pcm, rate: HZ, channels: 2, bits: 24, timescale: HZ, ..Default::default() };
        [v, self.aac.as_ref().map_or(pcm, AacEncoder::track)]
    }
}

pub struct Consegna {
    film: Film,
    serie: Id,
    sala: Sala,
    fonts: Fonts,
    mescola: Mescola,
    stampe: Option<Stampe>,
    ordini: VecDeque<Ordine>,
    /// Quanti ordini erano, per dire a che punto è.
    tutti: usize,
    lavoro: Option<Lavoro>,
    ora: u64,
    pub esce: Vec<Esce>,
}

fn q31(x: f32) -> i32 {
    (x * 2_147_483_648.0) as i32
}

/// Un secondo di filmato, o un file di suono intero: abbastanza spesso per chi salta da un punto all'altro.
const HZ64: u64 = HZ as u64;

impl Consegna {
    /// Da ciò che ha scritto [`richiesta`]; `file` riapre un file dal numero che gli aveva dato il guscio.
    pub fn nuova(richiesta: &str, schede: Option<Schede>, stampe: Option<Stampe>, file: &mut dyn FnMut(u32) -> Option<Rc<dyn File>>) -> Consegna {
        let mut sala = Sala::default();
        sala.schede = schede;
        let (mut ordini, mut testo, mut ora) = (VecDeque::new(), String::new(), 0);
        for r in richiesta.split_inclusive('\n') {
            match r.as_bytes().first() {
                Some(b'=') => ordini.extend(Ordine::da_riga(r[1..].trim_end_matches('\n'))),
                Some(b'@') => {
                    let mut v = r[1..].split_whitespace().filter_map(|x| x.parse::<u32>().ok());
                    match (v.next(), v.next()) {
                        (Some(0), Some(n)) => ora = n.into(),
                        (Some(id), Some(n)) => {
                            if let Some(f) = file(n).and_then(|f| Filmato::apri(f).ok()) {
                                sala.apri(id, Rc::new(f));
                            }
                        }
                        _ => {}
                    }
                }
                _ => testo += r,
            }
        }
        let film = Film::da_testo(&testo);
        Consegna { serie: film.titolo().serie, film, sala, fonts: Fonts::banco(), mescola: Mescola::default(), stampe, tutti: ordini.len(), ordini, lavoro: None, ora, esce: vec![] }
    }

    /// Quanto è fatto, da 0 a 1.
    pub fn fatto(&self) -> f32 {
        let (n, qui) = (self.ordini.len() + self.lavoro.is_some() as usize, self.lavoro.as_ref().map_or(0.0, |l| l.usciti as f32 / l.tot.max(1) as f32));
        (self.tutti - n) as f32 / self.tutti.max(1) as f32 + qui / self.tutti.max(1) as f32
    }

    /// Va avanti finché `fine` non dice basta. `Aspetta`: tocca alla scheda video, o a chi comprime.
    pub fn passo(&mut self, fine: &dyn Fn() -> bool) -> Result<Passo> {
        loop {
            let p = match self.lavoro.take() {
                Some(mut l) => match self.avanti(&mut l, fine) {
                    // La scheda non ce la fa: si ricomincia con chi comprime da noi.
                    Err(_) if self.stampe.is_some() && matches!(l.o.come, Come::Mp4(_)) => {
                        self.stampe = None;
                        self.esce.push(Esce::Daccapo);
                        self.lavoro = Some(self.comincia(l.o)?);
                        Passo::Ancora
                    }
                    Err(e) => return Err(e),
                    Ok(Passo::Fatto) => Passo::Ancora,
                    Ok(p) => {
                        self.lavoro = Some(l);
                        p
                    }
                },
                None => {
                    let Some(o) = self.ordini.pop_front() else { return Ok(Passo::Fatto) };
                    self.esce.push(Esce::File(o.nome.clone()));
                    if let Come::Scambio(i) = o.come {
                        let f = crate::sopra::FORMATI.get(i as usize).ok_or(Error::Unsupported)?.0;
                        self.esce.push(Esce::Pezzo(haiku_scambio::scrivi(&self.film, self.serie, f, self.ora).ok_or(Error::Unsupported)?.0));
                    } else {
                        self.lavoro = Some(self.comincia(o)?);
                    }
                    Passo::Ancora
                }
            };
            if p != Passo::Ancora || fine() {
                return Ok(p);
            }
        }
    }

    fn comincia(&mut self, o: Ordine) -> Result<Lavoro> {
        let s = self.film.get::<Serie>(self.serie).cloned().ok_or(Error::Corrupt)?;
        let (fps, (w, h)) = (s.fps, o.misura);
        let campioni = ((o.a - o.da) / PASSO) as u64;
        let rate = (fps.n, fps.d);
        let tc = Timecode { frame: fps.a(s.tc + o.da).max(0) as u32, rate, drop: s.df && fps.salta() };
        let mut l = Lavoro { stampa: None, fps, rate, tc, tot: campioni.div_ceil(HZ64), dati: 0, usciti: 0, img: Image::new(1, 1), aac: None, campioni: 0, avanzo: vec![], suoni: VecDeque::new(), posti: vec![], capi: None, aaf: None, o };
        if let Come::Wav(_) = l.o.come {
            return Ok(l);
        }
        if l.o.come == Come::Aaf {
            let suoni = aaf_scrive::suoni(&self.film, self.serie, (l.o.da, l.o.a));
            l.tot = suoni.iter().map(|s| s.campioni.div_ceil(HZ64)).sum();
            let mut film = self.film.clone();
            let serie = film.metti(Serie::default());
            let traccia = film.metti(Traccia { serie, specie: "a".into(), ..Default::default() });
            let pezzo = film.metti(Pezzo { traccia, ..Default::default() });
            l.aaf = Some(Aaf { suoni, fatti: vec![], nastro: Nastro::default(), film, serie, pezzo });
            return Ok(l);
        }
        // Un quadro d'un'altra forma: le immagini lo riempiono, invece di lasciare le bande nere.
        if (w * s.alta).abs_diff(h * s.larga) * 50 > h * s.larga {
            let miei: Vec<Id> = self.film.tutti::<Pezzo>().filter(|(_, p)| p.fonte != 0 && p.adatta == 0).map(|x| x.0).collect();
            miei.into_iter().for_each(|i| self.film.cambia::<Pezzo>(i).unwrap().adatta = 1);
            let s = self.film.cambia::<Serie>(self.serie).unwrap();
            (s.larga, s.alta) = (w, h);
        }
        l.tot = ((fps.a(l.o.a - 1) + 1 - fps.a(l.o.da)).max(1)) as u64;
        l.img = Image::new(w, h);
        l.stampa = Some(match l.o.come {
            Come::Mp4(kbps) => {
                l.aac = Some(AacEncoder::new(HZ, 2, AAC)?);
                let c = Config { kbps, ..Config::new(w, h, (fps.n, fps.d)) };
                match self.stampe.as_ref().and_then(|f| f(&c)) {
                    Some(s) => s,
                    None => {
                        self.stampe = None;
                        Box::new(Nostra(H264Encoder::new(c)?, VecDeque::new()))
                    }
                }
            }
            _ => Box::new(Avid(DnxEncoder::new(w, h, Profile::Hq)?, VecDeque::new())),
        });
        Ok(l)
    }

    /// Il suono dai campioni già fatti fino a `a`, in Q31.
    fn suono(&mut self, l: &mut Lavoro, a: u64) -> Vec<i32> {
        let mut v = vec![0.0; (a - l.campioni) as usize * 2];
        let (film, sala) = (&self.film, &mut self.sala);
        let solo = if let Come::Wav(t) = l.o.come { t } else { 0 };
        self.mescola.somma(film, self.serie, solo, l.o.da + l.campioni as i64 * PASSO, PASSO, &mut v, &mut |r, p, q, v| sala.suono_di(film, r, p, q, v), &mut |_, _| {});
        l.campioni = a;
        v.into_iter().map(q31).collect()
    }

    /// Un secondo di un suono dell'AAF, o la fine del file.
    fn dentro(&mut self, l: &mut Lavoro, x: &mut Aaf) -> Passo {
        let Some(s) = x.suoni.get(x.fatti.len()) else {
            let (testa, _) = aaf_scrive::chiudi(&self.film, self.serie, (l.o.da, l.o.a), self.ora, &mut x.nastro, Some(core::mem::take(&mut x.fatti)));
            self.esce.extend([Esce::Pezzo(core::mem::take(&mut x.nastro.esce)), Esce::Testa(testa)]);
            return Passo::Fatto;
        };
        let p = self.film.get::<Pezzo>(s.pezzo).cloned().unwrap_or_default();
        // Una sequenza ha due canali, e il pezzo non li sceglie.
        let lato = if self.film.get::<Ripresa>(p.fonte).is_some() { 0 } else { s.canale as usize - 1 };
        if l.campioni == 0 {
            x.nastro.dai(&s.testa());
            let q = x.film.cambia::<Pezzo>(x.pezzo).unwrap();
            let (da, lungo) = (p.dentro(s.da), s.campioni as Tempo * PASSO);
            *q = Pezzo { traccia: q.traccia, a: 0, da, lungo, canali: format!("{}", s.canale), valori: Default::default(), entra: 0, esce: 0, ..p };
        }
        let n = (s.campioni - l.campioni).min(HZ64);
        let mut v = vec![0.0; n as usize * 2];
        let (film, sala) = (&x.film, &mut self.sala);
        self.mescola.somma(film, x.serie, 0, l.campioni as i64 * PASSO, PASSO, &mut v, &mut |r, p, q, v| sala.suono_di(film, r, p, q, v), &mut |_, _| {});
        x.nastro.dai(&wav::bytes24(&v.into_iter().skip(lato).step_by(2).map(q31).collect::<Vec<_>>()));
        l.campioni += n;
        if l.campioni == s.campioni {
            x.fatti.push(x.nastro.finisci());
            l.campioni = 0;
        }
        self.esce.push(Esce::Pezzo(core::mem::take(&mut x.nastro.esce)));
        l.usciti += 1;
        Passo::Ancora
    }

    fn avanti(&mut self, l: &mut Lavoro, fine: &dyn Fn() -> bool) -> Result<Passo> {
        if let Some(mut x) = l.aaf.take() {
            let p = self.dentro(l, &mut x);
            l.aaf = Some(x);
            return Ok(p);
        }
        let Some(mut stampa) = l.stampa.take() else {
            // Solo suono: un secondo per volta.
            let tutti = ((l.o.a - l.o.da) / PASSO) as u64;
            if l.usciti == l.tot {
                self.esce.push(Esce::Testa(wav::broadcast_head(HZ, 2, tutti, Some(l.tc))?));
                return Ok(Passo::Fatto);
            }
            let v = self.suono(l, (l.campioni + HZ64).min(tutti));
            self.esce.push(Esce::Pezzo(wav::bytes24(&v)));
            l.usciti += 1;
            return Ok(Passo::Ancora);
        };
        let r = self.fotogramma(l, &mut *stampa, fine);
        l.stampa = Some(stampa);
        r
    }

    fn fotogramma(&mut self, l: &mut Lavoro, stampa: &mut dyn Stampa, fine: &dyn Fn() -> bool) -> Result<Passo> {
        let rate = l.rate;
        // Ciò che è già compresso esce subito, col suono che gli sta davanti.
        while let Some((n, key, data)) = stampa.esce()? {
            // Fuori ordine non sapremmo dire quando va decodificato.
            if n != l.usciti {
                return Err(Error::Unsupported);
            }
            l.usciti += 1;
            let pts = (n * rate.1 as u64) as i64;
            if l.o.come == Come::Mxf {
                if l.capi.is_none() {
                    let id = (0..4).fold([0; 16], |mut b, i| {
                        // Un numero suo per ogni file: dal film, dal nome e dal primo fotogramma.
                        let h = [l.o.nome.as_bytes(), &data[..], &l.o.da.to_le_bytes(), &[i]].concat().iter().fold(0x811c_9dc5u32, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193));
                        b[i as usize * 4..][..4].copy_from_slice(&h.to_be_bytes());
                        b
                    });
                    let [v, a] = l.tracce(stampa);
                    l.capi = Some(mxf::ends(&v, Some(&a), &data, l.tot, rate, l.tc, id)?);
                }
                let s = l.suoni.pop_front().ok_or(Error::Corrupt)?;
                self.esce.push(Esce::Pezzo(mxf::frame(&data, Some(&s.data))));
                continue;
            }
            // Prima i suoni che cominciano prima di lui.
            while l.suoni.front().is_some_and(|s| s.dts as i128 * (rate.0 as i128) < pts as i128 * HZ as i128) {
                self.scrivi_suono(l);
            }
            l.posti.push(Place { track: 1, pts, dts: pts, key, off: 0, len: data.len() });
            self.esce.push(Esce::Pezzo(data));
        }
        if l.usciti == l.tot {
            return self.chiudi(l, stampa);
        }
        if l.dati == l.tot || !stampa.posto() {
            return Ok(Passo::Aspetta);
        }
        let n = l.dati;
        let t = l.fps.da(l.fps.a(l.o.da) + n as i64);
        let (w, h) = l.o.misura;
        self.sala.comincia();
        let tutto = quadro(&self.film, &mut self.sala, &mut self.fonts, self.serie, 0, t, &mut l.img.px, (w as i32, h as i32), 0);
        prepara(&self.film, &mut self.sala, self.serie, t, 1, h as i32);
        if !tutto {
            let arrivati = self.sala.raggiungi(fine);
            return Ok(if arrivati || fine() { Passo::Ancora } else { Passo::Aspetta });
        }
        let gop = (2 * rate.0 / rate.1.max(1)).max(1) as u64;
        stampa.dai(n, n % gop == 0, &Frame::from_image(&l.img, Colors { matrix: Matrix::Bt709, full: false }));
        l.dati += 1;
        let ultimo = l.dati == l.tot;
        if ultimo {
            stampa.fine();
        }
        let v = self.suono(l, mxf::samples(l.dati, HZ, rate));
        if let Some(aac) = &mut l.aac {
            l.avanzo.extend(v);
            while l.avanzo.len() >= 2048 || ultimo && !l.avanzo.is_empty() {
                let resto = l.avanzo.split_off(l.avanzo.len().min(2048));
                l.suoni.push_back(aac.encode(&core::mem::replace(&mut l.avanzo, resto)));
            }
            if ultimo {
                l.suoni.extend(aac.finish(l.campioni as usize));
            }
        } else {
            let da = mxf::samples(n, HZ, rate) as i64;
            l.suoni.push_back(Packet { track: 2, pts: da, dts: da, key: true, data: wav::bytes24(&v) });
        }
        // Mentre chi comprime lavora, si va avanti a leggere.
        self.sala.raggiungi(fine);
        Ok(Passo::Ancora)
    }

    fn scrivi_suono(&mut self, l: &mut Lavoro) {
        if let Some(s) = l.suoni.pop_front() {
            l.posti.push(Place { track: 2, pts: s.pts, dts: s.dts, key: true, off: 0, len: s.data.len() });
            self.esce.push(Esce::Pezzo(s.data));
        }
    }

    fn chiudi(&mut self, l: &mut Lavoro, stampa: &dyn Stampa) -> Result<Passo> {
        while !l.suoni.is_empty() {
            self.scrivi_suono(l);
        }
        let testa = match l.capi.take() {
            Some((testa, coda)) => {
                self.esce.push(Esce::Pezzo(coda));
                testa
            }
            None => mp4::head(&l.tracce(stampa), &l.posti, &Default::default(), (l.o.come == Come::Mov).then_some(Some(l.tc)))?,
        };
        self.esce.push(Esce::Testa(testa));
        Ok(Passo::Fatto)
    }
}
