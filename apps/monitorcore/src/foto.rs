//! Le misure del sistema: una riga per cosa, campi divisi da tabulazioni, contatori che crescono dall'accensione
//! (come /proc). Le percentuali escono dalla differenza fra due letture, così il kernel non campiona niente.
//!
//! `tipo ⇥ sigla ⇥ nome ⇥ nota ⇥ numeri…`; «-» = il sistema non lo misura, e qui resta «–», mai inventato.
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Il numero che il sistema non misura.
pub const MANCA: u64 = u64::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tipo {
    /// Una riga sola: µs dall'accensione.
    Ora,
    /// MHz, gradi, giri della ventola.
    Cpu,
    /// µs occupati, ruolo (0 scrivania, 1 app, 2 rete), volte che si è svegliato, e quante dal sonno profondo.
    Core,
    /// KB: totale, libera, del sistema, dei programmi, delle app, dati compressi, quanto occupano, sulla scheda
    /// grafica, su disco; quante volte si è dovuto riprendere qualcosa.
    Ram,
    /// Viva, milioni di operazioni al secondo, µs occupata, lavori fatti, KB di memoria, KB usati.
    Gpu,
    /// KB: liberi, totali, letti, scritti.
    Disco,
    /// Collegata, KB ricevuti, KB mandati.
    Rete,
    Audio,
    /// Il kernel: µs, richieste ricevute.
    Kern,
    /// Microkernel: µs, chiamate, riavvii, stato (0 fermo, 1 in funzione, 2 guasto), KB passati.
    Mk,
    /// Servizio: µs, giri, stato.
    Srv,
    /// App o programma: µs di processore, µs della scheda grafica, KB, KB sulla scheda grafica, fili, stato (`AL_…`),
    /// finestra, le richieste (`RICHIESTE`), poi le quote che ha: fili, % di grafica, KB, KB di scheda grafica.
    App,
    /// Da dove passa il lavoro di un'app (stessa sigla) o del sistema («sistema»): i µs di ogni luogo, poi le volte.
    Uso,
}

pub const TIPI: [(&str, Tipo); 13] = [
    ("ora", Tipo::Ora),
    ("cpu", Tipo::Cpu),
    ("core", Tipo::Core),
    ("ram", Tipo::Ram),
    ("gpu", Tipo::Gpu),
    ("disco", Tipo::Disco),
    ("rete", Tipo::Rete),
    ("audio", Tipo::Audio),
    ("kern", Tipo::Kern),
    ("mk", Tipo::Mk),
    ("srv", Tipo::Srv),
    ("app", Tipo::App),
    ("uso", Tipo::Uso),
];

/// Dove il processore passa il tempo. Ogni core ha sempre un conto aperto, *per chi* lavora e *in che luogo*: la riga
/// `uso` è il conto di uno solo, la somma di tutte è il tempo passato davvero.
pub mod luogo {
    /// Il codice dell'app stessa.
    pub const SUO: usize = 0;
    pub const GRAFICA: usize = 1;
    pub const GUSCIO: usize = 2;
    pub const SCRIVANIA: usize = 3;
    pub const FILE: usize = 4;
    pub const RETE: usize = 5;
    pub const SUONO: usize = 6;
    pub const IA: usize = 7;
    pub const MESSAGGI: usize = 8;
    pub const VPN: usize = 9;
    pub const NAS: usize = 10;
    pub const AGGIORNA: usize = 11;
    pub const USB: usize = 12;
    pub const KERNEL: usize = 13;
    pub const MK_CPU: usize = 14;
    pub const MK_MEM: usize = 15;
    pub const MK_GPU: usize = 16;
    pub const MK_DISCO: usize = 17;
    pub const MK_RETE: usize = 18;
    pub const MK_AUDIO: usize = 19;
    pub const MK_DRIVER: usize = 20;
}
pub const LUOGHI: usize = 21;
/// Tipo e sigla della riga che dà il totale di ogni luogo.
pub const LUOGO: [(Tipo, &str); LUOGHI] = [
    (Tipo::App, ""),
    (Tipo::Srv, "grafica"),
    (Tipo::Srv, "programmi"),
    (Tipo::Srv, "scrivania"),
    (Tipo::Srv, "file"),
    (Tipo::Srv, "rete"),
    (Tipo::Srv, "suono"),
    (Tipo::Srv, "ia"),
    (Tipo::Srv, "messaggi"),
    (Tipo::Srv, "vpn"),
    (Tipo::Srv, "nas"),
    (Tipo::Srv, "aggiorna"),
    (Tipo::Srv, "usb"),
    (Tipo::Kern, "kernel"),
    (Tipo::Mk, "cpu"),
    (Tipo::Mk, "mem"),
    (Tipo::Mk, "gpu"),
    (Tipo::Mk, "disco"),
    (Tipo::Mk, "rete"),
    (Tipo::Mk, "audio"),
    (Tipo::Mk, "driver"),
];
/// La sigla del sistema nelle righe `uso`.
pub const SISTEMA: &str = "sistema";

