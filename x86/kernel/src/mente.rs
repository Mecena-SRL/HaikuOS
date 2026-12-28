//! I modelli linguistici (docs/modelli-linguistici.md): scarico, disco, memoria unificata, processori e
//! schede per `haiku_llm`, un pezzetto a ogni giro della scrivania.
//!
//! Solo dal ciclo principale, come `gpus.rs` e `fusione.rs`.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{boxed::Box, format, vec};
use core::sync::atomic::{AtomicU32, Ordering};

use haiku_desk::modelli::{Battuta, Fai, File, Motore, Stato};
use haiku_fusion::share::{Launch, Prog, Tile};
use haiku_gpu::Program;
use haiku_llm::gguf::{self, Src};
use haiku_llm::mat::Form;
use haiku_llm::model::{Load, FORMS};
use haiku_llm::talk::{Event, Talk};
use haiku_llm::tok::Tok;
use haiku_llm::{gpu, Error, Host, Job, PAGE};
use haiku_unimem as um;
use haiku_updfetch::pezzi::{self, Grab, Step};
use web::http::Connector;

use crate::kfs::modelli as disco;
use crate::{fusione, gpus, smp, timer, unimem};

/// Parole che un discorso può ricordare, se la memoria basta.
const PAROLE: usize = 4096;
/// Quanto si lavora prima di tornare alla scrivania, in µs: resta il tempo di disegnare.
const GIRO_US: u64 = 11_000;
/// La rete non deve far aspettare nessuno: quel che c'è, e via.
const RETE_US: u64 = 4_000;
/// Byte che restano sempre liberi sul disco.
const LIBERI: u64 = 1 << 30;
const INTRO: &str = "Sei l'assistente di HaikuOS. Rispondi in modo breve e chiaro, nella lingua di chi scrive.";
/// Un file che si sta scaricando.
const PARTE: &str = ".parte";

// ---- il sistema visto dal motore ----

struct Casa {
    progs: Option<[Prog; 2]>,
    /// Pagine di ogni memoria data.
    dati: Vec<(usize, u32)>,
}

impl Host for Casa {
    fn alloc(&mut self, name: &str, bytes: usize) -> Option<*mut u8> {
        let pages = bytes.div_ceil(PAGE);
        let p = unimem::alloc(um::key("modello", name), pages)?;
        self.dati.push((p as usize, pages as u32));
        Some(p)
    }
    fn free(&mut self, p: *mut u8) {
        let Some(i) = self.dati.iter().position(|d| d.0 == p as usize) else { return };
        let (_, pages) = self.dati.swap_remove(i);
        // Le copie nelle schede se ne vanno con la memoria.
        fusione::release(Tile { at: unimem::page(p), pages });
        unimem::free(p);
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        smp::each(n, f);
    }
    fn avx2(&self) -> bool {
        haiku_gpu::jit::Level::here() >= haiku_gpu::jit::Level::Avx2
    }
    fn now_us(&self) -> u64 {
        timer::now_us()
    }
    fn gpu(&mut self, jobs: &[Job]) -> bool {
        let Some(progs) = &self.progs else { return false };
        let tile = |(at, pages): (usize, usize)| Tile { at: unimem::page(at as *mut u8), pages: pages as u32 };
        let tiles: Vec<[Tile; 3]> = jobs.iter().map(|j| [tile(j.mat), tile(j.x), tile(j.out)]).collect();
        let runs: Vec<Launch> = jobs.iter().zip(&tiles).map(|(j, t)| Launch { prog: &progs[(j.form == Form::Q8) as usize], params: &j.params, tiles: t, first: 0, threads: j.threads }).collect();
        match fusione::run_all(tiles[0][1], &runs) {
            Ok(()) => true,
            Err(e) => {
                crate::kprintln!(&format!("[avviso] modello: la scheda non risponde ({e:?}), continua il processore"));
                false
            }
        }
    }
}

/// Un modello sul disco.
struct Disco(disco::Ino, u64);

impl Src for Disco {
    fn len(&self) -> u64 {
        self.1
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        disco::read(self.0, at, out)
    }
}

// ---- stato ----

struct Scarico {
    grab: Grab,
    file: String,
    ino: disco::Ino,
    /// Byte già sul disco da rileggere per l'impronta.
    rifai: (u64, u64),
}

struct Carico {
    load: Load,
    head: gguf::File,
    tok: Tok,
    disk: Disco,
    file: String,
}

#[derive(Default)]
struct Mente {
    st: Stato,
    scarico: Option<Scarico>,
    carico: Option<Carico>,
    talk: Option<Talk>,
    detto: Vec<Battuta>,
    casa: Option<Casa>,
    /// Quando è cominciata la risposta, dopo la lettura.
    t0: u64,
}

