//! Il guscio di Moviola in una pagina web. Gira in un lavoratore (`pagina/lavora.js`), che gli dà mano, tasti e file e prende
//! pixel e suono: qui dentro non c'è niente del programma. I testi e i byte passano da un appoggio (`appoggio`).
use haiku_app_moviola::{
    materiale::{e_progetto, Arrivo},
    pellicola::{File, Scheda},
    Modi, Moviola, Uscita,
};
use haiku_moviola::film::Ripresa;
use prisma::{
    container::{Codec, Track},
    Error, Image,
};
use std::{cell::RefCell, rc::Rc};

#[link(wasm_import_module = "guscio")]
extern "C" {
    fn leggi(file: u32, da: f64, b: *mut u8, n: usize) -> usize;
    fn ora() -> f64;
    fn scegli();
    fn salva(nome: *const u8, quanto: usize, b: *const u8, n: usize);
    fn zitto();
    fn aggiungi(carta: u32, b: *const u8, n: usize);
    fn riscrivi(carta: u32, b: *const u8, n: usize);
    fn grida(s: *const u8, n: usize);
    fn film(n: usize);

    fn scheda_apri(codec: *const u8, quanto: usize, dati: *const u8, n: usize, w: u32, h: u32) -> i32;
    fn scheda_chiudi(s: i32);
    fn scheda_riparti(s: i32, w: u32, h: u32);
    fn scheda_posto(s: i32) -> u32;
    fn scheda_dai(s: i32, n: u32, serve: u32, b: *const u8, quanti: usize);
    fn scheda_svuota(s: i32, subito: u32) -> u32;
    fn scheda_esce(s: i32) -> i32;
    fn scheda_immagine(s: i32, n: u32, w: u32, h: u32, px: *mut u32);
    fn scheda_butta(s: i32, n: u32);
}

struct Guscio {
    m: Moviola,
    /// I rettangoli cambiati, in RGBA e uno dopo l'altro; e dove vanno: x, y, larghezza, altezza di ognuno.
    rgba: Vec<u32>,
    dove: Vec<i32>,
    suono: Vec<f32>,
}

