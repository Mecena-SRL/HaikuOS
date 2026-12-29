//! Telefoni Android col «Debug USB» acceso (ADB), per il comando `adb` del Terminale. Il protocollo è nel
//! crate `haiku-adb`; qui il cavo e la chiave del computer.
//! **Collegare un telefono non gli dice niente**: ci si presenta solo quando la persona scrive un comando, e
//! il telefono chiede il permesso. La chiave è della persona, nella sua casa cifrata: chi entra dopo non
//! usa i telefoni che ha autorizzato un altro.
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_adb::client::{Client, Fail, Job};
use haiku_adb::rsakey::{rand_core, Key};
use haiku_adb::usb::AdbInterface;
use haiku_desk::adb::{Esito, Ganci, Passo, Telefono};

use crate::timer::now_us;
use crate::usbflow::{Flow, What};
use crate::xhci::{Dev, Event, Hc};

/// File della chiave in `~/Library`.
const FILE: &str = "Adb";
/// Come il telefono chiama questo computer quando chiede il permesso: mai il nome della persona.
const NAME: &str = "haikuos";
/// Senza che si muova niente, e senza che il telefono stia chiedendo il permesso: non risponde.
const SILENT_US: u64 = 20_000_000;
/// Memoria che deve restare libera dopo aver preso un file.
const SPARE: usize = 32 << 20;

/// La chiave di chi è entrato (PKCS#8): senza un disco vale per la sessione, anche staccando il cavo.
static mut SESSION: Option<Vec<u8>> = None;

fn session() -> &'static mut Option<Vec<u8>> {
    // SAFETY: solo dal core 0, come l'ingresso.
    unsafe { &mut *core::ptr::addr_of_mut!(SESSION) }
}

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

/// La casualità del kernel, per il crate `rsa`.
#[derive(Clone)]
pub struct Rng;

impl rand_core::RngCore for Rng {
    fn next_u32(&mut self) -> u32 {
        crate::rng::u64() as u32
    }
    fn next_u64(&mut self) -> u64 {
        crate::rng::u64()
    }
    fn fill_bytes(&mut self, b: &mut [u8]) {
        crate::rng::fill(b);
    }
    fn try_fill_bytes(&mut self, b: &mut [u8]) -> Result<(), rand_core::Error> {
        crate::rng::fill(b);
        Ok(())
    }
}

impl rand_core::CryptoRng for Rng {}

/// Un telefono attaccato.
pub struct Phone {
    pub slot: u8,
    pub port: usize,
    /// Il dispositivo, se non lo tiene già la fotocamera (`usbptp`): foto e comandi stanno sullo stesso cavo.
    pub own: Option<Dev>,
    id: u32,
    name: String,
    flow: Flow,
    client: Client<Option<Key<Rng>>>,
    /// Quello che è in viaggio era lungo un numero intero di pacchetti: dopo ne va uno vuoto, come fa adb.
    zero: bool,
    /// Lavoro che aspetta la chiave, da quando.
    waiting: Option<(Job, u64)>,
    /// Quando si è mosso qualcosa.
    seen: u64,
    /// Il canale non va più, finché non si ricollega il cavo.
    broken: bool,
}

