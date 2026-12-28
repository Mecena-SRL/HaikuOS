//! Archivi isolato (ring 3): un archivio si sfoglia come una cartella, senza estrarlo; un file si apre o si
//! estrae da solo. Con file qualunque ne crea uno (Origami, ZIP, 7z), anche con password. I byte sono di
//! altri: li legge `haiku-arc` qui dentro, senza altro accesso che ai file dati dall'utente.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
#[path = "../../pila.rs"]
mod pila;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use haiku_arc::{Archivio, Crea, Errore, Esito, File, Sorgente};
use kit::*;

const K_SYS: u32 = 0x8000_0000;
const SYS_WHEEL: u32 = 1 << 25;
/// Archivi e file si leggono e si scrivono a pezzi, grandi quanto si vuole.
const BLOCCO: usize = 64 << 10;
/// Un pezzo di ciò che si scrive.
const PEZZO: usize = 1 << 20;
/// Quello che non si sa fare a pezzi (7z, RAR, tar compressi) sta in memoria: un file che esce, e ciò che entra in un 7z.
/// Secondi fra il 1970 e il 2026, il minuto zero del sistema.
const EPOCA: u64 = 1_767_225_600;
const RIGA: i32 = 34;
const CIMA: i32 = 56;

/// Segni di `iso::SEGNI`.
const S_CARTELLA: u8 = 33;
const S_FILE: u8 = 41;
const S_LUCCHETTO: u8 = 25;
const S_ARCHIVIO: u8 = 49;

const M_APRI: u32 = 30;
const M_ESTRAI: u32 = 31;
const M_TUTTO: u32 = 32;
const M_SU: u32 = 33;

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti. Nota ELF `Haiku`.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

/// Una cosa da mettere nell'archivio nuovo.
struct Cosa {
    h: u16,
    cartella: bool,
    size: u32,
    mtime: u32,
    path: String,
}

/// Una riga della cartella in vista.
struct Riga {
    nome: String,
    cartella: bool,
    size: u64,
    /// Indice nella lista delle voci (file).
    i: usize,
    cifrata: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum Modo {
    Vuoto,
    Sfoglia,
    Comprimi,
}

struct App {
    w: i32,
    h: i32,
    modo: Modo,
    /// L'archivio dato (o il primo file da comprimere) e il suo nome.
    mano: u16,
    nome: String,
    lungo: u64,
    /// L'archivio sta su un volume in sola lettura: si estrae in Download.
    lontano: bool,
    dati: haiku_arc::Dati,
    arc: Option<Archivio>,
    /// Cartella in vista, con `/` in fondo (vuota = la radice).
    dove: String,
    righe: Vec<Riga>,
    scelta: usize,
    giu: usize,
    /// Si chiede la password (in lettura) o la si scrive (in scrittura).
    password: String,
    serve: bool,
    cose: Vec<Cosa>,
    formato: usize,
    avviso: String,
    chiudi: bool,
}

fn chiedi(out: &mut Out, op: u8, h: u16, nome: &str, off: u32, dati: &[u8]) -> Option<usize> {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req16(op, h, nome.as_bytes(), off, dati, &mut out.reply);
    d.file_wait(&mut out.reply)
}

/// I byte `[at, at + cap)` del file `h` in `va` (op 22); con `cap` 0 risponde la misura.
fn intervallo(out: &mut Out, h: u16, va: u64, cap: u32, at: u64) -> Option<usize> {
    let mut p = [0; 20];
    p[..8].copy_from_slice(&va.to_le_bytes());
    p[8..12].copy_from_slice(&cap.to_le_bytes());
    p[12..].copy_from_slice(&at.to_le_bytes());
    chiedi(out, 22, h, "", 0, &p)
}

/// La pagina dati dell'app.
fn pagina() -> &'static mut Out {
    // SAFETY: un solo thread; chi legge o scrive un pezzo non tiene nulla di `OUT` mentre lo fa (le richieste
    // partono per forza dall'inizio della pagina dati).
    unsafe { &mut *core::ptr::addr_of_mut!(OUT) }
}