static GIRO: AtomicU32 = AtomicU32::new(1);

fn m() -> &'static mut Mente {
    static mut MENTE: Option<Mente> = None;
    // SAFETY: solo dal ciclo principale, sul core di avvio; nessuno tiene il riferimento tra due chiamate.
    unsafe { (*core::ptr::addr_of_mut!(MENTE)).get_or_insert_with(Mente::default) }
}

struct Servizio;
static SERVIZIO: &dyn Motore = &Servizio;

/// All'avvio della scrivania.
pub fn start() {
    haiku_desk::modelli::set_motore(&SERVIZIO);
    m().elenco();
}

impl Motore for Servizio {
    fn giro(&self) -> u32 {
        GIRO.load(Ordering::Relaxed)
    }
    fn stato(&self) -> Stato {
        m().st.clone()
    }
    fn battute(&self) -> &[Battuta] {
        &m().detto
    }
    fn fai(&self, f: Fai) {
        let m = m();
        m.st.errore = None;
        let r = match f {
            Fai::Scarica(u, n, v) => m.scarica(u, n, v),
            Fai::Ferma => {
                m.scarico = None;
                m.st.scarica = None;
                m.elenco();
                Ok(())
            }
            Fai::Togli(n) => m.togli(n),
            Fai::Apri(n) => m.apri(n),
            Fai::Chiudi => {
                m.chiudi();
                Ok(())
            }
            Fai::Chiedi(t) => m.chiedi(t),
            Fai::Basta => {
                m.talk.iter_mut().for_each(Talk::stop);
                m.st.parla = false;
                Ok(())
            }
            Fai::Nuovo => {
                m.talk.iter_mut().for_each(|t| t.reset(INTRO));
                m.detto.clear();
                (m.st.parla, m.st.ritmo) = (false, 0);
                Ok(())
            }
        };
        m.st.errore = r.err().or(m.st.errore.take());
        nuovo();
    }
}

fn nuovo() {
    GIRO.fetch_add(1, Ordering::Relaxed);
}

fn dice(e: Error) -> String {
    match e {
        Error::NotModel => "Questo file non è un modello GGUF".into(),
        Error::Broken => "Il file del modello è rovinato: toglilo e scaricalo di nuovo".into(),
        Error::Unsupported(s) => format!("Questo modello non va ancora bene per HaikuOS: {s}"),
        Error::NoSpace => "Non c'è abbastanza memoria per questo modello".into(),
        Error::Full => "Domanda troppo lunga per questo modello".into(),
    }
}

fn rete(e: pezzi::Error) -> String {
    match e {
        pezzi::Error::Url => "Indirizzo non valido".into(),
        pezzi::Error::Http(e) => format!("Scarico interrotto: {e:?}. Ciò che c'è resta: puoi riprendere"),
        pezzi::Error::Status(404) => "Il sito non ha più questo file".into(),
        pezzi::Error::Status(s) => format!("Il sito ha risposto {s}"),
        pezzi::Error::NoRange => "Questo sito non permette di scaricare a pezzi un file così grande".into(),
        pezzi::Error::Size(_) => "Il file pubblicato è cambiato: toglilo e scaricalo di nuovo".into(),
        pezzi::Error::Digest => "Il file arrivato non è quello giusto: l'ho buttato".into(),
    }
}

impl Mente {
    fn elenco(&mut self) {
        self.st.file = disco::list()
            .into_iter()
            .map(|(n, byte)| match n.strip_suffix(PARTE) {
                Some(n) => File { nome: n.into(), byte, intero: false },
                None => File { nome: n, byte, intero: true },
            })
            .filter(|f| f.nome.ends_with(".gguf") || f.nome.ends_with(".GGUF"))
            .collect();
        self.st.liberi = disco::free();
        nuovo();
    }

    fn scarica(&mut self, url: &str, file: &str, voce: Option<(u64, [u8; 32])>) -> Result<(), String> {
        if self.scarico.is_some() {
            return Err("Un modello alla volta: aspetta che finisca quello di adesso".into());
        }
        let (tutti, sha) = voce.map_or((0, None), |v| (v.0, Some(v.1)));
        let grab = Grab::new(url, tutti, sha).map_err(rete)?;
        let (ino, fatti) = disco::open(&format!("{file}{PARTE}"), true).ok_or("Il disco non risponde")?;
        if tutti.saturating_sub(fatti) + LIBERI > disco::free() {
            return Err("Non c'è abbastanza posto sul disco".into());
        }
        self.st.scarica = Some((file.into(), 0, tutti));
        self.scarico = Some(Scarico { grab, file: file.into(), ino, rifai: (0, fatti) });
        Ok(())
    }