/// Il posto dei numeri nelle righe.
pub const US: usize = 0;
pub const VOLTE: usize = 1;
pub const CPU_MHZ: usize = 0;
pub const CPU_GRADI: usize = 1;
pub const CPU_GIRI: usize = 2;
pub const CORE_RUOLO: usize = 1;
pub const CORE_SVEGLIE: usize = 2;
pub const CORE_FONDE: usize = 3;
pub const RAM_TOT: usize = 0;
pub const RAM_LIBERA: usize = 1;
pub const RAM_SISTEMA: usize = 2;
pub const RAM_PROGRAMMI: usize = 3;
pub const RAM_APP: usize = 4;
pub const RAM_DATI: usize = 5;
pub const RAM_STRETTA: usize = 6;
pub const RAM_SCHEDA: usize = 7;
pub const RAM_DISCO: usize = 8;
pub const RAM_RICHIAMI: usize = 9;
pub const GPU_VIVA: usize = 0;
pub const GPU_OPS: usize = 1;
pub const GPU_US: usize = 2;
pub const GPU_LAVORI: usize = 3;
pub const GPU_TOT: usize = 4;
pub const GPU_USATA: usize = 5;
pub const DISCO_LIBERO: usize = 0;
pub const DISCO_TOT: usize = 1;
pub const DISCO_LETTI: usize = 2;
pub const DISCO_SCRITTI: usize = 3;
pub const RETE_SU: usize = 0;
pub const RETE_DA: usize = 1;
pub const RETE_A: usize = 2;
pub const MK_RIAVVII: usize = 2;
pub const MK_STATO: usize = 3;
pub const MK_KB: usize = 4;
pub const SRV_STATO: usize = 2;
pub const APP_GPU: usize = 1;
pub const APP_KB: usize = 2;
pub const APP_VRAM: usize = 3;
pub const APP_FILI: usize = 4;
pub const APP_STATO: usize = 5;
pub const APP_FIN: usize = 6;
pub const APP_R: usize = 7;

/// Che cosa un'app chiede al sistema, nell'ordine dei numeri da `APP_R`.
pub const RICHIESTE: [&str; 7] = ["Disegno", "File", "Rete", "Suono", "Tempo e quote", "Tasti", "Messaggi"];
pub const APP_Q: usize = APP_R + RICHIESTE.len();
pub const R_DISEGNO: usize = APP_R;
pub const R_FILE: usize = APP_R + 1;
pub const R_RETE: usize = APP_R + 2;
pub const R_SUONO: usize = APP_R + 3;

/// Stato di un'app: davanti, ridotta, non risponde, parte del sistema (non si ferma), non ancora partita (aspetta un
/// permesso, o non ce l'ha fatta).
pub const AL_DAVANTI: u64 = 1;
pub const AL_RIDOTTA: u64 = 2;
pub const AL_MUTA: u64 = 4;
pub const AL_SISTEMA: u64 = 8;
pub const AL_FERMA: u64 = 16;

/// Una riga. `sigla` la riconosce da una lettura all'altra.
#[derive(Clone, Debug)]
pub struct Voce {
    pub tipo: Tipo,
    pub sigla: String,
    pub nome: String,
    pub nota: String,
    pub n: Vec<u64>,
}

impl Voce {
    pub fn n(&self, i: usize) -> Option<u64> {
        self.n.get(i).copied().filter(|&v| v != MANCA)
    }
    pub fn o0(&self, i: usize) -> u64 {
        self.n(i).unwrap_or(0)
    }
    /// Di un disco: «42 GB liberi», o quant'è grande se il libero non si sa.
    pub fn posto(&self) -> String {
        match (self.n(DISCO_LIBERO), self.n(DISCO_TOT)) {
            (Some(l), _) => format!("{} liberi", kb(l)),
            (_, t) => t.map_or("–".into(), kb),
        }
    }
}