/// L'archivio sul file `h`, letto a pezzi: gli ultimi blocchi restano, così l'indice non costa una domanda a voce.
struct Disco {
    h: u16,
    lungo: u64,
    blocchi: RefCell<Vec<(u64, Vec<u8>)>>,
}

impl Disco {
    fn chiedi(&self, at: u64, o: &mut [u8]) -> Esito<()> {
        let out = pagina();
        if intervallo(out, self.h, o.as_mut_ptr() as u64, o.len() as u32, at) != Some(4) || u32::from_le_bytes([out.cmds[0], out.cmds[1], out.cmds[2], out.cmds[3]]) as usize != o.len() {
            return Err(Errore::Rotto);
        }
        Ok(())
    }

    /// Dritto a destinazione, senza tenere blocchi.
    fn dritto(&self, mut da: u64, o: &mut [u8]) -> Esito<()> {
        o.chunks_mut(PEZZO).try_for_each(|p| {
            self.chiedi(da, p)?;
            da += p.len() as u64;
            Ok(())
        })
    }
}

/// Un file da comprimere: si legge una volta, di fila.
struct DaLeggere(Disco);

impl Sorgente for DaLeggere {
    fn lungo(&self) -> u64 {
        self.0.lungo
    }
    fn in_(&self, da: u64, o: &mut [u8]) -> Esito<()> {
        self.0.dritto(da, o)
    }
}

impl haiku_arc::Sorgente for Disco {
    fn lungo(&self) -> u64 {
        self.lungo
    }
    fn in_(&self, mut da: u64, o: &mut [u8]) -> haiku_arc::Esito<()> {
        // Un pezzo grande (i byte di un file) va dritto a destinazione.
        if o.len() >= BLOCCO {
            return self.dritto(da, o);
        }
        let mut fatti = 0;
        while fatti < o.len() {
            let inizio = da - da % BLOCCO as u64;
            let mut c = self.blocchi.borrow_mut();
            let k = match c.iter().position(|b| b.0 == inizio) {
                Some(k) => k,
                None => {
                    let mut b = alloc::vec![0; (self.lungo - inizio).min(BLOCCO as u64) as usize];
                    self.chiedi(inizio, &mut b)?;
                    if c.len() == 4 {
                        c.remove(0);
                    }
                    c.push((inizio, b));
                    c.len() - 1
                }
            };
            let b = &c[k].1[(da - inizio) as usize..];
            let n = b.len().min(o.len() - fatti);
            o[fatti..fatti + n].copy_from_slice(&b[..n]);
            (fatti, da) = (fatti + n, da + n as u64);
        }
        Ok(())
    }
}

/// Manda i byte di `dati` (op e `nome` dati); torna la lunghezza della risposta.
fn manda(op: u8, h: u16, nome: &str, off: u32, dati: &[u8]) -> Option<usize> {
    let mut p = [0; 12];
    p[..8].copy_from_slice(&(dati.as_ptr() as u64).to_le_bytes());
    p[8..].copy_from_slice(&(dati.len() as u32).to_le_bytes());
    chiedi(pagina(), op, h, nome, off, &p)
}

/// Un file che esce, un pezzo per volta: i pezzi pieni partono (op 26), l'ultimo lo porta chi chiude.
struct Pezzi {
    h: u16,
    v: Vec<u8>,
    tutto: u64,
}

impl Pezzi {
    fn nuovi(h: u16) -> Pezzi {
        Pezzi { h, v: Vec::new(), tutto: 0 }
    }
    fn piu(&mut self, mut d: &[u8]) -> Esito<()> {
        self.tutto += d.len() as u64;
        while !d.is_empty() {
            if self.v.len() == PEZZO {
                manda(26, self.h, "", 0, &self.v).ok_or(Errore::Troppo)?;
                self.v.clear();
            }
            let (a, b) = d.split_at(d.len().min(PEZZO - self.v.len()));
            self.v.try_reserve(a.len()).map_err(|_| Errore::Troppo)?;
            self.v.extend_from_slice(a);
            d = b;
        }
        Ok(())
    }
    /// Riscrive i primi byte (la testa di un 7z), dovunque siano arrivati.
    fn testa(&mut self, t: &[u8]) -> Esito<()> {
        if self.tutto == self.v.len() as u64 {
            self.v[..t.len()].copy_from_slice(t);
            return Ok(());
        }
        manda(26, self.h, "", 2, t).map(|_| ()).ok_or(Errore::Troppo)
    }
    /// Qualcosa è andato storto: chi riceve butta i pezzi.
    fn butta(&self) {
        manda(26, self.h, "", 1, &[]);
    }
    /// Scrive il file in `path` accanto al file `h` (op 18); torna il nome preso.
    fn scrivi(&self, path: &str, secondi: u64) -> Option<String> {
        let minuti = (secondi.saturating_sub(EPOCA) / 60).min(u32::MAX as u64) as u32;
        let n = manda(18, self.h, path, minuti, &self.v)?;
        Some(String::from_utf8_lossy(&pagina().cmds[..n]).into_owned())
    }
}