    fn togli(&mut self, file: &str) -> Result<(), String> {
        if self.st.aperto.as_deref() == Some(file) || self.carico.as_ref().is_some_and(|c| c.file == file) {
            self.chiudi();
        }
        if self.scarico.as_ref().is_some_and(|s| s.file == file) {
            (self.scarico, self.st.scarica) = (None, None);
        }
        // Dell'uno o dell'altro ce n'è uno solo.
        let ok = disco::unlink(file) | disco::unlink(&format!("{file}{PARTE}"));
        self.elenco();
        if ok { Ok(()) } else { Err("Il file non si è potuto togliere".into()) }
    }

    fn apri(&mut self, file: &str) -> Result<(), String> {
        self.chiudi();
        let (ino, len) = disco::open(file, false).ok_or("Il disco non trova più questo file")?;
        let mut disk = Disco(ino, len);
        let t0 = timer::now_us();
        let mut head = gguf::File::open(&mut disk).map_err(dice)?;
        let tok = Tok::new(&mut head).map_err(dice)?;
        let casa = self.casa.get_or_insert_with(|| Casa { progs: programmi(), dati: Vec::new() });
        let load = Load::new(&head, &mut disk, casa, file, PAROLE).map_err(dice)?;
        crate::kprintln!(&format!("[modello] {file}: {} parole nel vocabolario, aperto in {} ms", tok.len(), (timer::now_us() - t0) / 1000));
        self.st.carica = Some((file.into(), 0, load.progress().1));
        self.carico = Some(Carico { load, head, tok, disk, file: file.into() });
        Ok(())
    }

    /// Rende tutta la memoria.
    fn chiudi(&mut self) {
        if let Some(casa) = &mut self.casa {
            self.carico.take().into_iter().for_each(|c| c.load.close(casa));
            self.talk.take().into_iter().for_each(|t| t.close(casa));
        }
        self.detto.clear();
        let st = &mut self.st;
        (st.aperto, st.carica, st.parla, st.ritmo, st.scheda) = (None, None, false, 0, false);
    }

    fn chiedi(&mut self, testo: &str) -> Result<(), String> {
        let Some(t) = &mut self.talk else { return Ok(()) };
        t.ask(testo).map_err(dice)?;
        self.detto.push(Battuta { mia: true, testo: testo.into() });
        self.detto.push(Battuta { mia: false, testo: String::new() });
        (self.st.parla, self.st.scritte, self.st.legge, self.t0) = (true, 0, t.counts().1, 0);
        Ok(())
    }

    fn passo_rete(&mut self, net: &mut dyn Connector) {
        let Some(s) = &mut self.scarico else { return };
        let end = timer::now_us() + RETE_US;
        while timer::now_us() < end {
            if s.rifai.0 < s.rifai.1 {
                let mut b = vec![0; (s.rifai.1 - s.rifai.0).min(1 << 20) as usize];
                if !disco::read(s.ino, s.rifai.0, &mut b) {
                    self.fine(Err("Il disco non legge ciò che era già arrivato".into()));
                    return;
                }
                s.grab.had(&b);
                s.rifai.0 += b.len() as u64;
                continue;
            }
            match s.grab.step(net) {
                Ok(Step::Wait) => {
                    if !s.grab.ready() {
                        return;
                    }
                }
                Ok(Step::Data(d)) => {
                    let (a, b) = s.grab.progress();
                    if b - a + LIBERI / 2 > disco::free() {
                        self.fine(Err("Non c'è abbastanza posto sul disco".into()));
                        return;
                    }
                    if !disco::write(s.ino, a - d.len() as u64, &d) {
                        self.fine(Err("Il disco non scrive: ciò che c'è resta".into()));
                        return;
                    }
                    self.st.scarica = Some((s.file.clone(), a, b));
                    nuovo();
                    return;
                }
                Ok(Step::Done) => {
                    let ok = disco::rename(&format!("{}{PARTE}", s.file), &s.file);
                    let line = format!("[modello] {} scaricato e verificato", s.file);
                    self.fine(if ok { Ok(()) } else { Err("Il disco non ha chiuso il file".into()) });
                    crate::kprintln!(&format!("{line}"));
                    return;
                }
                Err(e) => {
                    if e == pezzi::Error::Digest {
                        disco::unlink(&format!("{}{PARTE}", s.file));
                    }
                    self.fine(Err(rete(e)));
                    return;
                }
            }
        }
    }

