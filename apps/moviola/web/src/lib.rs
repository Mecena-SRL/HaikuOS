//! Il guscio di Moviola in una pagina web. Gira in un lavoratore (`pagina/lavora.js`), che gli dà mano, tasti e file e prende
//! pixel e suono: qui dentro non c'è niente del programma. I testi e i byte passano da un appoggio (`appoggio`).
use haiku_app_moviola::{materiale::Arrivo, pellicola::File, Modi, Moviola, Uscita};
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
/// Torna 1 se è (diventato) una ripresa, 2 se era un progetto, 0 se non si è potuto aprire.
#[no_mangle]
pub extern "C" fn arriva(id: u32, lungo: f64, n: usize, ritrova: u32) -> u32 {
    let nome = testo(n);
    let f = Rc::new(Foglio { id, lungo: lungo as u64, blocchi: RefCell::default() });
    con(|g| {
        if ritrova != 0 {
            return g.m.ritrova_file(&nome, f) as u32;
        }
        match g.m.arriva_file(&nome, f) {
            Arrivo::Ripresa(_) => 1,
            Arrivo::Progetto => 2,
            Arrivo::No => 0,
        }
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
