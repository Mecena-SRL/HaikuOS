//! Le registrazioni: ognuna è un file WAV a 24 bit nella Musica di chi registra, scritto mentre si canta. All'apertura
//! del brano si rileggono un tratto per passo: prima quelle che si sentono, poi delle altre prove solo l'onda.
use super::*;
use core::{ptr::null_mut, sync::atomic::{AtomicPtr, Ordering}};
use suite::diapason::nastro::{Nastro, TESTA};
use suite::diapason::Bank;

/// La cartella delle registrazioni, dal kernel.
pub struct Casa {
    /// Quanto è lungo un file; `None` se non c'è.
    pub lungo: fn(&str) -> Option<u64>,
    pub leggi: fn(&str, u64, usize) -> Option<Vec<u8>>,
    /// Scrive da `at`; vero alla fine: da adesso è al sicuro anche se manca la corrente.
    pub scrivi: fn(&str, u64, &[u8], bool) -> bool,
    /// Quanta memoria resta.
    pub libera: fn() -> usize,
}

static CASA: AtomicPtr<Casa> = AtomicPtr::new(null_mut());

pub fn set_casa(c: &'static Casa) {
    CASA.store(c as *const Casa as *mut Casa, Ordering::Release);
}
fn casa() -> Option<&'static Casa> {
    // SAFETY: ci scrive solo `set_casa`, un riferimento statico.
    unsafe { CASA.load(Ordering::Acquire).as_ref() }
}

/// Quanto si legge in un passo, e ogni quanti fotogrammi si scrive mentre si registra.
const TRATTO: usize = 768 << 10;
const SCRIVE: usize = 48000;
/// La memoria che resta comunque al sistema.
const RESTO: usize = 40 << 20;

/// L'onda di un file, coi fotogrammi al secondo: basta a disegnarlo. Se non si è aperto, al loro posto c'è perché.
pub type Onda = Arc<(u32, Vec<u8>)>;
pub const MANCA: u32 = 0;
pub const STRETTO: u32 = 1;

#[derive(Default)]
pub struct Nastri {
    onde: BTreeMap<String, Onda>,
    apre: Option<(String, u64, Nastro)>,
    /// Il file che si sta registrando: quanti fotogrammi sono già sul disco.
    pub nome: String,
    scritti: usize,
    /// Che cosa dire a chi registra.
    pub avviso: Option<&'static str>,
}

const SENZA_DISCO: &str = "La registrazione resta solo finché Diapason è aperto: il disco non risponde.";

fn file(r: &Region) -> Option<&str> {
    if let Body::Audio(a) = &r.body { Some(&a.path) } else { None }
}

impl Nastri {
    /// Un nome nuovo per la prossima registrazione.
    pub fn nuovo(&mut self, brano: &str, traccia: &str) {
        let pulito = |s: &str| s.chars().map(|c| if c.is_control() || "/\\:|".contains(c) { '-' } else { c }).take(60).collect::<String>();
        let base = format!("{} {}", pulito(brano), pulito(traccia));
        let c_e = |n: &str| self.onde.contains_key(n) || casa().is_some_and(|c| (c.lungo)(n).is_some());
        self.nome = (1..).map(|n| format!("{base} {n}.wav")).find(|n| !c_e(n)).unwrap_or_default();
        self.scritti = 0;
    }

    /// Mentre si registra: ciò che è arrivato va sul disco. Falso se la memoria sta per finire, e bisogna smettere.
    pub fn segue(&mut self, n: &Nastro) -> bool {
        let Some(c) = casa() else { return n.lungo() < 48000 * 3600 };
        if n.lungo() >= self.scritti + SCRIVE {
            self.scrive(c, n, false);
        }
        let ok = (c.libera)() > RESTO + n.pcm.data.len() * 2 / 3;
        if !ok {
            self.avviso = Some("La memoria sta finendo: ho smesso di registrare. Quello che hai suonato c'è tutto.");
        }
        ok
    }
    fn scrive(&mut self, c: &Casa, n: &Nastro, fine: bool) {
        let passo = 3 * n.pcm.channels as usize;
        // Finché non è finito dice di essere lungo quanto può: se manca la corrente si legge lo stesso.
        let mut ok = self.scritti > 0 || (c.scrivi)(&self.nome, 0, &n.testa(1 << 29), false);
        while ok && self.scritti < n.lungo() {
            let b = n.byte(self.scritti, TRATTO / 6);
            ok = (c.scrivi)(&self.nome, (TESTA + self.scritti * passo) as u64, &b, false);
            self.scritti += b.len() / passo;
        }
        if !ok || fine && !(c.scrivi)(&self.nome, 0, &n.testa(n.lungo()), true) {
            self.avviso = Some(SENZA_DISCO);
        }
    }
    /// La registrazione è finita: resta sul disco, e il brano la suona.
    pub fn finisce(&mut self, n: Nastro, bank: &mut Bank) {
        match casa() {
            Some(c) => self.scrive(c, &n, true),
            None => self.avviso = Some(SENZA_DISCO),
        }
        let nome = core::mem::take(&mut self.nome);
        self.tiene(&nome, &n);
        bank.add_tape(&nome, n);
    }
    fn tiene(&mut self, nome: &str, n: &Nastro) {
        self.onde.insert(nome.into(), Arc::new((n.pcm.rate, n.onda.clone())));
    }