    fn fine(&mut self, r: Result<(), String>) {
        (self.scarico, self.st.scarica) = (None, None);
        self.st.errore = r.err();
        self.elenco();
    }

    /// Una fascia di pesi, o un livello del modello.
    fn passo(&mut self) {
        let Some(casa) = &mut self.casa else { return };
        if let Some(c) = &mut self.carico {
            match c.load.step(&mut c.disk, casa) {
                Ok(false) => {
                    let (a, b) = c.load.progress();
                    self.st.carica = Some((c.file.clone(), a, b));
                }
                Ok(true) => {
                    let Some(c) = self.carico.take() else { return };
                    self.st.carica = None;
                    match c.load.finish() {
                        Ok(model) => {
                            crate::kprintln!(&format!("[modello] {} in memoria: {} MB, {} parole di discorso", c.file, model.bytes() >> 20, model.ctx));
                            let mut t = Talk::new(&c.head, c.tok, model, crate::rng::u64());
                            t.reset(INTRO);
                            self.talk = Some(t);
                            self.st.aperto = Some(c.file);
                        }
                        Err(e) => self.st.errore = Some(dice(e)),
                    }
                }
                Err(e) => {
                    self.chiudi();
                    self.st.errore = Some(dice(e));
                }
            }
            nuovo();
            return;
        }
        let (Some(t), true) = (&mut self.talk, self.st.parla) else { return };
        let ev = t.step(casa);
        let (scritte, legge) = t.counts();
        if (scritte, legge) != (self.st.scritte, self.st.legge) {
            // Si misura solo la scrittura: la prima parola aspetta la domanda.
            let now = timer::now_us();
            if scritte == 1 && self.st.scritte == 0 {
                self.t0 = now;
            } else if scritte > 1 {
                self.st.ritmo = ((scritte as u64 - 1) * 10_000_000 / (now - self.t0).max(1)) as u32;
            }
            (self.st.scritte, self.st.legge) = (scritte, legge);
            nuovo();
        }
        match ev {
            Event::Busy => {}
            Event::Text(s) => self.detto.iter_mut().last().into_iter().for_each(|b| b.testo += &s),
            Event::End => {
                self.st.parla = false;
                let pace = t.model().pace();
                self.st.scheda = pace.iter().any(|p| p.3);
                let who = if self.st.scheda { "processore e schede" } else { "processore" };
                crate::kprintln!(&format!("[modello] risposta di {scritte} parole, {},{} al secondo, {who}", self.st.ritmo / 10, self.st.ritmo % 10));
                nuovo();
            }
        }
    }

    fn da_fare(&self) -> bool {
        self.carico.is_some() || self.st.parla
    }
}

/// I programmi per le schede, se ce n'è una vera: il processore fa da sé, e meglio.
fn programmi() -> Option<[Prog; 2]> {
    if !gpus::real() {
        return None;
    }
    let mut v = FORMS.iter().map_while(|&f| {
        let mut p = Box::new(Program::<{ gpu::OPS }>::new());
        gpu::program(f, &mut p);
        fusione::program(p.code().ok()?).ok()
    });
    Some([v.next()?, v.next()?])
}

/// Un pezzo di lavoro, a ogni giro della scrivania. Vero se ce n'è ancora, e subito.
pub fn tick() -> bool {
    #[cfg(feature = "prova-llm")]
    prova();
    let m = m();
    if m.scarico.is_some() {
        m.passo_rete(&mut crate::netio::files(haiku_desk::vie::ASSISTENTE));
    }
    let end = timer::now_us() + GIRO_US;
    while m.da_fare() {
        m.passo();
        if timer::now_us() >= end {
            break;
        }
    }
    m.da_fare() || m.scarico.as_ref().is_some_and(|s| s.rifai.0 < s.rifai.1)
}

/// È entrata un'altra persona: ciò che si è detto era di quella di prima.
pub fn altra_persona() {
    let m = m();
    m.chiudi();
    m.elenco();
}

/// Prima della sospensione: ciò che gira adesso si ferma da solo al prossimo giro; qui si chiude la rete.
pub fn sleep() {
    let m = m();
    if let Some(s) = m.scarico.take() {
        m.st.scarica = None;
        m.st.errore = Some(format!("Scarico di {} fermo: riprendi quando vuoi", s.file));
        m.elenco();
    }
}

// ---- prova ----