/// La voce `i` dell'archivio, verso chi la riceve.
fn estrai_in(a: &mut Archivio, i: usize, h: u16) -> Esito<Pezzi> {
    let mut p = Pezzi::nuovi(h);
    match a.estrai_su(i, &mut |d| p.piu(d)) {
        Ok(()) => Ok(p),
        Err(e) => {
            p.butta();
            Err(e)
        }
    }
}

fn misura(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{} KB", n / 1000),
        1_000_000_000.. => format!("{},{} GB", n / 1_000_000_000, n / 100_000_000 % 10),
        _ => format!("{},{} MB", n / 1_000_000, n / 100_000 % 10),
    }
}

fn senza_estensione(n: &str) -> &str {
    let n = n.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or(n, |x| x.0);
    n.strip_suffix(".tar").unwrap_or(n)
}

fn archivio(n: &str) -> bool {
    let e = n.rsplit_once('.').map_or("", |x| x.1).to_ascii_lowercase();
    matches!(e.as_str(), "zip" | "ori" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "lzma" | "tgz" | "txz" | "tbz2")
}

/// 32 byte casuali per sale e chiavi: `rdrand` se c'è; l'ora e il contatore si mescolano comunque.
fn seme() -> [u8; 32] {
    let c = core::arch::x86_64::__cpuid(1);
    let mut s = [0; 32];
    for k in s.chunks_mut(8) {
        let mut v = 0u64;
        // SAFETY: istruzioni del processore; `rdrand` solo se dichiarata.
        unsafe {
            if c.ecx >> 30 & 1 != 0 {
                for _ in 0..16 {
                    if core::arch::x86_64::_rdrand64_step(&mut v) == 1 {
                        break;
                    }
                }
            }
            v ^= core::arch::x86_64::_rdtsc().rotate_left(17);
        }
        k.copy_from_slice(&v.to_le_bytes());
    }
    s
}

impl App {
    /// Il file `h` è arrivato: se è un archivio solo, si sfoglia; se no è roba da comprimere.
    fn apri(&mut self, out: &mut Out, h: u16) {
        let mut cose: Vec<Cosa> = Vec::new();
        loop {
            let Some(len) = chiedi(out, 21, h, "", cose.len() as u32, &[]) else { break };
            let (b, mut i, prima) = (&out.cmds[..len], 0, cose.len());
            while i + 12 <= len {
                let u = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
                let (id, cartella, size, mtime, n) = (u16::from_le_bytes([b[i], b[i + 1]]), b[i + 2] != 0, u(i + 3), u(i + 7), b[i + 11] as usize);
                i += 12;
                let Some(p) = b.get(i..i + n) else { break };
                cose.push(Cosa { h: id, cartella, size, mtime, path: String::from_utf8_lossy(p).into_owned() });
                i += n;
            }
            if cose.len() == prima {
                break;
            }
        }
        let Some(prima) = cose.first() else { return };
        (self.mano, self.nome) = (h, prima.path.clone());
        (self.arc, self.dati, self.cose) = (None, Rc::new(Vec::new()), Vec::new());
        self.righe.clear();
        self.dove.clear();
        self.password.clear();
        self.avviso.clear();
        (self.serve, self.scelta, self.giu) = (false, 0, 0);
        if cose.len() == 1 && !cose[0].cartella && archivio(&self.nome) {
            self.modo = Modo::Sfoglia;
            match intervallo(out, h, 0, 0, 0) {
                Some(9) => {
                    let lungo = u64::from_le_bytes(out.cmds[..8].try_into().unwrap_or_default());
                    (self.lungo, self.lontano) = (lungo, out.cmds[8] != 0);
                    self.dati = Rc::new(Disco { h, lungo, blocchi: RefCell::new(Vec::new()) });
                    self.indice();
                }
                _ => self.avviso = String::from("Non riesco a leggerlo."),
            }
        } else {
            self.modo = Modo::Comprimi;
            self.cose = cose;
        }
    }