/// Scrive una riga: la usano il kernel e la scrivania.
pub fn riga(o: &mut String, tipo: &str, sigla: &str, nome: &str, nota: &str, n: &[u64]) {
    o.push_str(tipo);
    for s in [sigla, nome, nota] {
        o.push('\t');
        o.extend(s.chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
    for &v in n {
        o.push('\t');
        o.push_str(&if v == MANCA { "-".into() } else { format!("{v}") });
    }
    o.push('\n');
}

/// I nomi vengono da fuori (titoli di finestre, schede): al più quanto sta in una parola disegnata.
fn corto(s: &str) -> String {
    let n = (0..=s.len().min(160)).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
    s[..n].into()
}

/// Una lettura intera.
#[derive(Clone, Default, Debug)]
pub struct Foto {
    pub ora: u64,
    pub voci: Vec<Voce>,
}

impl Foto {
    pub fn leggi(t: &str) -> Foto {
        let mut f = Foto::default();
        for l in t.lines() {
            let mut c = l.split('\t');
            let Some(&(_, tipo)) = c.next().and_then(|t| TIPI.iter().find(|x| x.0 == t)) else { continue };
            let mut s = || corto(c.next().unwrap_or(""));
            let (sigla, nome, nota) = (s(), s(), s());
            let v = Voce { tipo, sigla, nome, nota, n: c.map(|x| x.parse().unwrap_or(MANCA)).collect() };
            if tipo == Tipo::Ora {
                f.ora = v.o0(0);
            } else {
                f.voci.push(v);
            }
        }
        f
    }
    pub fn di(&self, t: Tipo) -> impl Iterator<Item = &Voce> {
        self.voci.iter().filter(move |v| v.tipo == t)
    }
    pub fn una(&self, t: Tipo, sigla: &str) -> Option<&Voce> {
        self.di(t).find(|v| v.sigla == sigla)
    }
    pub fn ram(&self, i: usize) -> Option<u64> {
        self.di(Tipo::Ram).next().and_then(|v| v.n(i))
    }
}

/// Due letture vicine: quel che è cresciuto fra l'una e l'altra.
#[derive(Clone, Copy)]
pub struct Passo<'a> {
    pub ora: &'a Foto,
    pub prima: &'a Foto,
}

impl Passo<'_> {
    /// µs fra le due letture (almeno 1).
    pub fn us(&self) -> u64 {
        self.ora.ora.saturating_sub(self.prima.ora).max(1)
    }
    /// Quanto è cresciuto il numero `i`; una voce nuova conta da zero.
    pub fn di(&self, v: &Voce, i: usize) -> Option<u64> {
        Some(v.n(i)?.saturating_sub(self.prima.una(v.tipo, &v.sigla).map_or(0, |p| p.o0(i))))
    }
    /// Il conto di un'app, o del sistema: da dove passa il suo lavoro.
    pub fn uso(&self, sigla: &str) -> Option<&Voce> {
        self.ora.una(Tipo::Uso, sigla)
    }
    /// Il lavoro di `sigla` in un luogo: µs adesso, e se ci è mai passata.
    pub fn in_luogo(&self, sigla: &str, l: usize) -> Option<(u64, bool)> {
        let v = self.uso(sigla)?;
        Some((self.di(v, l)?, v.o0(l) > 0))
    }
    /// Una parte di tutto il computer, in millesimi, di `us` di lavoro.
    pub fn quota(&self, us: u64) -> u64 {
        (us * 1000 / self.us() / self.quanti_core()).min(1000)
    }
    pub fn al_secondo(&self, v: &Voce, i: usize) -> Option<u64> {
        Some(self.di(v, i)? * 1_000_000 / self.us())
    }
    /// Il tempo `i` di una voce in millesimi di un solo core.
    pub fn di_un_core(&self, v: &Voce, i: usize) -> Option<u64> {
        Some((self.di(v, i)? * 1000 / self.us()).min(1000))
    }
    pub fn quanti_core(&self) -> u64 {
        self.ora.di(Tipo::Core).count().max(1) as u64
    }
    /// Il tempo di processore di una voce in millesimi di tutto il computer: insieme fanno il totale.
    pub fn di_tutto(&self, v: &Voce) -> Option<u64> {
        Some(self.quota(self.di(v, US)?))
    }
    /// Lo stesso a parole.
    pub fn parte(&self, v: &Voce) -> String {
        self.di(v, US).map_or("–".into(), |us| self.per(us))
    }
    /// `us` di lavoro a parole; quel che c'è ma non arriva a un millesimo si dice.
    pub fn per(&self, us: u64) -> String {
        match self.quota(us) {
            0 if us > 0 => "<0,1%".into(),
            m => per(m),
        }
    }
    /// Il processore occupato, in millesimi.
    pub fn cpu(&self) -> Option<u64> {
        let s: Option<u64> = self.ora.di(Tipo::Core).map(|c| self.di_un_core(c, US)).sum();
        s.filter(|_| self.ora.di(Tipo::Core).next().is_some()).map(|s| s / self.quanti_core())
    }
    /// Quante volte al secondo si svegliano i core, tutti insieme: a computer fermo, meno è meglio.
    pub fn risvegli(&self) -> String {
        let s = |i| self.ora.di(Tipo::Core).map(|c| self.al_secondo(c, i)).sum::<Option<u64>>();
        let Some(n) = s(CORE_SVEGLIE) else { return "–".into() };
        match s(CORE_FONDE).unwrap_or(0) * 1000 / n.max(1) {
            0 => format!("{} risvegli al secondo", mila(n)),
            f => format!("{} risvegli al secondo, {} dal sonno profondo", mila(n), per(f)),
        }
    }
    /// La scheda grafica più occupata, in millesimi.
    pub fn gpu(&self) -> Option<u64> {
        self.ora.di(Tipo::Gpu).filter_map(|g| self.di_un_core(g, GPU_US)).max()
    }
    /// KB al secondo di tutti i dischi (letti e scritti) o di tutte le reti.
    pub fn flusso(&self, t: Tipo) -> Option<u64> {
        let (a, b) = if t == Tipo::Disco { (DISCO_LETTI, DISCO_SCRITTI) } else { (RETE_DA, RETE_A) };
        self.ora.di(t).filter_map(|v| Some(self.al_secondo(v, a)? + self.al_secondo(v, b)?)).reduce(|x, y| x + y)
    }
    /// Memoria occupata, in millesimi.
    pub fn memoria(&self) -> Option<u64> {
        let (t, l) = (self.ora.ram(RAM_TOT)?, self.ora.ram(RAM_LIBERA)?);
        Some((t.saturating_sub(l)) * 1000 / t.max(1))
    }
    /// Quanto la memoria è sotto pressione: 0 tranquilla, 1 si riempie, 2 sotto pressione, 3 al limite.
    pub fn pressione(&self) -> u8 {
        let Some(m) = self.memoria() else { return 0 };
        let richiami = self.ora.di(Tipo::Ram).next().and_then(|r| self.al_secondo(r, RAM_RICHIAMI)).unwrap_or(0);
        match (m, richiami) {
            (970.., 200..) => 3,
            (_, 200..) | (930.., _) => 2,
            (780.., _) | (_, 20..) => 1,
            _ => 0,
        }
    }
}