thread_local! {
    static GUSCIO: RefCell<Option<Guscio>> = const { RefCell::new(None) };
    static APPOGGIO: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn con<T: Default>(f: impl FnOnce(&mut Guscio) -> T) -> T {
    GUSCIO.with_borrow_mut(|g| g.as_mut().map(f).unwrap_or_default())
}
fn appoggiati(n: usize) -> Vec<u8> {
    APPOGGIO.with_borrow(|b| b[..n.min(b.len())].to_vec())
}
fn testo(n: usize) -> String {
    String::from_utf8_lossy(&appoggiati(n)).into_owned()
}

/// Un file del computer: il lavoratore lo legge a pezzi. Si tengono gli ultimi blocchi, perché chi decodifica chiede poco per volta.
struct Foglio {
    id: u32,
    lungo: u64,
    blocchi: RefCell<Vec<(u64, Vec<u8>)>>,
}
const BLOCCO: usize = 512 << 10;
impl File for Foglio {
    fn lungo(&self) -> u64 {
        self.lungo
    }
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize {
        let mut fatti = 0;
        while fatti < b.len() && da + (fatti as u64) < self.lungo {
            let q = da + fatti as u64;
            let (k, i) = (q / BLOCCO as u64, (q % BLOCCO as u64) as usize);
            let mut v = self.blocchi.borrow_mut();
            let blocco = match v.iter().position(|x| x.0 == k) {
                Some(i) => v.remove(i),
                None => {
                    let mut c = vec![0; BLOCCO];
                    let n = unsafe { leggi(self.id, (k * BLOCCO as u64) as f64, c.as_mut_ptr(), BLOCCO) };
                    c.truncate(n);
                    v.truncate(7);
                    (k, c)
                }
            };
            v.insert(0, blocco);
            let c = &v[0].1;
            let n = c.len().saturating_sub(i).min(b.len() - fatti);
            if n == 0 {
                break;
            }
            b[fatti..fatti + n].copy_from_slice(&c[i..i + n]);
            fatti += n;
        }
        fatti
    }
}

/// La scheda video del computer, attraverso il browser (`scheda` in `lavora.js`).
struct Video(i32);
impl Scheda for Video {
    fn riparti(&mut self, m: (u32, u32)) {
        unsafe { scheda_riparti(self.0, m.0, m.1) }
    }
    fn posto(&self) -> bool {
        unsafe { scheda_posto(self.0) != 0 }
    }
    fn dai(&mut self, n: usize, serve: bool, b: &[u8]) {
        unsafe { scheda_dai(self.0, n as u32, serve as u32, b.as_ptr(), b.len()) }
    }
    fn svuota(&mut self, subito: bool) -> bool {
        unsafe { scheda_svuota(self.0, subito as u32) != 0 }
    }
    fn esce(&mut self) -> prisma::Result<Option<(usize, bool)>> {
        match unsafe { scheda_esce(self.0) } {
            -1 => Ok(None),
            -2 => Err(Error::Eof),
            -3 => Err(Error::Unsupported),
            -4 => Ok(Some((usize::MAX, false))),
            n => Ok(Some((n as usize, true))),
        }
    }
    fn immagine(&mut self, n: usize, m: (u32, u32)) -> Image {
        let mut i = Image::new(m.0, m.1);
        unsafe { scheda_immagine(self.0, n as u32, m.0, m.1, i.px.as_mut_ptr()) };
        i.px.iter_mut().for_each(|p| *p = 0xFF00_0000 | (*p & 0xFF) << 16 | *p & 0xFF00 | *p >> 16 & 0xFF);
        i
    }
    fn butta(&mut self, n: usize) {
        unsafe { scheda_butta(self.0, n as u32) }
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        unsafe { scheda_chiudi(self.0) }
    }
}
/// La scheda prende ciò che non sappiamo leggere e ciò che per noi è grande.
fn scheda(t: &Track, difficile: bool) -> Option<Box<dyn Scheda>> {
    let c = &t.codec_private[..];
    let b = |i: usize| c.get(i).copied().unwrap_or(0);
    // Il nome del formato come lo vuole il browser, e se lo sappiamo leggere anche noi.
    let (nome, nostro) = match t.codec {
        Codec::H264 => (format!("avc1.{:02x}{:02x}{:02x}", b(1), b(2), b(3)), matches!(b(1), 66 | 77 | 100)),
        Codec::H265 => {
            let simili = c.get(2..6).map_or(0, |x| u32::from_be_bytes(x.try_into().unwrap())).reverse_bits();
            let mut s = format!("hvc1.{}{}.{simili:x}.{}{}", ["", "A", "B", "C"][b(1) as usize >> 6], b(1) & 31, if b(1) & 32 != 0 { 'H' } else { 'L' }, b(12));
            let vincoli = c.get(6..12).unwrap_or(&[]);
            vincoli[..vincoli.iter().rposition(|x| *x != 0).map_or(0, |i| i + 1)].iter().for_each(|x| s += &format!(".{x:X}"));
            (s, false)
        }
        // In un MP4 profilo, livello e bit stanno dopo la versione.
        Codec::Vp9 if c.len() >= 8 => (format!("vp09.{:02}.{:02}.{:02}", b(4), b(5), b(6) >> 4), b(4) == 0),
        Codec::Vp9 => ("vp09.00.51.08".into(), true),
        Codec::Av1 if c.len() >= 4 => {
            let bit = [8, 10, 12][((b(2) >> 6 & 1) + (b(2) >> 5 & 1)) as usize];
            (format!("av01.{}.{:02}{}.{bit:02}", b(1) >> 5, b(1) & 31, if b(2) >> 7 != 0 { 'H' } else { 'M' }), true)
        }
        _ => return None,
    };
    if nostro && !difficile && t.w * t.h <= 1280 * 720 {
        return None;
    }
    // I pacchetti di H.264 e H.265 si capiscono solo coi dati che stanno a parte.
    let dati = if matches!(t.codec, Codec::H264 | Codec::H265) { c } else { &[] };
    let s = unsafe { scheda_apri(nome.as_ptr(), nome.len(), dati.as_ptr(), dati.len(), t.w, t.h) };
    (s >= 0).then(|| Box::new(Video(s)) as _)
}

/// Una copia del diario: sta tutta in memoria, e ogni aggiunta va anche nel deposito della pagina.
struct Carta(u32, Vec<u8>);
impl haiku_moviola::diario::Carta for Carta {
    fn lunga(&mut self) -> u64 {
        self.1.len() as u64
    }
    fn leggi(&mut self, da: u64, n: usize) -> Vec<u8> {
        haiku_moviola::diario::Carta::leggi(&mut self.1, da, n)
    }
    fn aggiungi(&mut self, b: &[u8]) -> bool {
        unsafe { aggiungi(self.0, b.as_ptr(), b.len()) };
        self.1.aggiungi(b)
    }
    fn taglia(&mut self, n: u64) -> bool {
        let fatto = self.1.taglia(n);
        unsafe { riscrivi(self.0, self.1.as_ptr(), self.1.len()) };
        fatto
    }
}

/// Posto per `n` byte da scambiare.
#[no_mangle]
pub extern "C" fn appoggio(n: usize) -> *mut u8 {
    APPOGGIO.with_borrow_mut(|b| {
        b.resize(n.max(b.len()), 0);
        b.as_mut_ptr()
    })
}

/// Apre il film delle due copie, `a` e `b` byte di seguito nell'appoggio, o ne comincia uno.
#[no_mangle]
pub extern "C" fn apri(a: usize, b: usize, data: f64, mac: u32) {
    std::panic::set_hook(Box::new(|e| {
        let s = e.to_string();
        unsafe { grida(s.as_ptr(), s.len()) }
    }));
    let v = appoggiati(a + b);
    let mut m = Moviola::nuova(vec![Box::new(Carta(0, v[..a].to_vec())), Box::new(Carta(1, v[a..].to_vec()))], data as u64);
    m.mac = mac != 0;
    m.schede(Rc::new(scheda));
    GUSCIO.set(Some(Guscio { m, rgba: vec![], dove: vec![], suono: vec![] }));
}
#[no_mangle]
pub extern "C" fn data(secondi: f64) {
    con(|g| g.m.data = secondi as u64)
}
#[no_mangle]
pub extern "C" fn misura(w: i32, h: i32, s: i32) {
    con(|g| g.m.misura(w, h, s))
}

fn modi(m: u32) -> Modi {
    Modi { maiusc: m & 1 != 0, ctrl: m & 2 != 0, alt: m & 4 != 0 }
}
#[no_mangle]
pub extern "C" fn mosso(x: i32, y: i32, m: u32) {
    con(|g| g.m.mosso(x, y, modi(m)))
}
#[no_mangle]
pub extern "C" fn fuori() {
    con(|g| g.m.fuori())
}
#[no_mangle]
pub extern "C" fn giu(x: i32, y: i32, clic: u32, destro: u32, m: u32) {
    con(|g| g.m.giu(x, y, clic, destro != 0, modi(m)))
}
#[no_mangle]
pub extern "C" fn su() {
    con(|g| g.m.su())
}
#[no_mangle]
pub extern "C" fn rotella(dx: f32, dy: f32, m: u32) {
    con(|g| g.m.rotella(dx, dy, modi(m)))
}
/// Un tasto (`n` byte di nome). Se non era un comando, si scrive ciò che dice.
#[no_mangle]
pub extern "C" fn tasto(n: usize) -> u32 {
    let t = testo(n);
    con(|g| g.m.tasto(&t)) as u32
}
#[no_mangle]
pub extern "C" fn scrive(n: usize) -> u32 {
    let t = testo(n);
    con(|g| g.m.scrive(&t)) as u32
}

/// Arriva il file `id`, lungo `lungo`, che si chiama come gli `n` byte dell'appoggio. `ritrova`: solo se una ripresa lo aspetta.
/// Torna il numero della ripresa, lo stesso ma negativo se aspettava quel file, -1 se era un progetto, 0 se non si è potuto aprire.
#[no_mangle]
pub extern "C" fn arriva(id: u32, lungo: f64, n: usize, ritrova: u32) -> i32 {
    let nome = testo(n);
    let f = Rc::new(Foglio { id, lungo: lungo as u64, blocchi: RefCell::default() });
    con(|g| {
        if ritrova != 0 {
            return g.m.ritrova_file(&nome, f) as i32;
        }
        match g.m.arriva_file(&nome, f) {
            Arrivo::Ripresa(id) => id as i32,
            Arrivo::Ritrovata(id) => -(id as i32),
            Arrivo::Progetto => -1,
            Arrivo::No => 0,
        }
    })
}
/// Le `n` riprese scritte nell'appoggio erano state lasciate cadere in (x, y).
#[no_mangle]
pub extern "C" fn cadono(n: usize, x: i32, y: i32) {
    let v: Vec<u32> = appoggiati(n * 4).chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    con(|g| g.m.cadono(&v, x, y))
}
/// Se il file che si chiama così è un progetto: 1, o 2 se aprirlo qui toglierebbe di mezzo un film già cominciato.
#[no_mangle]
pub extern "C" fn progetto(n: usize) -> u32 {
    let nome = testo(n);
    if e_progetto(&nome) { 1 + con(|g| g.m.film.tutti::<Ripresa>().next().is_some()) as u32 } else { 0 }
}
/// Quante riprese aspettano il loro file.
#[no_mangle]
pub extern "C" fn mancano() -> usize {
    con(|g| g.m.mancano())
}
#[no_mangle]
pub extern "C" fn chiede_i_file() {
    con(|g| {
        g.m.chiede_i_file();
        g.m.ridisegna();
    })
}
/// Monta il film di prova, coi suoi file già arrivati.
#[no_mangle]
pub extern "C" fn prova() {
    con(|g| g.m.monta_prova())
}
/// La riga in fondo dice gli `n` byte dell'appoggio.
#[no_mangle]
pub extern "C" fn dice(n: usize) {
    let t = testo(n);
    con(|g| {
        g.m.dice = t;
        g.m.ridisegna();
    })
}

/// Come si chiama il film e, dopo un a capo, com'è il banco: quanti byte dell'appoggio.
#[no_mangle]
pub extern "C" fn vista() -> usize {
    let s = con(|g| format!("{}\n{}", g.m.film.titolo().nome, g.m.vista()));
    let p = appoggio(s.len());
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len()) };
    s.len()
}
#[no_mangle]
pub extern "C" fn riprendi(n: usize) {
    let t = testo(n);
    con(|g| g.m.riprendi(&t))
}
/// I nomi degli altri film, uno per riga.
#[no_mangle]
pub extern "C" fn altri(n: usize) {
    let t = testo(n);
    con(|g| g.m.altri = t.lines().map(Into::into).collect())
}