    /// Legge l'indice (con la password scritta, se c'è).
    fn indice(&mut self) {
        let p = (!self.password.is_empty()).then_some(self.password.as_str());
        match Archivio::apri(self.dati.clone(), &self.nome, p) {
            Ok(a) => {
                // Nomi leggibili ma contenuto chiuso: la password si chiede all'estrazione.
                (self.arc, self.serve) = (Some(a), false);
                self.avviso.clear();
                self.elenca();
            }
            Err(Errore::Password) => {
                self.avviso = String::from(if self.password.is_empty() { "Questo archivio è protetto: scrivi la password e premi Invio." } else { "Password sbagliata." });
                self.serve = true;
                self.password.clear();
            }
            Err(e) => self.avviso = String::from(e.parole()),
        }
    }

    /// La cartella in vista: prima le cartelle, poi i file, per nome.
    fn elenca(&mut self) {
        self.righe.clear();
        let Some(a) = &self.arc else { return };
        let mut m: BTreeMap<(bool, &str), (u64, usize, bool)> = BTreeMap::new();
        for (i, v) in a.voci().iter().enumerate() {
            let Some(r) = v.nome.strip_prefix(self.dove.as_str()).filter(|r| !r.is_empty()) else { continue };
            let (nome, dentro) = r.split_once('/').map_or((r, false), |x| (x.0, true));
            let cartella = dentro || v.cartella;
            let e = m.entry((!cartella, nome)).or_insert((0, i, false));
            e.0 += v.size;
            e.2 |= v.cifrata;
            if !cartella {
                e.1 = i;
            }
        }
        self.righe = m.into_iter().map(|((file, nome), (size, i, cifrata))| Riga { nome: String::from(nome), cartella: !file, size, i, cifrata }).collect();
        (self.scelta, self.giu) = (0, 0);
    }

    fn su(&mut self) {
        if self.dove.is_empty() {
            return;
        }
        self.dove.pop();
        let n = self.dove.rfind('/').map_or(0, |i| i + 1);
        self.dove.truncate(n);
        self.elenca();
    }

    fn entra(&mut self) {
        let Some(r) = self.righe.get(self.scelta) else { return };
        if r.cartella {
            self.dove = format!("{}{}/", self.dove, r.nome);
            self.elenca();
        } else {
            self.apri_file();
        }
    }

    /// Il file scelto esce in una copia di passaggio e si apre con la sua app (op 20).
    fn apri_file(&mut self) {
        let Some(r) = self.righe.get(self.scelta).filter(|r| !r.cartella) else { return };
        let (i, nome, cifrata) = (r.i, r.nome.clone(), r.cifrata);
        let Some(a) = &mut self.arc else { return };
        match estrai_in(a, i, self.mano) {
            Ok(p) => {
                if manda(20, p.h, &nome, 0, &p.v).is_none() {
                    self.avviso = String::from("Non riesco ad aprirlo.");
                }
            }
            Err(e) => self.errore(e, cifrata),
        }
    }

    fn errore(&mut self, e: Errore, cifrata: bool) {
        if e == Errore::Password || cifrata {
            (self.serve, self.arc) = (true, None);
            self.avviso = String::from(if self.password.is_empty() { "Questo file è protetto: scrivi la password e premi Invio." } else { "Password sbagliata." });
            self.password.clear();
        } else {
            self.avviso = String::from(e.parole());
        }
    }