    /// Apre un tratto dei file che servono al brano. Vero se c'è qualcosa di nuovo da vedere.
    pub fn passo(&mut self, song: &Song, bank: &mut Bank) -> bool {
        let Some(c) = casa() else { return false };
        let suonano = || song.tracks.iter().flat_map(|t| &t.regions).filter_map(file);
        if self.apre.is_none() {
            let manca = |p: &&str| **p != self.nome && self.onde.get(*p).is_none_or(|o| o.0 > STRETTO) && bank.file(p).is_none();
            let altre = song.tracks.iter().flat_map(|t| t.prove.iter().flatten()).filter_map(file);
            let Some(p) = suonano().find(manca).or_else(|| altre.into_iter().find(|p| **p != self.nome && !self.onde.contains_key(*p))) else { return false };
            let Some(n) = (c.leggi)(p, 0, TESTA).and_then(|b| Nastro::di(&b)) else {
                self.onde.insert(p.into(), Arc::new((MANCA, Vec::new())));
                return true;
            };
            if (c.libera)() < 2 * RESTO {
                bank.lascia_file(|p| suonano().any(|q| q == p));
            }
            self.apre = Some((p.into(), TESTA as u64, n));
        }
        let Some((p, at, n)) = &mut self.apre else { return false };
        let passo = 3 * n.pcm.channels as usize;
        if (c.libera)() < RESTO + n.pcm.data.len() * 3 {
            self.onde.insert(core::mem::take(p), Arc::new((STRETTO, Vec::new())));
            self.apre = None;
            return true;
        }
        let tratto = TRATTO / passo * passo;
        let b = (c.leggi)(p, *at, tratto).unwrap_or_default();
        n.leggi(&b[..b.len() / passo * passo]);
        *at += b.len() as u64;
        if b.len() == tratto {
            return false;
        }
        let Some((p, _, n)) = self.apre.take() else { return false };
        self.tiene(&p, &n);
        if suonano().any(|q| q == p) {
            bank.add_tape(&p, n);
        }
        true
    }
}

impl Diapason {
    /// L'onda del pezzo, se è una registrazione: anche di quella che sta nascendo.
    pub(super) fn onda(&self, r: &Region) -> Option<(u32, &[u8])> {
        let p = file(r)?;
        match &self.presa.nastro {
            Some(n) if self.presa.su && p == self.nastri.nome => Some((n.pcm.rate, &n.onda)),
            _ => self.nastri.onde.get(p).map(|o| (o.0, &o.1[..])),
        }
    }
    /// Perché una registrazione non si sente.
    pub(super) fn muto(&self, r: &Region) -> Option<&'static str> {
        match self.nastri.onde.get(file(r)?)?.0 {
            MANCA => Some("Il file non c'è più"),
            STRETTO => Some("Poca memoria per aprirla"),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::Mutex;

    pub static DISCO: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());
    pub static FINTA: Casa = Casa {
        lungo: |n| DISCO.lock().unwrap().get(n).map(|b| b.len() as u64),
        leggi: |n, at, q| DISCO.lock().unwrap().get(n)?.get(at as usize..).map(|b| b[..q.min(b.len())].to_vec()),
        scrivi: |n, at, b, _| {
            let mut d = DISCO.lock().unwrap();
            let f = d.entry(n.into()).or_default();
            let at = at as usize;
            f.resize(f.len().max(at + b.len()), 0);
            f[at..at + b.len()].copy_from_slice(b);
            true
        },
        libera: || 1 << 30,
    };
}