#[no_mangle]
pub extern "C" fn ridisegna() {
    con(|g| g.m.ridisegna())
}
#[no_mangle]
pub extern "C" fn in_moto() -> u32 {
    con(|g| g.m.in_moto()) as u32
}

/// Lavora per `ms` al massimo. Vero se c'è altro da fare.
#[no_mangle]
pub extern "C" fn giro(coda: f64, ms: f64) -> u32 {
    let adesso = unsafe { ora() };
    con(|g| {
        let ancora = g.m.giro(adesso, coda.max(0.0) as usize, &|| unsafe { ora() } - adesso >= ms);
        for u in g.m.uscite.drain(..) {
            unsafe {
                match u {
                    Uscita::Scegli => scegli(),
                    Uscita::Salva(nome, b) => salva(nome.as_ptr(), nome.len(), b.as_ptr(), b.len()),
                    Uscita::Zitto => zitto(),
                    Uscita::Film(n) => film(n),
                }
            }
        }
        ancora as u32
    })
}
/// Disegna ciò che è cambiato. Dice quanti rettangoli: dove sono in `dove`, i loro pixel in `pixel`.
#[no_mangle]
pub extern "C" fn disegna() -> usize {
    con(|g| {
        g.rgba.clear();
        g.dove.clear();
        for r in g.m.disegna() {
            g.dove.extend([r.x, r.y, r.w, r.h]);
            for y in r.y..r.b() {
                let i = (y * g.m.largo + r.x) as usize;
                g.rgba.extend(g.m.px[i..i + r.w as usize].iter().map(|p| 0xFF00_0000 | p >> 16 & 0xFF | p & 0xFF00 | (p & 0xFF) << 16));
            }
        }
        g.dove.len() / 4
    })
}
#[no_mangle]
pub extern "C" fn dove() -> *const i32 {
    con(|g| g.dove.as_ptr() as usize) as *const i32
}
#[no_mangle]
pub extern "C" fn pixel() -> *const u32 {
    con(|g| g.rgba.as_ptr() as usize) as *const u32
}
/// `n` campioni di suono, sinistra e destra alternati; niente se il film è fermo.
#[no_mangle]
pub extern "C" fn suono(n: usize) -> *const f32 {
    con(|g| {
        g.suono.resize(n * 2, 0.0);
        if g.m.suono(&mut g.suono) { g.suono.as_ptr() as usize } else { 0 }
    }) as *const f32
}
/// Il puntatore: 0 freccia, 1 mano, 2 lati, 3 alto, 4 taglia, 5 testo.
#[no_mangle]
pub extern "C" fn puntatore() -> u32 {
    con(|g| ["freccia", "mano", "lati", "alto", "taglia", "testo"].iter().position(|x| *x == g.m.puntatore()).unwrap_or(0) as u32)
}