    /// Estrae accanto all'archivio: tutto, o solo la riga scelta.
    fn estrai(&mut self, out: &mut Out, tutto: bool) {
        let Some(a) = &self.arc else { return };
        // Le voci da scrivere col percorso da quel che si vede.
        let scelta = self.righe.get(self.scelta);
        let pre = match (tutto, scelta) {
            (true, _) => String::new(),
            (false, Some(r)) => format!("{}{}", self.dove, r.nome),
            (false, None) => return,
        };
        let base = if tutto { 0 } else { self.dove.len() };
        let lista: Vec<(usize, String, bool, u64, bool)> = a
            .voci()
            .iter()
            .enumerate()
            .filter(|(_, v)| tutto || v.nome.strip_prefix(&pre).is_some_and(|r| r.is_empty() || r.starts_with('/')))
            .map(|(i, v)| (i, String::from(&v.nome[base..]), v.cartella, v.mtime, v.cifrata))
            .collect();
        if lista.is_empty() {
            return;
        }
        // In cima una cosa sola esce com'è, se no in una cartella col nome dell'archivio; in ogni caso
        // una cartella nuova non si mescola con una che c'è già.
        let cima = |n: &str| String::from(n.split('/').next().unwrap_or(n));
        let una = lista.iter().all(|x| cima(&x.1) == cima(&lista[0].1));
        let un_file = una && lista.len() == 1 && !lista[0].2 && !lista[0].1.contains('/');
        let (vecchia, voluta) = if un_file {
            (String::new(), String::new())
        } else if una {
            (cima(&lista[0].1), cima(&lista[0].1))
        } else {
            (String::new(), String::from(senza_estensione(&self.nome)))
        };
        let nuova = if voluta.is_empty() { String::new() } else {
            let Some(n) = chiedi(out, 19, self.mano, &voluta, 0, &[]) else { return };
            String::from_utf8_lossy(&out.cmds[..n]).into_owned()
        };
        let solo = cima(&lista[0].1);
        let (mut fatti, quanti) = (0, lista.len());
        for (k, (i, path, cartella, mtime, cifrata)) in lista.into_iter().enumerate() {
            let path = if nuova.is_empty() {
                path
            } else if vecchia.is_empty() {
                format!("{nuova}/{path}")
            } else {
                format!("{nuova}{}", &path[vecchia.len()..])
            };
            let esito = if cartella {
                Pezzi::nuovi(self.mano).scrivi(&format!("{path}/"), mtime)
            } else {
                let Some(a) = &mut self.arc else { return };
                match estrai_in(a, i, self.mano) {
                    Ok(p) => p.scrivi(&path, mtime),
                    Err(e) => return self.errore(e, cifrata),
                }
            };
            fatti += esito.is_some() as usize;
            if k % 16 == 15 {
                self.avviso = format!("Estraggo: {} di {quanti}…", k + 1);
                disegna(out, self);
            }
        }
        let nome = if nuova.is_empty() { solo } else { nuova };
        self.avviso = if fatti == quanti { format!("Estratto {}: {nome}", if self.lontano { "in Download" } else { "accanto all'archivio" }) } else { format!("Estratti {fatti} di {quanti}.") };
    }