/// Prepara il canale di un dispositivo già configurato. Non manda niente.
pub fn open(hc: &mut Hc, d: &mut Dev, f: AdbInterface, name: &str) -> Option<Phone> {
    let mut flow = Flow::new(&hc.pool, (f.bulk_in, f.max_packet_in), (f.bulk_out, f.max_packet_out)).filter(|_| f.alt == 0)?;
    if !flow.open(hc, d) {
        let _ = writeln!(Out, "[adb] il canale non si apre");
        return None;
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
    let _ = writeln!(Out, "[adb] \"{name}\": debug USB acceso");
    static NEXT: AtomicU32 = AtomicU32::new(1);
    Some(Phone { slot: d.slot, port: d.port, own: None, id: NEXT.fetch_add(1, Relaxed), name, flow, client: Client::new(None), zero: false, waiting: None, seen: 0, broken: false })
}

impl Phone {
    pub fn mine(&self, e: &Event) -> bool {
        e.slot() == self.slot && self.flow.mine(e)
    }

    /// Manda quello che c'è da mandare.
    fn push(&mut self, hc: &Hc) {
        if self.flow.busy() || self.broken {
            return;
        }
        if core::mem::take(&mut self.zero) {
            return self.flow.send(hc, self.slot, &[]);
        }
        if let Some(b) = self.client.next() {
            // Un messaggio sta sempre in un invio: `MAX_DATA` è la misura del buffer.
            self.zero = b.len() % self.flow.room().1 == 0;
            self.flow.send(hc, self.slot, &b);
        }
    }

    /// Un trasferimento finito.
    pub fn event(&mut self, hc: &Hc, e: &Event) {
        let mut rx = Vec::new();
        match self.flow.event(hc, self.slot, e, &mut rx) {
            What::Other => return,
            What::Failed(code) => {
                let _ = writeln!(Out, "[adb] trasferimento fallito, codice {code}");
                self.broken = true;
            }
            What::Sent(_) => {}
            What::Got => {
                if self.client.input(&rx).is_err() {
                    let _ = writeln!(Out, "[adb] risposta senza senso");
                    self.broken = true;
                }
            }
        }
        self.seen = now_us();
        self.push(hc);
    }

    /// Ogni giro della scrivania.
    pub fn tick(&mut self, hc: &Hc, now: u64) {
        // Un giro dopo, così la scritta «Preparo la chiave» si vede.
        if self.waiting.as_ref().is_none_or(|w| now < w.1 + 100_000) {
            return;
        }
        let Some((job, _)) = self.waiting.take() else { return };
        if self.client.signer().is_none() {
            let old = session().clone().or_else(|| crate::kfs::library_read(FILE)).and_then(|b| Key::from_bytes(&b, Rng, NAME));
            let key = old.or_else(|| {
                let k = Key::generate(Rng, NAME)?;
                *session() = k.to_bytes();
                let kept = session().as_ref().is_some_and(|b| crate::kfs::library_write(FILE, b));
                let _ = writeln!(Out, "[adb] chiave nuova in {} ms, {}", (now_us() - now) / 1000, if kept { "salvata" } else { "solo per questa sessione" });
                Some(k)
            });
            self.client.reset(key);
        }
        self.begin(hc, job);
    }

    fn begin(&mut self, hc: &Hc, job: Job) {
        self.client.start(job, crate::mem::heap_free().saturating_sub(SPARE) / 3);
        self.seen = now_us();
        self.push(hc);
    }

    fn start(&mut self, hc: &Hc, job: Job) -> bool {
        if self.waiting.is_some() || self.broken {
            return false;
        }
        if self.client.signer().is_none() {
            self.waiting = Some((job, now_us()));
        } else {
            self.begin(hc, job);
        }
        true
    }

    fn step(&mut self) -> Passo {
        if let Some(r) = self.client.end() {
            return Passo::Fatto(match r {
                Ok(o) => Ok(Esito { uscita: o.out, errori: o.err, codice: o.code }),
                Err(Fail::Phone(s)) => Err(s),
                Err(Fail::TooBig) => Err("non sta in memoria".into()),
                Err(Fail::Name) => Err("nome o comando non valido".into()),
                Err(Fail::Broken) => Err("il telefono ha interrotto".into()),
            });
        }
        if self.broken {
            return Passo::Fatto(Err("il telefono non risponde: stacca e riattacca il cavo".into()));
        }
        if self.waiting.is_some() {
            return Passo::Chiave;
        }
        if self.client.asked() {
            return Passo::Consenso;
        }
        if now_us() > self.seen + SILENT_US {
            self.client.stop();
            return Passo::Fatto(Err("il telefono non risponde".into()));
        }
        Passo::Fa(self.client.moved())
    }

    fn stop(&mut self, hc: &Hc) {
        self.waiting = None;
        self.client.stop();
        self.push(hc);
    }

    fn seen(&self) -> Telefono {
        Telefono { id: self.id, nome: self.name.clone(), collegato: self.client.online(), da_autorizzare: self.client.asked() }
    }
}

/// Cambia la persona: le chiavi e i permessi di prima non valgono più.
pub fn reset() {
    *session() = None;
    crate::usbhid::phones(|hc, p| {
        p.waiting = None;
        p.client.reset(None);
        p.push(hc);
    });
}

/// I telefoni per la scrivania.
pub fn hooks() -> Ganci {
    fn with<R>(id: u32, f: impl FnOnce(&mut Hc, &mut Phone) -> R) -> Option<R> {
        let (mut f, mut r) = (Some(f), None);
        crate::usbhid::phones(|hc, p| {
            if p.id == id {
                r = f.take().map(|f| f(hc, p));
            }
        });
        r
    }
    Ganci {
        elenco: || {
            let mut v = Vec::new();
            crate::usbhid::phones(|_, p| v.push(p.seen()));
            v
        },
        avvia: |id, job| with(id, |hc, p| p.start(hc, job)).unwrap_or(false),
        passo: |id| with(id, |_, p| p.step()).unwrap_or(Passo::Fatto(Err("il telefono si è staccato".into()))),
        ferma: |id| {
            let _ = with(id, |hc, p| p.stop(hc));
        },
    }
}