/// Il modellino di prova (tools/llm-prova.py) sulla memoria e sui processori veri: le stesse parole di
/// llama.cpp. Con una scheda vera, anche lì.
#[cfg(feature = "prova-llm")]
pub fn selftest() {
    const DATI: &[u8] = include_bytes!("../../../llm/tests/prova.gguf");
    const GIUSTE: &str = include_str!("../../../llm/tests/prova.txt");
    let mut casa = Casa { progs: programmi(), dati: Vec::new() };
    let free = unimem::capacity();
    let t0 = timer::now_us();
    let mut go = || -> Result<(String, usize, bool), Error> {
        let mut src = DATI;
        let mut head = gguf::File::open(&mut src)?;
        let tok = Tok::new(&mut head)?;
        let mut l = Load::new(&head, &mut src, &mut casa, "prova", 256)?;
        while !l.step(&mut src, &casa)? {}
        let mut t = Talk::new(&head, tok, l.finish()?, 1);
        t.sample = haiku_llm::sample::Sample::sure();
        t.reset("");
        t.ask("Il file system")?;
        let mut out = String::new();
        while t.counts().0 < 32 {
            match t.step(&mut casa) {
                Event::Text(s) => out += &s,
                Event::Busy => {}
                Event::End => break,
            }
        }
        for (n, cpu, gpu, on) in t.model().pace() {
            crate::kprintln!(&format!("     {n}: processore {cpu:.0} us, scheda {gpu:.0} us{}", if on { ", la fa la scheda" } else { "" }));
        }
        let (n, used) = (t.counts().0, casa.progs.is_some() && !t.model().pace().is_empty());
        t.close(&mut casa);
        Ok((out, n, used))
    };
    let r = go();
    let ms = (timer::now_us() - t0) / 1000;
    match r {
        Ok((s, n, used)) if GIUSTE == s && n == 32 && unimem::capacity() == free => {
            crate::kprintln!(&format!("[ok] modello di prova: {n} parole giuste in {ms} ms{}", if used { ", anche dalla scheda" } else { "" }))
        }
        r => crate::kprintln!(&format!("[ERRORE] modello di prova: {r:?}, memoria {} di {free}", unimem::capacity())),
    }
}

/// Il giro intero, come lo farebbe una persona: lo scarico dall'host, il modello aperto dal disco, la
/// risposta mentre la scrivania disegna.
#[cfg(feature = "prova-llm")]
fn prova() {
    static PASSO: AtomicU32 = AtomicU32::new(0);
    const FILE: &str = "prova.gguf";
    let (s, st) = (&Servizio, m().st.clone());
    let next = match PASSO.load(Ordering::Relaxed) {
        0 if disco::free() == 0 || timer::now_us() < 5_000_000 => return,
        0 => {
            s.fai(Fai::Scarica("http://10.0.2.2:8099/modello", FILE, None));
            1
        }
        1 if st.scarica.is_some() => return,
        1 if !st.file.iter().any(|f| f.nome == FILE && f.intero) => {
            crate::kprintln!(&format!("[ERRORE] modello dalla rete: {:?}", st.errore));
            9
        }
        1 => {
            s.fai(Fai::Apri(FILE));
            2
        }
        2 if st.carica.is_some() => return,
        2 if st.aperto.is_none() => {
            crate::kprintln!(&format!("[ERRORE] modello dal disco: {:?}", st.errore));
            9
        }
        2 => {
            if let Some(t) = &mut m().talk {
                t.sample = haiku_llm::sample::Sample::sure();
            }
            // Un modello vero (`test-llm.sh --vero`): gli si fa una domanda e basta.
            let vero = st.file.iter().any(|f| f.byte > 100 << 20);
            s.fai(Fai::Chiedi(if vero { "Qual è la capitale d'Italia? Rispondi in una frase." } else { "Il file system" }));
            3
        }
        3 if st.parla && st.scritte < 32 => return,
        3 => {
            let giuste = include_str!("../../../llm/tests/prova.txt");
            let testo = s.battute().last().map(|b| b.testo.clone()).unwrap_or_default();
            let vero = st.file.iter().any(|f| f.byte > 100 << 20);
            if vero {
                crate::kprintln!(&format!("[modello] dice {testo:?}: {} pezzi, {} decimi al secondo", st.scritte, st.ritmo));
            }
            let ok = if vero { testo.contains("Roma") } else { testo.starts_with(giuste) };
            s.fai(Fai::Basta);
            s.fai(Fai::Togli(FILE));
            let vuoto = m().st.aperto.is_none() && m().st.file.is_empty();
            crate::kprintln!(&if ok && vuoto { "[ok] modello dalla rete: scaricato, aperto, risponde, tolto".into() } else { format!("[ERRORE] modello dalla rete: {testo:?} {:?}", m().st) });
            9
        }
        _ => return,
    };
    PASSO.store(next, Ordering::Relaxed);
}