    /// Fa l'archivio nuovo accanto ai file scelti.
    fn comprimi(&mut self, out: &mut Out) {
        // La misura vera: di alcuni file il sistema compone i byte solo quando li si legge.
        for c in self.cose.iter_mut().filter(|c| !c.cartella) {
            if intervallo(out, c.h, 0, 0, 0) == Some(9) {
                c.size = u64::from_le_bytes(out.cmds[..8].try_into().unwrap_or_default()).min(u32::MAX as u64) as u32;
            }
        }
        let tot: u64 = self.cose.iter().map(|c| c.size as u64).sum();
        if self.cose.iter().any(|c| c.size == u32::MAX) {
            self.avviso = String::from("Un file supera i 4 GB.");
            return;
        }
        self.avviso = String::from("Comprimo…");
        disegna(out, self);
        let dati: Vec<DaLeggere> = self.cose.iter().map(|c| DaLeggere(Disco { h: c.h, lungo: if c.cartella { 0 } else { c.size as u64 }, blocchi: RefCell::new(Vec::new()) })).collect();
        let file: Vec<File> = self.cose.iter().zip(&dati).map(|(c, d)| File { nome: &c.path, cartella: c.cartella, dati: d, mtime: EPOCA + c.mtime as u64 * 60 }).collect();
        let (p, s) = ((!self.password.is_empty()).then_some(self.password.as_str()), seme());
        let mut esce = Pezzi::nuovi(self.mano);
        let su = &mut |d: &[u8]| esce.piu(d);
        let fatto = match self.formato {
            0 => haiku_arc::ori::crea_su(&file, p, &s, haiku_arc::ori::Opzioni { blocco: 1 << 20, ..Default::default() }, su).map(|()| None),
            1 => haiku_arc::crea_su(Crea::Zip, &file, p, &s, su),
            _ => haiku_arc::crea_su(Crea::SetteZ, &file, p, &s, su),
        };
        drop(file);
        drop(dati);
        let uno = self.cose.iter().filter(|c| !c.path.contains('/')).count() == 1;
        let base = if uno { if self.cose[0].cartella { self.nome.as_str() } else { senza_estensione(&self.nome) } } else { "Archivio" };
        let nome = format!("{base}.{}", ["ori", "zip", "7z"][self.formato]);
        self.avviso = match fatto.and_then(|testa| testa.map_or(Ok(()), |t| esce.testa(&t))) {
            Ok(()) => match esce.scrivi(&nome, 0) {
                Some(n) => format!("Creato {n}: {} da {}.", misura(esce.tutto), misura(tot)),
                None => String::from("Non riesco a scriverlo."),
            },
            Err(e) => {
                esce.butta();
                String::from(e.parole())
            }
        };
    }

    /// Righe che stanno nell'elenco.
    fn viste(&self) -> usize {
        ((self.h - CIMA - 40) / RIGA).max(1) as usize
    }

    fn muovi(&mut self, d: i32) {
        let n = self.righe.len().max(1) as i32;
        self.scelta = (self.scelta as i32 + d).clamp(0, n - 1) as usize;
        self.giu = self.giu.clamp((self.scelta + 1).saturating_sub(self.viste()), self.scelta);
    }

    fn testo(&mut self, k: u32) -> bool {
        match k {
            8 => _ = self.password.pop(),
            32..=0x10_FFFF if self.password.len() < 100 => self.password.extend(char::from_u32(k)),
            _ => return false,
        }
        true
    }

    fn tasto(&mut self, out: &mut Out, k: u32) {
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                let d = k as u8 as i8 as i32;
                let max = self.righe.len().saturating_sub(self.viste());
                self.giu = (self.giu as i32 - d * 3).clamp(0, max as i32) as usize;
            } else if k & 0x0F00_0000 == 0 {
                (self.w, self.h) = (((k >> 12) & 0xFFF) as i32, (k & 0xFFF) as i32);
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            return self.apri(out, (k & 0xFFFF) as u16);
        }
        if k & CLICK != 0 {
            return self.clic(out, ((k >> 12) & 0xFFF) as i32, (k & 0xFFF) as i32);
        }
        if k == 27 {
            self.chiudi = true;
            return;
        }
        match self.modo {
            Modo::Sfoglia if self.serve => {
                if k == 13 {
                    self.indice();
                } else {
                    self.testo(k);
                }
            }
            Modo::Sfoglia => match k {
                K_UP => self.muovi(-1),
                K_DOWN => self.muovi(1),
                K_PGUP => self.muovi(-(self.viste() as i32)),
                K_PGDN => self.muovi(self.viste() as i32),
                K_HOME => self.muovi(i32::MIN / 2),
                K_END => self.muovi(i32::MAX / 2),
                13 | K_RIGHT => self.entra(),
                8 | K_LEFT => self.su(),
                _ if k == K_MENU | M_APRI => self.apri_file(),
                _ if k == K_MENU | M_ESTRAI => self.estrai(out, false),
                _ if k == K_MENU | M_TUTTO || k == K_CTRL | 'e' as u32 => self.estrai(out, true),
                _ if k == K_MENU | M_SU => self.su(),
                _ => {}
            },
            Modo::Comprimi => match k {
                13 => self.comprimi(out),
                K_LEFT => self.formato = self.formato.saturating_sub(1),
                K_RIGHT => self.formato = (self.formato + 1).min(2),
                _ => _ = self.testo(k),
            },
            Modo::Vuoto => {}
        }
    }

    fn clic(&mut self, out: &mut Out, x: i32, y: i32) {
        match self.modo {
            Modo::Sfoglia if !self.serve => {
                let w = self.w;
                if y < CIMA {
                    if (12..48).contains(&y) && x < 52 {
                        self.su();
                    } else if x >= w - 132 {
                        self.estrai(out, true);
                    } else if x >= w - 252 {
                        self.estrai(out, false);
                    } else if x >= w - 352 {
                        self.apri_file();
                    }
                } else {
                    let i = self.giu + ((y - CIMA) / RIGA) as usize;
                    if i < self.righe.len() {
                        // Il secondo clic sulla stessa riga apre.
                        if i == self.scelta && self.avviso.is_empty() {
                            self.entra();
                        } else {
                            self.scelta = i;
                            self.avviso.clear();
                        }
                    }
                }
            }
            Modo::Comprimi => {
                let (bx, bw) = colonna(self.w);
                if (96..128).contains(&y) && x >= bx && x < bx + bw {
                    self.formato = ((x - bx) * 3 / bw) as usize;
                } else if (236..268).contains(&y) && x >= bx + bw - 120 && x < bx + bw {
                    self.comprimi(out);
                }
            }
            _ => {}
        }
    }
}