pub const PRESSIONE: [&str; 4] = ["Tranquilla", "Si sta riempiendo", "Sotto pressione", "Al limite"];

/// Un decimale solo sotto dieci: «4,5 GB», «16 GB», «340 KB».
fn uno(v: u64, base: u64) -> String {
    let d = (v * 10 + base / 2) / base;
    if d >= 100 || d % 10 == 0 { format!("{}", (v + base / 2) / base) } else { format!("{},{}", d / 10, d % 10) }
}

pub fn kb(v: u64) -> String {
    match v {
        0..=1023 => format!("{v} KB"),
        1024..=1_048_575 => format!("{} MB", uno(v, 1024)),
        _ => format!("{} GB", uno(v, 1 << 20)),
    }
}

/// Millesimi come percento: «0,4%», «34%».
pub fn per(m: u64) -> String {
    format!("{}%", uno(m, 10))
}

/// Con il punto delle migliaia.
pub fn mila(v: u64) -> String {
    let s = format!("{v}");
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(c);
    }
    o
}

/// Un tempo di lavoro: «340 µs», «3,2 ms», «12 s», «4 min».
pub fn durata(us: u64) -> String {
    match us {
        0..=999 => format!("{us} µs"),
        1000..=999_999 => format!("{} ms", uno(us, 1000)),
        1_000_000..=119_999_999 => format!("{} s", uno(us, 1_000_000)),
        _ => format!("{} min", us / 60_000_000),
    }
}

/// Quanto costa una volta sola, se c'è stata.
pub fn volta(us: u64, volte: u64) -> Option<String> {
    us.checked_div(volte).map(|v| if v == 0 && us > 0 { "<1 µs".into() } else { durata(v) })
}

/// Da quanto è acceso: «12 minuti», «2 ore e 14 minuti», «3 giorni e 4 ore».
pub fn acceso(us: u64) -> String {
    let q = |n: u64, uno: &str, tanti: &str| format!("{n} {}", if n == 1 { uno } else { tanti });
    let m = us / 60_000_000;
    let due = |a: String, b: u64, u: &str, t: &str| if b == 0 { a } else { format!("{a} e {}", q(b, u, t)) };
    match m {
        0 => q(us / 1_000_000, "secondo", "secondi"),
        1..=59 => q(m, "minuto", "minuti"),
        60..=1439 => due(q(m / 60, "ora", "ore"), m % 60, "minuto", "minuti"),
        _ => due(q(m / 1440, "giorno", "giorni"), m / 60 % 24, "ora", "ore"),
    }
}