/// La colonna in mezzo della pagina «Comprimi».
fn colonna(w: i32) -> (i32, i32) {
    let bw = (w - 48).clamp(200, 420);
    ((w - bw) / 2, bw)
}

/// Il campo della password: si vedono solo pallini.
fn campo(d: &mut Cmds, r: [u16; 4], p: &str, hint: &[u8]) {
    let punti: String = p.chars().map(|_| '•').collect();
    d.field(r[0], r[1], r[2], r[3], punti.as_bytes(), hint);
}

fn disegna(out: &mut Out, a: &App) {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.sys();
    if a.modo == Modo::Sfoglia && a.arc.is_some() {
        d.menu(b"Archivio");
        d.item(M_APRI as u16, 0, b"Invio", b"Apri");
        d.item(M_ESTRAI as u16, 0, b"", "Estrai la voce scelta".as_bytes());
        d.item(M_TUTTO as u16, 0, b"Ctrl E", b"Estrai tutto");
        d.item(M_SU as u16, a.dove.is_empty() as u8, b"", b"Cartella superiore");
    }
    d.page(a.nome.as_bytes());
    let stato = match &a.arc {
        _ if !a.avviso.is_empty() => a.avviso.clone(),
        Some(x) if a.modo == Modo::Sfoglia => format!("{} voci · {}", x.voci().len(), misura(a.lungo)),
        _ => String::new(),
    };
    d.status(&stato.as_bytes()[..stato.len().min(200)]);
    d.declare(&mut out.reply);
    let (w, h) = (a.w as u16, a.h as u16);
    d.rect(0, 0, w, h, 0, T_WINDOW);
    match a.modo {
        Modo::Vuoto => d.vuoto([0, 0, w, h], S_ARCHIVIO, "Nessun archivio", "Apri un archivio da File, o scegli «Comprimi…» su dei file."),
        Modo::Sfoglia if a.serve => {
            let (bx, bw) = colonna(a.w);
            d.sym((bx + bw / 2 - 16) as u16, 48, 32, S_LUCCHETTO, T_TEXT2);
            d.text(bx as u16, 100, bw as u16, 0, T_TEXT, false, a.avviso.as_bytes());
            campo(&mut d, [bx as u16, 132, bw as u16, 32], &a.password, b"Password");
        }
        Modo::Sfoglia if a.arc.is_none() => d.vuoto([0, 0, w, h], S_ARCHIVIO, "Non si apre", &a.avviso),
        Modo::Sfoglia => {
            if !a.dove.is_empty() {
                d.button_h(12, 12, 36, 32, "‹".as_bytes(), false);
            }
            let dove = a.dove.strip_suffix('/').unwrap_or(&a.nome);
            let dove = &dove[dove.char_indices().rev().nth(40).map_or(0, |c| c.0)..];
            d.text_st(60, 20, 0, 0, T_TEXT, 5, dove.as_bytes());
            d.button(w.saturating_sub(352), 12, 92, b"Apri", false);
            d.button(w.saturating_sub(252), 12, 112, b"Estrai", false);
            d.button(w.saturating_sub(132), 12, 120, b"Estrai tutto", true);
            d.rect(0, CIMA as u16 - 4, w, 1, 0, T_SEP);
            for (k, (i, r)) in a.righe.iter().enumerate().skip(a.giu).take(a.viste()).enumerate() {
                let y = (CIMA + k as i32 * RIGA) as u16;
                let coda = misura(r.size);
                let seg = if r.cartella { S_CARTELLA } else if r.cifrata { S_LUCCHETTO } else { S_FILE };
                d.riga([8, y, w.saturating_sub(16), RIGA as u16 - 2], seg, r.nome.as_bytes(), coda.as_bytes(), i == a.scelta);
            }
        }
        Modo::Comprimi => {
            let (bx, bw) = colonna(a.w);
            let (x, lw) = (bx as u16, bw as u16);
            let tot: u64 = a.cose.iter().map(|c| c.size as u64).sum();
            let quanti = a.cose.iter().filter(|c| !c.cartella).count();
            let che = if quanti == 1 { format!("1 file, {}", misura(tot)) } else { format!("{quanti} file, {}", misura(tot)) };
            d.text(x, 24, lw, 1, T_TEXT, true, b"Nuovo archivio");
            d.text(x, 56, lw, 0, T_TEXT2, false, che.as_bytes());
            d.segments(x, 96, lw, 32, a.formato, &[b"Origami", b"ZIP", b"7z"]);
            let nota: &[u8] = ["Il formato di HaikuOS: piccolo, e ogni file si legge da solo.".as_bytes(), "Si apre ovunque.".as_bytes(), "Il più piccolo per gli altri sistemi.".as_bytes()][a.formato];
            d.text(x, 138, lw, 0, T_TEXT2, false, nota);
            campo(&mut d, [x, 168, lw, 32], &a.password, b"Password (facoltativa)");
            if !a.password.is_empty() {
                d.text(x, 208, lw, 0, T_RED, false, "Senza la password i file sono persi per sempre.".as_bytes());
            }
            d.button((bx + bw - 120) as u16, 236, 120, b"Comprimi", true);
            if !a.avviso.is_empty() {
                d.text_st(x, 284, lw, 0, T_TEXT, 4, a.avviso.as_bytes());
            }
        }
    }
    d.send(&mut out.reply);
}

#[no_mangle]
extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    let mut a = App {
        w: 720,
        h: 460,
        modo: Modo::Vuoto,
        mano: 0,
        nome: String::new(),
        lungo: 0,
        lontano: false,
        dati: Rc::new(Vec::new()),
        arc: None,
        dove: String::new(),
        righe: Vec::new(),
        scelta: 0,
        giu: 0,
        password: String::new(),
        serve: false,
        cose: Vec::new(),
        formato: 0,
        avviso: String::new(),
        chiudi: false,
    };
    call(&WANT, &mut out.reply);
    let mut sporco = true;
    loop {
        if sporco {
            disegna(out, &a);
        }
        if a.chiudi {
            a.chiudi = false;
            chiedi(out, 15, 0, "", 0, &[]);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            sporco = false;
            continue;
        };
        a.tasto(out, k);
        sporco = true;
    }
}

/// La memoria dell'app è fissa: un archivio che non ci sta lo dice, invece di restare muto.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: dopo un panico non gira più altro nell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.rect(0, 0, 4000, 4000, 0, T_WINDOW);
    d.vuoto([0, 0, 720, 400], S_ARCHIVIO, "Non ci sta", "Questo archivio vuole più memoria di quella di Archivi. Chiudi la finestra.");
    d.send(&mut out.reply);
    loop {
        call(&IDLE, &mut out.reply);
    }
}
