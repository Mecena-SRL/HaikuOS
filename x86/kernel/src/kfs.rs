//! Kintsugi, il file system di sistema di HaikuOS, nel kernel.
//!
//! - I driver dei dischi registrano i loro dispositivi a blocchi con [`register`] (ATA, AHCI,
//!   NVMe: basta implementare `kintsugi::BlockDevice`). Il disco ATA slave si registra da solo.
//! - [`boot`] monta tutti i dischi registrati come un unico pool (mirror, RAID, tiering
//!   SSD/HDD: vedi `docs/kintsugi.md`). Se non c'è un pool lo crea, ma **solo** sui dischi
//!   vuoti: un disco con dati sconosciuti non viene mai formattato.
//! - Il resto del sistema legge e scrive file con [`read`], [`write`], [`documents`].
//!
//! Il kernel ha un solo thread: lo stato è una variabile statica usata solo da qui.

use crate::usbvol;
use crate::atadisk::{classify, AtaDisk, BlkDisk, Place, Raw, Role};
use crate::carta::{self, name_ok as carta_name, CARTA, CARTA_MAX};
use crate::{blkdev, misure, rtc, timer};
use haiku_desk::servizio::{Modo, Servizio};
use kintsugi::service::Mode;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use sysapps::vfs::{Vfs, ROOT};
use alloc::vec::Vec;
use kintsugi::plan::{Plan, Planned};
use kintsugi::dev::DevError;
use kintsugi::acl;
use kintsugi::part::{self, Slice};
use kintsugi::{BlockDevice, DsId, Error, Pool, BS};
use haiku_desk::app::{Home, HomeOp};
use haiku_desk::apps::diapason::{consegna, nastri, suoni};
use core::cell::{Cell, RefCell};
use haiku_cushion::files::{Item, Stat, Store, What};
use alloc::rc::Rc;
use core::sync::atomic::{AtomicU32, Ordering};

/// Cartella dei documenti dell'utente mostrata nel file manager.
pub const DOCS: &str = "/documenti";
pub const PREFS: &str = "/sistema/impostazioni";
/// Testo massimo per documento passato alla scrivania.
const DOC_MAX: usize = 8192;

/// Bus del disco (per l'app Dischi).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bus {
    Ide,
    Ahci,
    Nvme,
    Sd,
    Emmc,
}

/// Un disco noto al file system di sistema, condiviso con l'app Dischi.
pub struct Entry {
    pub name: String,
    pub model: String,
    pub bus: Bus,
    pub dev: part::Shared,
    /// GUID delle partizioni usate dal pool di sistema (protette).
    pub protected: Vec<[u8; 16]>,
    /// Il pool di sistema occupa il disco intero.
    pub busy: bool,
    /// Disco di avvio (IDE master fuori dalla chiavetta live): Dischi lo mostra in sola lettura,
    /// il pool non lo usa mai.
    pub boot: bool,
    /// Non risponde più (fuori dal pool a sistema acceso): non si interroga.
    pub dead: bool,
    /// Collegato a caldo da fuori: mai scelto da solo per il pool o per gli aggiornamenti.
    pub external: bool,
    /// Esterno, ma è quello da cui il sistema è partito: si usa come uno interno.
    pub system: bool,
    /// Il disco del driver, per leggerne la salute (NVMe, AHCI).
    raw: Option<Raw>,
    /// Ultima salute letta (vedi [`housekeeping`]).
    pub smart: Option<Smart>,
}


struct Pending {
    boot: bool,
    raw: Option<Raw>,
    name: &'static str,
    model: String,
    bus: Bus,
    dev: Box<dyn BlockDevice>,
}

/// Lavoro in sottofondo sul pool.
#[derive(Clone, Copy, PartialEq)]
enum Work {
    /// Verifica, chiesta da Dischi o programmata.
    Check { asked: bool },
    /// Il disco `n` si ricostruisce (sostituito, o entrato dalla scorta).
    Replace(usize),
    /// Il disco `n` esce dal pool.
    Remove(usize),
    /// Controllo dei soli alberi dopo l'avvio: si dice solo se manca qualcosa.
    Trees,
    /// Dati freddi sull'HDD, o spazio libero da compattare: solo a sistema fermo, cede il posto a ogni altro.
    Tidy,
    /// Un volume cambia protezione. `check`: la verifica che ha interrotto (`asked`), da rifare dopo.
    Protect { check: Option<bool> },
    /// Un disco è tornato, o la ricostruzione era a metà allo spegnimento.
    CatchUp,
}

struct State {
    pool: Option<Pool>,
    relitto: Option<Rc<RefCell<Relitto>>>,
    fs: DsId,
    fresh: bool,
    pending: Vec<Pending>,
    disks: Vec<Entry>,
    /// Per ogni dispositivo del pool (stesso indice di `Pool::devices`): disco e partizione.
    members: Vec<Option<Place>>,
    /// Dischi sostituiti che il pool legge ancora (`Pool::retired`): restano suoi finché servono.
    olds: Vec<Place>,
    /// Nome leggibile di ogni dispositivo del pool: si calcola una volta, un disco rotto non si legge.
    labels: Vec<String>,
    /// Dischi del pool già segnalati come mancanti.
    gone: Vec<usize>,
    /// Il giro sul pool in corso (`Pool::pass_step`): cosa dire alla fine.
    work: Option<Work>,
    /// Sostituzioni con la scorta non riuscite (disco, scorta): non si ritenta da sole.
    tried: Vec<(usize, usize)>,
    /// Avvisi per la persona, da mostrare sulla scrivania: titolo e testo.
    alerts: Vec<(String, String)>,
    /// Casa aperta dell'utente della sessione (`/Users/<nome>`).
    home: Option<String>,
    /// I brani di casa che la scrivania conosce (`musica_numero`).
    brani: Vec<String>,
    /// Le foto di casa che la scrivania conosce (`photo_files`).
    foto: Vec<String>,
    /// Gli altri file di casa che la scrivania conosce (percorsi veri).
    segui: Vec<String>,
    /// La ricerca in corso fra i file cancellati: il suo numero e, per una condivisione, la cartella.
    caccia: Option<(u64, kintsugi::Hunt, Option<String>)>,
    cacce: u64,
    files: kintsugi::service::Files,
}

static mut STATE: State = State { pool: None, relitto: None, fs: 0, fresh: false, pending: Vec::new(), disks: Vec::new(), members: Vec::new(), olds: Vec::new(), labels: Vec::new(), gone: Vec::new(), work: None, tried: Vec::new(), alerts: Vec::new(), home: None, brani: Vec::new(), foto: Vec::new(), segui: Vec::new(), caccia: None, cacce: 0,
    files: kintsugi::service::Files::new() };

fn st() -> &'static mut State {
    // SAFETY: kernel a thread singolo, nessuna interruzione usa questo stato.
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

/// Registra un disco per il file system di sistema (da chiamare prima di [`boot`]).
pub fn register(name: &'static str, model: String, bus: Bus, dev: Box<dyn BlockDevice>) {
    st().pending.push(Pending { boot: false, raw: None, name, model, bus, dev });
}

/// Un disco intero con dentro un volume ext, tolto a Kintsugi prima che lo guardi: per la prova di Android.
#[cfg(feature = "android-test")]
pub fn take_ext() -> Option<impl haiku_vol::Disk> {
    struct Raw(Box<dyn BlockDevice>);
    impl haiku_vol::Disk for Raw {
        fn len(&self) -> u64 {
            self.0.blocks() * BS as u64
        }
        fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), haiku_vol::Error> {
            let mut one = alloc::vec![0; BS];
            let mut k = 0;
            while k < buf.len() {
                let (lba, o) = ((off + k as u64) / BS as u64, ((off + k as u64) % BS as u64) as usize);
                // I blocchi interi vanno dritti, fino a 64 KB per volta.
                let whole = ((buf.len() - k) / BS).min(16) * BS;
                let n = if o == 0 && whole > 0 {
                    self.0.read(lba, &mut buf[k..k + whole]).map_err(|_| haiku_vol::Error::Io)?;
                    whole
                } else {
                    self.0.read(lba, &mut one).map_err(|_| haiku_vol::Error::Io)?;
                    let n = (BS - o).min(buf.len() - k);
                    buf[k..k + n].copy_from_slice(&one[o..o + n]);
                    n
                };
                k += n;
            }
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8]) -> Result<(), haiku_vol::Error> {
            Err(haiku_vol::Error::ReadOnly(haiku_vol::Why::NotYet))
        }
        fn flush(&mut self) -> Result<(), haiku_vol::Error> {
            Ok(())
        }
    }
    Some(Raw(Box::new(BlkDisk::new(crate::blkdev::take_ext()?)?)))
}

/// Dischi noti (per l'app Dischi): dispositivo condiviso, partizioni di sistema protette.
pub fn disks() -> &'static [Entry] {
    &st().disks
}

/// Il disco IDE che conta quel che passa, per il Monitor attività: `atadisk.rs` è anche del kernel a 32 bit.
struct Contato(AtaDisk, &'static str);

impl Contato {
    /// `n` byte letti (1) o scritti (2).
    fn conta(&self, i: usize, n: usize) -> misure::Conto {
        misure::disco(self.1)[i].fetch_add(n as u64, core::sync::atomic::Ordering::Relaxed);
        misure::qui(misure::MK_DISCO)
    }
}

impl BlockDevice for Contato {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        let _t = self.conta(1, buf.len());
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        let _t = self.conta(2, buf.len());
        self.0.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        let _t = misure::qui(misure::MK_DISCO);
        self.0.flush()
    }
    fn rotational(&self) -> bool {
        self.0.rotational()
    }
}

fn seed() -> Vec<u8> {
    let (h, m) = rtc::time();
    let mut s = Vec::from(crate::rng::bytes32());
    s.extend_from_slice(&timer::now_us().to_le_bytes());
    s.push(h);
    s.push(m);
    s
}

/// Apre i dischi cifrati del pool. Falso se restano chiusi; in `parola` ciò che li ha aperti.
fn unlock(members: &mut [Option<Box<dyn BlockDevice>>], fo: Option<&crate::fb::Fb>, parola: &mut String) -> bool {
    let Err(e) = kintsugi::velo::unlock(members, None) else { return true };
    // Il disco è chiuso, ma dice in che lingua chiedere.
    if let Some(h) = members.iter_mut().flatten().find_map(|d| d.velo()?.hint()) {
        haiku_desk::sblocco::leggi_indizio(&h);
    }
    kprintln!(&format!("[ok] Kintsugi: dischi cifrati, aspetto la password ({:?})", e));
    // Fin qui la protezione DMA ha funzionato: chi spegne davanti alla password non deve farla passare per guasta.
    crate::update::started();
    crate::desk::unlock(fo, None, &mut |s| {
        // Una chiave di recupero si può scrivere come viene.
        let key = haiku_accounts::recovery::normalize(s);
        for s in [Some(s), key.as_deref()].into_iter().flatten() {
            match kintsugi::velo::unlock(members, Some(s.as_bytes())) {
                Ok(()) => {
                    *parola = s.into();
                    return true;
                }
                Err(Error::BadKey) => {}
                Err(e) => kprintln!(&format!("[errore] Kintsugi: dischi cifrati: {:?}", e)),
            }
        }
        kprintln!("[avviso] Kintsugi: password dei dischi sbagliata");
        false
    })
}

/// Monta il pool di sistema dai dispositivi che ne fanno parte. Se non c'è, lo crea su **un**
/// solo dispositivo vuoto (gli altri si aggiungono dall'app Dischi, scegliendo la ridondanza).
/// Dischi o partizioni con dati sconosciuti non vengono mai scritti. Se i dischi sono cifrati chiede la password
/// (sullo schermo `fo`, o sulla seriale se non c'è).
pub fn boot(fo: Option<&crate::fb::Fb>) {
    let live = crate::mem::live();
    // Il primo disco IDE è di avvio solo se è quello di `mkimage.py`: dalla chiavetta live, o installato, è uno qualunque.
    if let Some(d) = AtaDisk::probe(false) {
        let model = d.model.clone();
        st().pending.push(Pending { boot: !live && crate::fs::superblock(&mut [0; 512]), raw: None, name: "ide0", model, bus: Bus::Ide, dev: Box::new(Contato(d, "ide0")) });
    }
    if let Some(d) = AtaDisk::probe(true) {
        let model = d.model.clone();
        register("ide1", model, Bus::Ide, Box::new(Contato(d, "ide1")));
    }
    for (name, dev) in blkdev::take_for_fs() {
        let model = String::from(dev.info().model.as_str().trim());
        let bus = match dev.info().kind {
            haiku_blk::Kind::Nvme => Bus::Nvme,
            haiku_blk::Kind::Sd => Bus::Sd,
            haiku_blk::Kind::Emmc => Bus::Emmc,
            _ => Bus::Ahci,
        };
        match BlkDisk::new(dev) {
            Some(mut b) => {
                if crate::mem::big_heap() {
                    b.max = 4 << 20;
                }
                st().pending.push(Pending { boot: false, raw: Some(b.dev.clone()), name: Box::leak(name.into_boxed_str()), model, bus, dev: Box::new(b) });
            }
            None => kprintln!(&format!("[avviso] Kintsugi: {} ha settori non adatti, ignorato", name)),
        }
    }
    let s = st();
    // Quelli esterni già arrivati (`pcie::settle`) vanno in coda agli interni.
    let outside = core::mem::take(&mut s.disks);
    for p in core::mem::take(&mut s.pending) {
        let dev: part::Shared = Rc::new(RefCell::new(p.dev));
        s.disks.push(Entry { name: String::from(p.name), model: p.model, bus: p.bus, dev, protected: Vec::new(), busy: p.boot, boot: p.boot, dead: false, external: false, system: false, raw: p.raw, smart: None });
    }
    s.disks.extend(outside);
    if s.disks.iter().all(|e| e.boot) {
        kprintln!("[avviso] Kintsugi: nessun disco dati");
        return;
    }
    if live {
        kprintln!(&format!("[ok] chiavetta live: {} dischi visti, nessuno montato né scritto", s.disks.len()));
        return;
    }
    let t0 = timer::now_us();
    let mut roles = Vec::new();
    for (i, e) in s.disks.iter().enumerate().filter(|(_, e)| !e.boot && (!e.external || e.system)) {
        classify(i, &e.name, &e.dev, &mut roles);
    }
    // Partiti da un disco esterno che non è arrivato: senza questo, il sistema se ne farebbe uno nuovo su
    // un disco vuoto qualunque.
    if crate::iommu::wanted() && crate::hotdisk::system_part().is_some_and(|g| !s.disks.iter().any(|e| (!e.external || e.system) && has_part(&e.dev, g))) {
        kprintln!("[avviso] Kintsugi: il disco da cui sono partito non c'è: file system di sistema spento, nessun disco toccato");
        s.alerts.push(("Il disco di sistema non si può usare".into(), "È collegato da fuori e non risponde: riavvia e scegli «HaikuOS (senza protezione DMA)»".into()));
        return;
    }
    let names = |want: fn(&Role) -> bool, roles: &[(String, Place, Role)]| roles.iter().filter(|r| want(&r.2)).map(|r| r.0.clone()).collect::<Vec<_>>().join(", ");
    let foreign = names(|r| matches!(r, Role::Foreign), &roles);
    if !foreign.is_empty() {
        kprintln!(&format!("[avviso] Kintsugi: {} con dati sconosciuti, non li tocco", foreign));
    }
    let mut members = Vec::new();
    let mut found = Vec::new();
    let mut blanks = Vec::new();
    for (name, place, r) in roles {
        match r {
            Role::Member(d) => {
                members.push(Some(kintsugi::velo::Veil::wrap(d)));
                found.push((place, name));
            }
            // Una scheda SD vuota è della persona: il pool non ci nasce da solo.
            Role::Blank(_) if s.disks[place.0].bus == Bus::Sd => {}
            Role::Blank(d) => blanks.push((name, place, d)),
            Role::Foreign => {}
        }
    }
    let mut parola = String::new();
    if !unlock(&mut members, fo, &mut parola) {
        // Il pool c'è: i dischi vuoti restano vuoti, non se ne crea un altro.
        kprintln!("[avviso] Kintsugi: dischi cifrati rimasti chiusi: file system di sistema spento");
        return;
    }
    // `Pool::mount` mette ogni disco al posto scritto nel suo superblocco.
    let member_places: Vec<_> = found.into_iter().enumerate().filter_map(|(i, (place, name))| Some((place, part::slot(members[i].as_mut()?.as_mut()).unwrap_or((i, [0; 16])), name))).collect();
    let t0 = timer::now_us();
    let (res, used) = if !members.is_empty() {
        (Pool::mount(members, &seed()).map(|p| (p, false)), member_places)
    } else if let Some((name, place, d)) = blanks.into_iter().next() {
        let r = Pool::format(alloc::vec![d], &seed());
        let guid = r.as_ref().ok().and_then(|p| p.device_guid(0)).unwrap_or_default();
        (r.map(|p| (p, true)), alloc::vec![(place, (0, guid), name)])
    } else {
        kprintln!("[avviso] Kintsugi: nessun pool e nessun disco vuoto: file system di sistema spento");
        return;
    };
    match res.and_then(|(mut p, fresh)| {
        if !p.damaged().is_empty() {
            let names: Vec<String> = p.datasets().into_iter().filter(|i| p.damaged().contains(&i.id)).map(|i| i.name).collect();
            kprintln!(&format!("[errore] Kintsugi: mancano dischi, volumi illeggibili: {}", names.join(", ")));
        }
        if p.replayed > 0 {
            kprintln!(&format!("[ok] Kintsugi: ripresi {} salvataggi dal registro", p.replayed));
        }
        if p.log_lost {
            kprintln!("[errore] Kintsugi: il registro non si riapplica: mancano gli ultimi salvataggi prima dello spegnimento");
        }
        let fs = p.find("root").ok_or(Error::NotFound)?;
        p.mkdir_all(fs, "/sistema")?;
        p.mkdir_all(fs, "/Library")?;
        p.mkdir_all(fs, "/Users")?;
        p.mkdir_all(fs, DOCS)?;
        let boots = match p.read_file(fs, "/sistema/avvii") {
            Ok(b) if b.len() == 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            _ => 0,
        } + 1;
        p.write_file(fs, "/sistema/avvii", &boots.to_le_bytes())?;
        if p.space().1 >= PLAN_MIN && p.lookup(fs, PLAN_FILE).is_err() {
            // Una volta sola: chi le spegne le ritrova spente.
            p.write_file(fs, PLAN_FILE, b"1")?;
            p.set_plan(fs, Some(Plan { hourly: 24, daily: 7, weekly: 4, ..Plan::default() }))?;
        }
        p.sync()?;
        if let Some(n) = p.leaving() {
            // Spento mentre un disco usciva dal pool: si riprende.
            match p.start_pass() {
                Ok(()) => kprintln!(&format!("[ok] Kintsugi: il disco {} stava uscendo dal pool: riprendo in sottofondo", n + 1)),
                Err(e) => kprintln!(&format!("[errore] Kintsugi: il disco {} non può uscire dal pool ({:?})", n + 1, e)),
            }
        } else if p.protecting().is_some() {
            // Spento mentre un volume cambiava protezione: si riprende (e intanto si rimette in pari un
            // disco, se serve).
            match p.start_pass() {
                Ok(()) => kprintln!("[ok] Kintsugi: un volume stava cambiando protezione: riprendo in sottofondo"),
                Err(e) => kprintln!(&format!("[errore] Kintsugi: il volume tiene la protezione di prima ({:?})", e)),
            }
        } else if p.behind() {
            // Un disco era sparito per un po' (cavo, alimentazione) o si stava ricostruendo.
            p.start_pass()?;
            kprintln!("[ok] Kintsugi: un disco del pool è da rimettere in pari: lo faccio in sottofondo");
        } else {
            // Solo gli alberi, a sistema avviato: i dati si controllano quando serve (`housekeeping`).
            p.start_trees()?;
        }
        let gone = p.missing();
        if !gone.is_empty() {
            let l: Vec<String> = gone.iter().map(|i| format!("{}", i + 1)).collect();
            kprintln!(&format!("[avviso] Kintsugi: manca il disco {} del pool: sostituiscilo dall'app Dischi", l.join(", ")));
        }
        Ok((p, fs, fresh, boots))
    }) {
        Ok((mut p, fs, fresh, boots)) => {
            let ms = (timer::now_us() - t0) / 1000;
            let (_, total) = p.space();
            // Nel registro solo i dischi ancora nel pool: uno tolto conserva la vecchia etichetta.
            let live: Vec<&str> = used.iter().filter(|u| p.device_guid(u.1 .0) == Some(u.1 .1)).map(|u| u.2.as_str()).collect();
            let where_ = if live.len() > 1 { format!("{} ({} dispositivi)", live.join(", "), live.len()) } else { live.join(", ") };
            kprintln!(&format!(
                "[ok] Kintsugi: pool di sistema su {} ({} MB) {}, avvio n. {} (txg {}, {} ms, {})",
                where_,
                total >> 20,
                if fresh { "creato" } else { "montato" },
                boots,
                p.txg(),
                ms,
                if kintsugi::simd::avx2() { "AVX2" } else { "SSE2" }
            ));
            #[cfg(feature = "prova-kfs-par")]
            {
                p.set_zstd(crate::mem::big_heap());
                par_bench(&mut p, fs);
            }
            // Finché non si sa che cosa legge l'altra copia del sistema (`set_registro`).
            if let Err(e) = p.set_log(false) {
                kprintln!(&format!("[errore] Kintsugi: registro dei salvataggi ({:?})", e));
            }
            if crate::smp::online(1) {
                p.set_executor(Box::new(crate::smp::FsExec));
            }
            // Record letti e nodi degli alberi: con poca RAM solo i nodi che servono.
            if crate::mem::big_heap() {
                p.set_cache(24 << 20, 24 << 20);
            } else {
                p.set_cache(0, 256 << 10);
                p.set_pile(128 << 10);
                p.set_scia(0);
            }
            let s = st();
            s.work = p.progress().map(|g| match g.leaving {
                Some(n) => Work::Remove(n),
                None if g.protecting.is_some() && !g.rebuild => Work::Protect { check: None },
                None if g.trees => Work::Trees,
                None => Work::CatchUp,
            });
            if p.log_lost {
                s.alerts.push(("Mancano gli ultimi salvataggi".into(), "Il computer si è spento all'improvviso e non ho potuto recuperarli".into()));
            }
            s.pool = Some(p);
            s.fs = fs;
            s.fresh = fresh;
            // Le parti del disco usate dal sistema diventano protette nell'app Dischi; un disco
            // tolto dal pool (resta la sua vecchia etichetta) torna libero.
            let devs = s.pool.as_ref().map(|p| p.devices()).unwrap_or_default();
            s.members = alloc::vec![None; devs.len()];
            if let Some((n, true)) = s.pool.as_ref().and_then(|p| p.scia()) {
                kprintln!(&format!("[ok] Kintsugi: il disco {} fa da memoria veloce", n + 1));
            }
            s.labels = (0..devs.len()).map(|i| format!("Disco {}", i + 1)).collect();
            for ((i, g), (slot, guid), name) in used {
                if s.pool.as_ref().is_some_and(|p| p.retired().contains(&guid)) {
                    // Sostituito, ma la ricostruzione può ancora averne bisogno.
                    kprintln!(&format!("[ok] Kintsugi: {} è il disco sostituito: lo leggo ancora finché serve", name));
                    s.olds.push((i, g));
                } else if s.pool.as_ref().and_then(|p| p.device_guid(slot)) != Some(guid) {
                    // Tolto o sostituito: la sua etichetta è vecchia, il disco è libero.
                    continue;
                } else {
                    s.members[slot] = Some((i, g));
                    s.labels[slot] = format!("{} · {}", s.disks[i].model, name);
                }
                match g {
                    Some(g) => s.disks[i].protected.push(g),
                    None => s.disks[i].busy = true,
                }
            }
        }
        Err(e) => {
            kprintln!(&format!("[errore] Kintsugi: {:?}", e));
            recupera(fo, &parola);
        }
    }
    // SAFETY: gli zeri sono testo valido; la password non resta in memoria.
    unsafe { parola.as_bytes_mut() }.fill(0);
}

/// I dischi di un pool, e dove stanno. Dalla chiavetta live anche quelli esterni: il sistema non è nostro.
fn del_pool() -> Vec<(Place, Box<dyn BlockDevice>)> {
    let mut roles = Vec::new();
    for (i, e) in st().disks.iter().enumerate().filter(|(_, e)| !e.boot && !e.dead && (!e.external || e.system || crate::mem::live())) {
        classify(i, &e.name, &e.dev, &mut roles);
    }
    roles.into_iter().filter_map(|(_, p, r)| if let Role::Member(d) = r { Some((p, d)) } else { None }).collect()
}

/// La chiavetta live può mostrare i file dell'HaikuOS che c'è sul computer.
pub fn da_recuperare() -> bool {
    crate::mem::live() && crate::mem::big_heap() && st().relitto.is_none() && !del_pool().is_empty()
}

/// «Recupera i file» dalla chiavetta live: chiede le password che servono, non scrive niente. Poi quei dischi
/// risultano in uso: non si cancella per sbaglio ciò che si sta copiando.
pub fn recupera_dalla_chiavetta(fo: &crate::fb::Fb) {
    let (places, devs): (Vec<Place>, Vec<_>) = del_pool().into_iter().unzip();
    let mut veli: Vec<_> = devs.into_iter().map(|d| Some(kintsugi::velo::Veil::wrap(d))).collect();
    let mut parola = String::new();
    let aperti = unlock(&mut veli, Some(fo), &mut parola);
    drop(veli);
    let s = st();
    if aperti {
        recupera(Some(fo), &parola);
    } else {
        s.alerts.push(("I dischi sono rimasti chiusi".into(), "Senza la loro password, o la chiave di recupero, i file non si leggono. F8 per riprovare".into()));
    }
    // SAFETY: gli zeri sono testo valido; la password non resta in memoria.
    unsafe { parola.as_bytes_mut() }.fill(0);
    if s.relitto.is_some() {
        for (i, g) in places {
            match g {
                Some(g) => s.disks[i].protected.push(g),
                None => s.disks[i].busy = true,
            }
        }
    }
}

/// Il pool non si monta: i suoi file si mostrano in File in sola lettura (`usbvol`), per copiarli altrove. Le case
/// chiuse si aprono con la password di ognuno; quella dei dischi si prova da sola, spesso è la stessa.
fn recupera(fo: Option<&crate::fb::Fb>, parola: &str) {
    let s = st();
    let devs: Vec<_> = del_pool().into_iter().map(|(_, d)| Some(d)).collect();
    if devs.is_empty() {
        return;
    }
    kprintln!("[ok] Kintsugi: guardo che cosa si può recuperare, senza scrivere sui dischi");
    let t0 = timer::now_us();
    let mut r = match Relitto::open(devs, Some(parola.as_bytes()).filter(|p| !p.is_empty()), &seed()) {
        Ok(r) => r,
        Err(e) => {
            kprintln!(&format!("[errore] Kintsugi: niente da recuperare ({:?})", e));
            s.alerts.push(("I tuoi dischi non si aprono".into(), "Non sono riuscito a recuperare i file. Non ho scritto niente: non cancellarli, può servire un esperto".into()));
            return;
        }
    };
    for chi in r.chiuse() {
        if !parola.is_empty() && r.apri(&chi, parola) {
            continue;
        }
        kprintln!(&format!("[ok] Kintsugi: aspetto la password di {}", chi));
        crate::update::started(); // come in `unlock`: si può spegnere anche qui
        crate::desk::unlock(fo, Some(&chi), &mut |p| r.apri(&chi, p));
    }
    kprintln!(&format!("[ok] Kintsugi: file da recuperare trovati in {} ms", (timer::now_us() - t0) / 1000));
    s.relitto = Some(Rc::new(RefCell::new(r)));
}

/// Ciò che resta di un pool che non si monta.
pub fn relitto() -> Option<Rc<RefCell<Relitto>>> {
    st().relitto.clone()
}

/// I file di `apps/disks/examples/specchio.rs veloce` letti tre volte: dopo le prime devono venire dalla memoria veloce.
#[cfg(feature = "prova-kfs-par")]
fn scia_bench(p: &mut Pool, fs: DsId) {
    p.set_cache(0, 256 << 10);
    let mut good = true;
    let mut last = 0;
    let us: Vec<u64> = (0..3)
        .map(|_| {
            let (t, h) = (timer::now_us(), p.scie().hits);
            for n in 0..8u32 {
                let want = |i: u32| (i.wrapping_mul(2_654_435_761).wrapping_add(n) >> 13) as u8;
                good &= p.read_file(fs, &format!("/prova/{n}")).is_ok_and(|b| b.len() == 500_000 && b.iter().enumerate().all(|(i, b)| *b == want(i as u32)));
            }
            last = p.scie().hits - h;
            timer::now_us() - t
        })
        .collect();
    let tag = if good && last >= 60 { "[ok]" } else { "[ERRORE]" };
    kprintln!(&format!("{tag} Kintsugi: memoria veloce: {last} blocchi su 64 all'ultimo giro, contenuto giusto: {good}, {us:?} us, {:?}", p.scie()));
}

/// Stessi dati (16 volte 256 KB: l'heap all'avvio è piccolo) scritti e riletti con un core e
/// con tutti quelli liberi: compressione, impronte, verifica.
#[cfg(feature = "prova-kfs-par")]
fn par_bench(p: &mut Pool, fs: DsId) {
    if p.scia().is_some() {
        return scia_bench(p, fs);
    }
    let data_small = |i: u32| alloc::vec![i as u8; 900];
    if let Ok(b) = p.read_file(fs, "/sistema/registro") {
        let ok = b == [&19u32.to_le_bytes()[..], &data_small(19)].concat();
        kprintln!(if ok { "[ok] Kintsugi: registro: l'ultimo salvataggio c'è" } else { "[ERRORE] Kintsugi: registro: manca l'ultimo salvataggio" });
        return;
    }
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    // Metà comprimibile, metà no: lavoro vero per lz e BLAKE3.
    let mut data: Vec<u8> = Vec::with_capacity(256 << 10);
    for i in 0..256usize << 10 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        data.push(if (i >> 16) & 1 == 0 { (i % 97) as u8 } else { x as u8 });
    }
    let mut once = |p: &mut Pool| -> (u64, u64, u64, bool) {
        let (mut w, mut r, mut ok) = (0, 0, true);
        for n in 0..16u8 {
            // Contenuto diverso a ogni giro: la deduplica non deve saltare il lavoro.
            for b in data.iter_mut().step_by(4096) {
                *b = b.wrapping_add(n + 1);
            }
            let t = timer::now_us();
            ok &= p.write_file(fs, "/sistema/prova", &data).and_then(|_| p.sync()).is_ok();
            w += timer::now_us() - t;
            let t = timer::now_us();
            ok &= p.read_file(fs, "/sistema/prova").map_or(false, |b| b == data);
            r += timer::now_us() - t;
        }
        ok &= p.unlink(fs, "/sistema/prova").and_then(|_| p.sync()).is_ok();
        // Tanti nomi e file piccoli: il tempo di chiusura è quasi tutto dei nodi dell'albero.
        ok &= p.mkdir(fs, "/sistema/tanti").is_ok();
        for i in 0..400 {
            ok &= p.write_file(fs, &format!("/sistema/tanti/{}", i), &data[65_536 + i * 100..][..300]).is_ok();
        }
        let t = timer::now_us();
        ok &= p.sync().is_ok();
        let many = timer::now_us() - t;
        for i in 0..400 {
            ok &= p.unlink(fs, &format!("/sistema/tanti/{}", i)).is_ok();
        }
        ok &= p.rmdir(fs, "/sistema/tanti").and_then(|_| p.sync()).is_ok();
        (w / 1000, r / 1000, many / 1000, ok)
    };
    let one = once(p);
    p.set_executor(Box::new(crate::smp::FsExec));
    let all = once(p);
    let cores = 1 + (1..crate::idt::CPUS).filter(|&c| crate::smp::online(c)).count();
    kprintln!(&format!(
        "{} Kintsugi: parallelo su 4 MB, 1 core: scrittura {} ms, lettura {} ms, 400 file piccoli {} ms; {} core: scrittura {} ms, lettura {} ms, 400 file piccoli {} ms",
        if one.3 && all.3 { "[ok]" } else { "[ERRORE]" }, one.0, one.1, one.2, cores, all.0, all.1, all.2
    ));
    // Il registro dei salvataggi: quanto costa uno piccolo, e se al riavvio dopo aver tolto la corrente c'è.
    let mut saves = |n: u32, log: bool| -> Option<u64> {
        let t = timer::now_us();
        for i in 0..n {
            p.write_file(fs, "/sistema/registro", &[&i.to_le_bytes()[..], &data_small(i)].concat()).ok()?;
            if log { p.save().map(|_| ()) } else { p.sync() }.ok()?;
        }
        Some(timer::now_us() - t)
    };
    let (full, first, log) = (saves(20, false), saves(1, true), saves(20, true));
    match (full, first, log) {
        (Some(full), Some(_), Some(log)) => kprintln!(&format!("[ok] Kintsugi: registro: 20 salvataggi in {} us, con le transazioni {} us", log, full)),
        _ => kprintln!("[ERRORE] Kintsugi: registro: salvataggio non riuscito"),
    }
    // `test-kfs-par.sh` toglie la corrente qui, prima che altri chiudano una transazione.
    loop {
        core::hint::spin_loop();
    }
}

/// Il pool di sistema per la vista Pool dell'app Dischi: dischi e volumi con la loro protezione.
pub fn pool_info() -> Option<haiku_disks::pool::PoolInfo> {
    use haiku_disks::pool::{PoolDev, PoolInfo, PoolVol, WorkKind};
    let s = st();
    let cover = s.pool.as_mut()?.cover().map(|c| haiku_disks::pool::Covered { on: c.on, percent: if c.done == c.total { 100 } else { (c.done * 100 / c.total).min(99) as u8 } });
    let p = s.pool.as_ref()?;
    // I dispositivi tolti apposta da Dischi non sono guasti: non si elencano (vedi `active`).
    let fast = p.scia();
    let mut spares = p.spares();
    spares.extend(fast);
    let devs = active(p)
        .into_iter()
        .map(|i| {
            let spare = spares.iter().find(|x| x.0 == i);
            // Da `gone`, non da `missing`: così un disco risulta rotto qui e in `disks` insieme.
            let failed = s.gone.contains(&i) || spare.is_some_and(|x| !x.1);
            PoolDev { name: s.labels.get(i).cloned().unwrap_or_default(), bytes: p.devices()[i].1, failed, spare: spare.is_some(), fast: fast.is_some_and(|x| x.0 == i), slow: p.tier(i) == Some(kintsugi::Tier::Slow), rebuilding: p.rebuilding(i), leaving: p.leaving() == Some(i) }
        })
        .collect();
    let mut vols: Vec<PoolVol> = p
        .datasets()
        .iter()
        .filter(|d| d.kind == kintsugi::DsKind::Fs)
        .map(|d| {
            PoolVol { name: shown(&d.name), protection: protection(d.props.copies, d.props.parity), used: d.used(), locked: p.is_locked(d.id), to: p.protection_goal(d.id).map(|(c, k)| protection(c, k)), quota: d.quota, reserve: d.reserve, nocase: d.nocase, copies: haiku_disks::pool::Copies::of(p, d.id), seal: if d.sealed { crate::system::seal(p, d.id) } else { Default::default() } }
        })
        .collect();
    vols.sort_by(|a, b| a.name.cmp(&b.name));
    let work = p.progress().filter(|g| !g.trees && !g.tidy).map(|g| haiku_disks::pool::Work { kind: match g {
        _ if g.leaving.is_some() => WorkKind::Leave,
        _ if g.rebuild => WorkKind::Rebuild,
        _ if g.protecting.is_some() => WorkKind::Protect,
        _ => WorkKind::Check,
    }, percent: (g.done * 100 / g.total.max(1)).min(99) as u8 });
    Some(PoolInfo { devs, vols, work, cover })
}

fn protection(copies: u8, parity: u8) -> Protection {
    match (parity, copies) {
        (k @ 1..=3, _) => Protection::Parity(k),
        (_, 2) => Protection::Copies2,
        (_, c) if c >= 3 => Protection::Copies3,
        _ => Protection::None,
    }
}

/// Nome di un volume come lo mostra Dischi.
fn shown(name: &str) -> String {
    match name {
        "root" => haiku_disks::pool::SYSTEM,
        haiku_disks::system::NAME => haiku_disks::system::SHOWN,
        n => n,
    }
    .into()
}

/// Volume del pool dal nome mostrato in Dischi.
fn named(p: &Pool, name: &str) -> Option<DsId> {
    p.find(match name {
        haiku_disks::pool::SYSTEM => "root",
        haiku_disks::system::SHOWN => haiku_disks::system::NAME,
        n => n,
    })
}

/// Il pool, per il volume sigillato del sistema (`system.rs`).
pub fn disco() -> Option<(u64, u8)> {
    let s = st();
    let p = s.pool.as_ref()?;
    let (liberi, tutti) = p.space();
    Some((p.available(s.fs).ok()?, (100 - liberi.saturating_mul(100) / tutti.max(1)) as u8))
}

/// Per il Monitor attività: nome, modello, come è collegato, byte liberi (se il volume sta solo lì) e totali.
pub fn conta_dischi(mut f: impl FnMut(&str, &str, &str, Option<u64>, u64)) {
    let s = st();
    // Il disco d'avvio è sempre `busy`: conta solo se ha una parte del volume.
    let suo = |d: &&Entry| d.busy && !d.boot || !d.protected.is_empty();
    let solo = s.disks.iter().filter(suo).count() == 1;
    for d in &s.disks {
        let bus = match d.bus {
            Bus::Ide => "IDE",
            Bus::Ahci => "SATA",
            Bus::Nvme => "NVMe",
            Bus::Sd => "SD",
            Bus::Emmc => "eMMC",
        };
        let liberi = disco().map(|x| x.0).filter(|_| solo && suo(&d));
        f(&d.name, &d.model, bus, liberi, d.dev.borrow().blocks() * BS as u64);
    }
}

pub fn pool() -> Option<&'static mut Pool> {
    st().pool.as_mut()
}

/// Copie e parità del volume principale.
pub fn root_protection() -> (u8, u8) {
    let s = st();
    s.pool.as_ref().and_then(|p| p.info(s.fs).ok()).map_or((1, 0), |i| (i.props.copies, i.props.parity))
}

pub fn alert(title: &str, body: String) {
    st().alerts.push((title.into(), body));
}

/// Indici in `Pool::devices` dei dispositivi ancora nel pool, nell'ordine mostrato da Dischi.
fn active(p: &Pool) -> Vec<usize> {
    p.devices().iter().enumerate().filter(|(_, d)| !d.2).map(|(i, _)| i).collect()
}

/// Aggiunge al pool di sistema, a caldo, la partizione `guid` del disco `disk` (indice in [`disks`]).
/// Dischi ha già controllato che sia vuota e cambiato il suo tipo in Kintsugi.
pub fn add_disk(disk: usize, guid: haiku_disks::gpt::Guid) -> Result<(), String> {
    let slice = empty_part(disk, guid)?;
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let idx = pool.add_device(Box::new(slice)).map_err(why)?;
    joined(idx, disk, guid.0);
    kprintln!(&format!("[ok] Kintsugi: partizione di {} ({}) aggiunta al pool di sistema", s.disks[disk].name, s.disks[disk].model));
    // Le copie nate insieme su un disco solo si separano: ora proteggono davvero.
    if let Err(e) = pool.respread() {
        kprintln!(&format!("[avviso] Kintsugi: copie non ridistribuite sul disco nuovo ({:?})", e));
    }
    Ok(())
}

/// Come [`add_disk`], ma di scorta: entra da sola al posto di un disco che si rompe (`watch_pool`).
pub fn add_spare(disk: usize, guid: haiku_disks::gpt::Guid) -> Result<(), String> {
    let slice = empty_part(disk, guid)?;
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let idx = pool.add_spare(Box::new(slice)).map_err(why)?;
    joined(idx, disk, guid.0);
    kprintln!(&format!("[ok] Kintsugi: disco di scorta: {} ({})", s.disks[disk].name, s.disks[disk].model));
    Ok(())
}

/// Come [`add_disk`], ma fa da memoria veloce dei dischi rotanti (`kintsugi::scia`): il pool non ci conta mai.
pub fn add_fast(disk: usize, guid: haiku_disks::gpt::Guid) -> Result<(), String> {
    let slice = empty_part(disk, guid)?;
    if kintsugi::BlockDevice::rotational(&slice) {
        return Err("serve un SSD: questo è un disco rotante".into());
    }
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let idx = pool.add_scia(Box::new(slice)).map_err(|e| match e {
        kintsugi::Error::Exists => "una memoria veloce c'è già".into(),
        kintsugi::Error::Invalid => "troppo piccola, o nel pool non ci sono dischi rotanti".into(),
        e => why(e),
    })?;
    joined(idx, disk, guid.0);
    kprintln!(&format!("[ok] Kintsugi: memoria veloce: {} ({})", s.disks[disk].name, s.disks[disk].model));
    Ok(())
}

/// La partizione `guid` del disco `disk`, se il pool la può prendere.
fn empty_part(disk: usize, guid: haiku_disks::gpt::Guid) -> Result<Slice, String> {
    let e = st().disks.get(disk).ok_or("disco sconosciuto")?;
    if e.boot || e.dead || e.busy || e.protected.contains(&guid.0) {
        return Err("disco in uso dal sistema".into());
    }
    let p = part::read_gpt(&mut **e.dev.borrow_mut()).and_then(|v| v.into_iter().find(|p| p.guid == guid.0)).ok_or("partizione non trovata")?;
    Slice::new(e.dev.clone(), &p).ok_or_else(|| "partizione non allineata a 4 KB".into())
}

/// La partizione (o il disco intero) non è più del pool: Dischi la può usare.
fn release(disk: usize, guid: Option<[u8; 16]>) {
    let e = &mut st().disks[disk];
    match guid {
        Some(g) => e.protected.retain(|x| *x != g),
        None => e.busy = false,
    }
}

/// I dischi sostituiti tornano liberi quando il pool non li legge più.
fn let_go() {
    let s = st();
    if !s.olds.is_empty() && s.pool.as_ref().map_or(true, |p| p.retired().is_empty()) {
        for (i, g) in core::mem::take(&mut s.olds) {
            release(i, g);
        }
    }
}

/// Annota che il posto `idx` del pool è la partizione `guid` del disco `disk`, ora protetta.
fn joined(idx: usize, disk: usize, guid: [u8; 16]) {
    let s = st();
    if s.members.len() <= idx {
        s.members.resize(idx + 1, None);
    }
    s.olds.extend(s.members[idx].take());
    let_go();
    s.disks[disk].protected.push(guid);
    s.members[idx] = Some((disk, Some(guid)));
    let e = &s.disks[disk];
    let part = part::read_gpt(&mut **e.dev.borrow_mut()).and_then(|v| v.iter().position(|p| p.guid == guid)).map(|k| format!("{}p{}", e.name, k + 1));
    let label = format!("{} · {}", e.model, part.unwrap_or_else(|| e.name.clone()));
    if s.labels.len() <= idx {
        s.labels.resize(idx + 1, String::new());
    }
    s.labels[idx] = label;
    s.gone.retain(|x| *x != idx);
}

fn why(e: Error) -> String {
    match e {
        Error::NoSpace => "lo spazio non basta".into(),
        Error::Quota => "il limite di spazio è raggiunto".into(),
        Error::Corrupt => "alcuni dati non si leggono più".into(),
        Error::Held => "la copia è bloccata fino alla sua data".into(),
        e => format!("{:?}", e),
    }
}

/// Mette la partizione `guid` del disco `disk` al posto del disco `shown` del pool, che manca, e
/// ricostruisce i dati protetti dagli altri dischi.
pub fn replace_disk(shown: usize, disk: usize, guid: haiku_disks::gpt::Guid) -> Result<String, String> {
    let slice = empty_part(disk, guid)?;
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let n = *active(pool).get(shown).ok_or("disco non nel pool")?;
    if !pool.missing().contains(&n) {
        return Err("questo disco c'è ancora: aggiungi il nuovo e poi togli questo".into());
    }
    let r = pool.start_replace(n, Box::new(slice));
    if !pool.missing().contains(&n) {
        joined(n, disk, guid.0);
    }
    r.map_err(why)?;
    s.work = Some(Work::Replace(n));
    kprintln!(&format!("[ok] Kintsugi: disco {} del pool sostituito con {} ({}): si ricostruisce", n + 1, s.disks[disk].name, s.disks[disk].model));
    Ok(if s.olds.is_empty() {
        "i dati si ricostruiscono in sottofondo, puoi continuare a lavorare".into()
    } else {
        "i dati si ricostruiscono in sottofondo. Non staccare ancora il disco vecchio: leggo anche da lì".into()
    })
}

/// Un disco esce o si ricostruisce: gli altri lavori sul pool aspettano.
fn busy(p: &Pool) -> Result<(), String> {
    match p.progress() {
        Some(g) if g.leaving.is_some() => Err("un disco sta uscendo dal pool, aspetta che finisca".into()),
        Some(g) if g.rebuild => Err("un disco si sta ricostruendo, aspetta che finisca".into()),
        _ => Ok(()),
    }
}

/// Cambia la protezione di un volume, dati già scritti compresi, in sottofondo ([`housekeeping`]).
pub fn protect(name: &str, copies: u8, parity: u8) -> Result<(), String> {
    let s = st();
    let p = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let ds = named(p, name).ok_or("volume non trovato")?;
    busy(p)?;
    let check = match s.work {
        Some(Work::Check { asked }) => Some(asked),
        Some(Work::Protect { check }) => check,
        _ => None,
    };
    // Le copie dei volumi con parità non contano: Kintsugi usa solo la parità.
    p.start_protection(ds, if parity > 0 { 1 } else { copies }, parity).map_err(|e| match e {
        Error::Busy => "un altro volume sta cambiando protezione, aspetta che finisca".into(),
        e => why(e),
    })?;
    s.work = Some(Work::Protect { check });
    kprintln!(&format!("[ok] Kintsugi: volume {}: cambio protezione in sottofondo ({})", name, protection(copies, parity).name()));
    Ok(())
}

/// Limite e spazio garantito di un volume, in byte (0: nessuno).
pub fn limits(name: &str, quota: u64, reserve: u64) -> Result<(), String> {
    let p = st().pool.as_mut().ok_or("nessun pool di sistema")?;
    let system = name == haiku_disks::pool::SYSTEM;
    if system && quota > 0 {
        return Err("il volume di sistema non può avere un limite".into());
    }
    let ds = named(p, name).ok_or("volume non trovato")?;
    p.set_limits(ds, quota, reserve).map_err(why)?;
    kprintln!(&format!("[ok] Kintsugi: volume {}: limite {} MB, garantiti {} MB, usati {} MB", name, quota >> 20, reserve >> 20, p.info(ds).ok().and_then(|i| i.used()).unwrap_or(0) >> 20));
    Ok(())
}

/// Copie automatiche di un volume ([`housekeeping`]).
pub fn copies(name: &str, every: haiku_disks::pool::Every, hold: u16) -> Result<(), String> {
    let p = st().pool.as_mut().ok_or("nessun pool di sistema")?;
    let ds = named(p, name).ok_or("volume non trovato")?;
    p.set_plan(ds, every.plan(hold)).map_err(why)?;
    kprintln!(&format!("[ok] Kintsugi: volume {}: copie automatiche {:?}, bloccate per {} giorni", name, every, hold));
    Ok(())
}

/// Il volume non distingue più le maiuscole nei nomi dei file, o torna a distinguerle.
pub fn names(name: &str, nocase: bool) -> Result<(), String> {
    let p = st().pool.as_mut().ok_or("nessun pool di sistema")?;
    let ds = named(p, name).ok_or("volume non trovato")?;
    let r = p.set_nocase(ds, nocase).map_err(|e| match e {
        Error::Locked => "prima apri il volume e le sue cartelle protette".into(),
        e => why(e),
    })?;
    if let Some(c) = r {
        return Err(format!("in {} ci sono «{}» e «{}»: rinominane uno", c.dir, c.a, c.b));
    }
    kprintln!(&format!("[ok] Kintsugi: volume {}: i nomi {} le maiuscole", name, if nocase { "ignorano" } else { "distinguono" }));
    Ok(())
}

/// Toglie dal pool il dispositivo `n`, sano o mancante: i suoi blocchi passano prima sugli altri, in
/// sottofondo ([`housekeeping`]); poi la partizione torna libera in Dischi. Una scorta esce subito.
pub fn remove_disk(shown: usize) -> Result<(), String> {
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let n = *active(pool).get(shown).ok_or("disco non nel pool")?;
    if pool.spares().iter().any(|x| x.0 == n) || pool.scia().is_some_and(|x| x.0 == n) {
        pool.remove_spare(n).map_err(why)?;
        freed(n);
        kprintln!(&format!("[ok] Kintsugi: disco {} tolto dal pool, non aveva dati", n + 1));
        return Ok(());
    }
    busy(pool)?;
    if pool.protecting().is_some() {
        return Err("un volume sta cambiando protezione, aspetta che finisca".into());
    }
    pool.start_remove(n).map_err(why_stays)?;
    s.work = Some(Work::Remove(n));
    kprintln!(&format!("[ok] Kintsugi: il disco {} esce dal pool: sposto i dati in sottofondo", n + 1));
    Ok(())
}

/// Il disco che sta uscendo resta nel pool; le copie già spostate tornano separate in sottofondo.
pub fn keep_disk() -> Result<(), String> {
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    pool.cancel_remove().map_err(|_| String::from("nessun disco sta uscendo dal pool"))?;
    kprintln!("[ok] Kintsugi: il disco che usciva resta nel pool");
    catch_up();
    Ok(())
}

/// Se a un disco mancano blocchi, comincia a rimetterlo in pari.
fn catch_up() {
    let s = st();
    if let Some(p) = s.pool.as_mut().filter(|p| p.behind()) {
        s.work = p.start_pass().is_ok().then_some(Work::CatchUp);
    }
}

fn why_stays(e: Error) -> String {
    match e {
        Error::Corrupt => "alcuni file si leggono solo da quel disco: ricollegalo, o cancellali e riprova".into(),
        Error::NoSpace => "sugli altri dischi non c'è abbastanza spazio".into(),
        Error::Busy => "gli altri dischi non bastano, o un altro sta già uscendo".into(),
        e => why(e),
    }
}

/// Fine dell'uscita del disco `n` dal pool.
fn left(n: usize, r: Result<(), Error>) {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return };
    if let Err(e) = r {
        let _ = p.cancel_remove(); // se il giro si è fermato per altro (un errore di scrittura)
        kprintln!(&format!("[errore] Kintsugi: il disco {} resta nel pool ({:?})", n + 1, e));
        s.alerts.push(("Il disco resta nel pool".into(), why_stays(e)));
        return catch_up();
    }
    p.take_removed(n);
    s.gone.retain(|x| *x != n);
    freed(n);
    let (free, _) = p.space();
    kprintln!(&format!("[ok] Kintsugi: disco {} tolto dal pool, {} MB liberi sugli altri", n + 1, free >> 20));
    s.alerts.push(("Il disco è fuori dal pool".into(), "I suoi dati sono sugli altri dischi".into()));
}

/// Memoria per il calcolo della chiave: 64 MB, o quanto consiglia OWASP se la RAM è poca. All'accensione serve
/// la stessa, prima di tutto il resto.
pub fn hard() -> kintsugi::argon2::Params {
    if crate::mem::heap_free() > 512 << 20 { kintsugi::argon2::Params { t: 3, m: 64 << 10, p: 1 } } else { kintsugi::argon2::Params::DEFAULT }
}

/// Una chiave di recupero nuova, come la vede la persona.
pub fn new_key() -> String {
    haiku_accounts::recovery::format(crate::rng::bytes32()[..15].try_into().unwrap())
}

/// La cifratura di tutto il pool, chiesta da Dischi: `now` è la password di adesso, `new` quella nuova. Rende la
/// chiave di recupero, se ne nasce una. I dati si coprono o si scoprono in sottofondo ([`housekeeping`]).
pub fn cover(act: haiku_disks::pool::Cover, now: &str, new: &str) -> Result<Option<String>, String> {
    use haiku_disks::pool::Cover;
    use kintsugi::velo::SlotKind;
    let s = st();
    let p = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    let on = p.cover().is_some_and(|c| c.on);
    if on == (act == Cover::Encrypt) {
        return Err(if on { "i dischi sono già cifrati".into() } else { "i dischi non sono cifrati".into() });
    }
    if on && !p.cover_opens(now.as_bytes()) && !haiku_accounts::recovery::normalize(now).is_some_and(|k| p.cover_opens(k.as_bytes())) {
        return Err("la password di adesso non è quella".into());
    }
    if act == Cover::Encrypt && !crate::update::velo_ok() {
        return Err("prima aggiorna anche l'altra copia del sistema: quella che c'è adesso non aprirebbe più i dischi. Si aggiorna da sola col prossimo aggiornamento".into());
    }
    let hint = haiku_desk::sblocco::indizio();
    let key = matches!(act, Cover::Encrypt | Cover::Recovery).then(new_key);
    let plain = key.as_deref().and_then(haiku_accounts::recovery::normalize);
    let mut v: Vec<(SlotKind, &[u8])> = Vec::new();
    if act.renews() {
        v.push((SlotKind::Password, new.as_bytes()));
    }
    if let Some(k) = &plain {
        v.push((SlotKind::Recovery, k.as_bytes()));
    }
    let r = if act == Cover::Decrypt { p.decrypt() } else { p.encrypt(&v, hard(), &crate::rng::bytes32(), &hint) };
    r.map_err(why)?;
    kprintln!(&format!("[ok] Kintsugi: cifratura dei dischi: {}", act.name()));
    Ok(key)
}

/// Copre o scopre il prossimo tratto dei dischi. I tratti crescono finché un giro sta nel suo tempo: da un SSD a un
/// disco lento cambia di cento volte.
fn cover_work(now_us: u64, idle_us: u64) {
    static mut NEXT: u64 = 0;
    static mut STEP: u64 = 64;
    static mut LAST: Option<bool> = None;
    static mut STUCK: bool = false;
    // SAFETY: kernel a thread singolo, usate solo da qui.
    let (next, step, last, stuck) = unsafe { (&mut *core::ptr::addr_of_mut!(NEXT), &mut *core::ptr::addr_of_mut!(STEP), &mut *core::ptr::addr_of_mut!(LAST), &mut *core::ptr::addr_of_mut!(STUCK)) };
    let s = st();
    let Some(p) = s.pool.as_mut().filter(|_| now_us >= *next) else { return };
    let was = core::mem::replace(last, p.cover().filter(|c| !c.on || c.done < c.total).map(|c| c.on));
    let idle = idle_us >= 2_000_000;
    let end = if idle { 40_000 } else { 6_000 };
    let t0 = timer::now_us();
    match p.cover_step(if idle { *step } else { (*step).min(64) }) {
        Ok(Some(_)) => {
            let t = timer::now_us() - t0;
            *step = if t > end { *step / 2 } else if t < end / 3 { *step * 2 } else { *step }.clamp(4, kintsugi::velo::STEP_MAX);
            *stuck = false;
            // Mentre la persona lavora il disco resta quasi tutto suo.
            *next = if idle { 0 } else { timer::now_us() + (t * 4).max(30_000) };
        }
        Ok(None) => {
            *next = now_us + 1_000_000;
            if let Some(on) = was {
                kprintln!(if on { "[ok] Kintsugi: dischi tutti cifrati" } else { "[ok] Kintsugi: dischi in chiaro" });
                s.alerts.push(if on { ("I dischi sono cifrati".into(), "Alla prossima accensione serve la password".into()) } else { ("La cifratura è tolta".into(), "Il computer non chiede più la password dei dischi".into()) });
            }
        }
        // Un disco si ricostruisce: dopo.
        Err(Error::Busy) => *next = now_us + 10_000_000,
        Err(e) => {
            *next = now_us + 60_000_000;
            if !core::mem::replace(stuck, true) {
                kprintln!(&format!("[errore] Kintsugi: cifratura ferma: {}", why(e)));
                s.alerts.push(("La cifratura è ferma".into(), format!("{}. Riprende da sola appena si può", why(e))));
            }
        }
    }
}

/// Il posto `n` del pool è vuoto: la sua partizione torna libera.
fn freed(n: usize) {
    if let Some((i, g)) = st().members.get_mut(n).and_then(Option::take) {
        release(i, g);
    }
}

/// Comincia la verifica del pool (scrub con riparazione dalle copie, poi TRIM), chiesta da Dischi:
/// va avanti in [`housekeeping`] e alla fine lo dice con un avviso.
pub fn check() -> Result<String, String> {
    start_check(true)?;
    Ok("verifica cominciata: va avanti in sottofondo, alla fine ti avviso".into())
}

fn start_check(asked: bool) -> Result<(), String> {
    let s = st();
    let pool = s.pool.as_mut().ok_or("nessun pool di sistema")?;
    if let Some(g) = pool.progress().filter(|g| !g.trees && !g.tidy) {
        // La ricostruzione verifica già ogni blocco.
        return Err(if g.protecting.is_some() { "un volume sta cambiando protezione, aspetta che finisca".into() } else if g.leaving.is_some() { "un disco sta uscendo dal pool, aspetta che finisca".into() } else if g.rebuild { "un disco si sta ricostruendo, e intanto verifico già tutto".into() } else { "una verifica è già in corso".into() });
    }
    pool.start_pass().map_err(why)?;
    s.work = Some(Work::Check { asked });
    Ok(())
}

/// Manda avanti il lavoro in corso sul pool per qualche millisecondo.
fn work(idle_us: u64) {
    let s = st();
    let Some(p) = s.pool.as_mut().filter(|p| p.progress().is_some()) else { return };
    // Mentre la persona lavora si resta ben sotto un fotogramma; a sistema fermo si corre.
    let protecting = p.protecting();
    let end = timer::now_us() + if idle_us < 2_000_000 { 4_000 } else { 40_000 };
    let r = loop {
        match p.pass_step(4) {
            Ok(None) if p.progress().is_some() => {}
            r => break r,
        }
        if timer::now_us() >= end {
            return;
        }
    };
    let w = s.work.take().unwrap_or(Work::CatchUp);
    if let Work::Remove(n) = w {
        return left(n, r.map(|_| ()));
    }
    if let Some(ds) = protecting.filter(|_| p.protecting().is_none()) {
        converted(ds, r.as_ref().err().copied());
        if let Work::Protect { check } = w {
            catch_up();
            if let (Some(asked), None) = (check, st().work) {
                let _ = start_check(asked);
            }
            return;
        }
        if r.is_err() {
            // Il resto del giro (un disco da ricostruire) si fa lo stesso.
            s.work = s.pool.as_mut().is_some_and(|p| p.start_pass().is_ok()).then_some(w);
            return;
        }
    }
    let Some(p) = s.pool.as_mut() else { return };
    if w == Work::Tidy {
        let t = p.tiered();
        match r {
            Err(e) => kprintln!(&format!("[errore] Kintsugi: spazio non riordinato: {}", why(e))),
            Ok(_) if t.demoted > 0 => kprintln!(&format!("[ok] Kintsugi: tiering, {} blocchi sull'HDD", t.demoted)),
            Ok(_) => kprintln!(&format!("[ok] Kintsugi: spazio libero compattato, {} blocchi spostati", p.compacted())),
        }
        return;
    }
    let r = match r {
        Ok(r) => r.unwrap_or_default(),
        Err(e) => {
            kprintln!(&format!("[errore] Kintsugi: lavoro sul pool interrotto ({:?})", e));
            s.alerts.push(("Lavoro sul pool interrotto".into(), "Riprende al prossimo avvio, o da Dischi con Verifica".into()));
            return;
        }
    };
    if w == Work::Trees {
        kprintln!(&format!("[ok] Kintsugi: metadati controllati in sottofondo: {} blocchi, {} riparati, {} persi", r.blocks, r.repaired, r.lost));
        if r.lost > 0 {
            s.alerts.push(("Alcuni dati sono persi".into(), format!("{} blocchi non si leggono più: i file toccati danno errore", r.lost)));
        }
        return;
    }
    if p.may_leak() {
        if let Err(e) = p.gc() {
            kprintln!(&format!("[errore] Kintsugi: raccolta dello spazio non riuscita ({:?})", e));
        }
    }
    let trim = p.trim().unwrap_or(0) * BS as u64;
    // Data della verifica: la prossima programmata è fra `SCRUB_DAYS` giorni.
    if r.lost == 0 {
        let (y, m, d, ..) = rtc::datetime();
        let _ = p.write_file(s.fs, SCRUB_FILE, &days(y, m, d).to_le_bytes()).and_then(|_| p.save());
    }
    let mut msg = format!("{} blocchi verificati, {} riparati, {} persi", r.blocks, r.repaired, r.lost);
    if r.salvaged > 0 {
        msg += &format!(", {} recuperati dal disco vecchio", r.salvaged);
    }
    if r.weak > 0 {
        msg += &format!(", {} copie mancano finché non sostituisci il disco", r.weak);
    }
    kprintln!(&format!("[ok] Kintsugi: {}: {}; TRIM di {} MB liberi", match w {
        Work::Check { .. } => "verifica del pool finita".into(),
        Work::Replace(n) => format!("disco {} del pool ricostruito", n + 1),
        _ => String::from("disco del pool rimesso in pari"),
    }, msg, trim >> 20));
    if r.lost > 0 {
        s.alerts.push(("Alcuni dati sono persi".into(), format!("{} blocchi non si leggono più: i file toccati danno errore", r.lost)));
    } else {
        match w {
            Work::Check { asked: false } => {}
            Work::Check { .. } => s.alerts.push(("Verifica del pool finita".into(), if r.weak > 0 { "Manca un disco: sostituiscilo da Dischi".into() } else if r.repaired > 0 { format!("{} blocchi riparati, nessuno perso", r.repaired) } else { "Tutto a posto".into() })),
            _ => s.alerts.push(("Il disco è ricostruito".into(), if r.salvaged > 0 { format!("Niente è perso: {} blocchi ripresi dal vecchio", r.salvaged) } else { "Niente è andato perso".into() })),
        }
    }
}

/// Fine del cambio di protezione del volume `ds`.
fn converted(ds: DsId, e: Option<Error>) {
    let s = st();
    let Some(i) = s.pool.as_ref().and_then(|p| p.info(ds).ok()) else { return };
    let (name, pr) = (shown(&i.name), protection(i.props.copies, i.props.parity).name());
    match e {
        None => {
            kprintln!(&format!("[ok] Kintsugi: volume {}: protezione cambiata ({})", name, pr));
            s.alerts.push(("Protezione cambiata".into(), format!("{}: {}", name, pr)));
        }
        Some(e) => {
            kprintln!(&format!("[errore] Kintsugi: volume {}: protezione non cambiata ({:?}), resta {}", name, e, pr));
            s.alerts.push(("Protezione non cambiata".into(), format!("{} resta com'era ({}): {}", name, pr, why(e))));
        }
    }
}

/// Crea un volume nel pool con la protezione scelta (copie e parità di Kintsugi).
pub fn create_volume(name: &str, copies: u8, parity: u8, passphrase: Option<&str>) -> bool {
    if [haiku_disks::pool::SYSTEM, haiku_disks::system::NAME, haiku_disks::system::NEW, haiku_disks::system::SHOWN].iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return false; // nomi del sistema
    }
    let Some(p) = st().pool.as_mut() else { return false };
    let opts = kintsugi::FsOpts { props: kintsugi::Props { compress: true, dedup: false, copies, parity }, passphrase: passphrase.map(str::as_bytes), ..Default::default() };
    p.create_fs(name, opts).and_then(|_| p.sync()).is_ok()
}

/// Apre un volume cifrato con la passphrase. Falso se è sbagliata o il volume non c'è.
pub fn unlock_volume(name: &str, passphrase: &str) -> bool {
    let Some(p) = st().pool.as_mut() else { return false };
    let Some(ds) = p.find(name) else { return false };
    p.load_key(ds, passphrase.as_bytes()).is_ok()
}

pub fn ready() -> bool {
    st().pool.is_some()
}

/// Accende la compressione nuova dei record (`update::zstd_ok`).
pub fn set_zstd(on: bool) {
    let Some(p) = st().pool.as_mut() else { return };
    // Zstd chiede circa 1,3 MB per record: l'heap piccolo (poca RAM) non basta.
    let ram = crate::mem::big_heap();
    p.set_zstd(on && ram);
    kprintln!(&format!("[ok] Kintsugi: compressione {}", if !on { "LZ (l'altra copia del sistema non legge Zstd)" } else if ram { "Zstd" } else { "LZ (poca RAM)" }));
}

/// Accende il registro dei salvataggi (`update::registro_ok`).
pub fn set_registro(on: bool) {
    let Some(p) = st().pool.as_mut() else { return };
    let r = p.set_log(on);
    kprintln!(&match r {
        Ok(()) => format!("[ok] Kintsugi: registro dei salvataggi {}", if on { "acceso" } else { "spento (l'altra copia del sistema non lo legge)" }),
        Err(e) => format!("[errore] Kintsugi: registro dei salvataggi ({:?})", e),
    });
}

/// Il pool è stato creato in questo avvio (si possono importare i documenti iniziali).
pub fn fresh() -> bool {
    st().fresh
}

/// Inode e lunghezza di un file del sistema (`grandi.rs`).
pub fn cerca(path: &str) -> Option<(kintsugi::Ino, u64)> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let p = s.pool.as_mut()?;
    let ino = p.lookup(s.fs, path).ok()?;
    Some((ino, p.stat(s.fs, ino).ok()?.size))
}

/// Riempie `out` dal byte `at` del file.
pub fn pezzo(ino: kintsugi::Ino, at: u64, out: &mut [u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    // I file grandi si leggono una volta sola: tenerli in memoria riempirebbe l'heap del kernel.
    let cache = crate::mem::big_heap();
    if cache {
        p.set_cache(0, 24 << 20);
    }
    let v = p.read(s.fs, ino, at, out.len()).ok();
    if cache {
        p.set_cache(24 << 20, 24 << 20);
    }
    let Some(v) = v else { return false };
    let intero = v.len() == out.len();
    if intero {
        out.copy_from_slice(&v);
    }
    intero
}

pub fn read(path: &str) -> Option<Vec<u8>> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    s.pool.as_mut()?.read_file(s.fs, path).ok()
}

/// Scrive un file e chiude la transazione: al ritorno `true` il dato è sul disco.
pub fn write(path: &str, data: &[u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    p.write_file(s.fs, path, data).and_then(|_| p.save()).is_ok()
}

/// Toglie un file (la vecchia cassaforte di Password dopo il passaggio nella casa).
pub fn unlink(path: &str) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    p.unlink(s.fs, path).and_then(|_| p.save()).is_ok()
}

/// Come `write`, creando prima la cartella `dir` se manca.
pub fn write_in(dir: &str, path: &str, data: &[u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    p.mkdir_all(s.fs, dir).is_ok() && p.write_file(s.fs, path, data).and_then(|_| p.save()).is_ok()
}

/// Quanti file ci sono in `dir`.
pub fn conta(dir: &str) -> usize {
    let s = st();
    s.pool.as_mut().and_then(|p| p.readdir(s.fs, dir).ok()).map_or(0, |v| v.len())
}

/// App installate (`haiku_desk::pacchetti`): un file solo per app, col suo id.
fn app_file(id: &str, cestino: bool) -> String {
    format!("/Applications/{}{id}.hpk", if cestino { ".Trash/" } else { "" })
}

/// Un tratto del file di un'app: da `at`, al massimo `n` byte.
pub fn app_read(id: &str, cestino: bool, at: u64, n: usize) -> Option<Vec<u8>> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let p = s.pool.as_mut()?;
    let ino = p.lookup(s.fs, &app_file(id, cestino)).ok()?;
    p.read(s.fs, ino, at, n).ok()
}

/// Gli strumenti registrati di Diapason: un file solo, lo stesso per tutti.
pub static SUONI: suoni::Disco = suoni::Disco { lungo: suoni_lungo, leggi: suoni_leggi, scrivi: suoni_scrivi };

fn suoni_file() -> String {
    format!("/Library/Audio/{}", suoni::NOME)
}

fn suoni_lungo() -> Option<u64> {
    let s = st();
    let p = s.pool.as_mut()?;
    Some(p.lookup(s.fs, &suoni_file()).and_then(|i| p.stat(s.fs, i)).map_or(0, |x| x.size))
}

/// Con poca memoria non si legge: lo strumento resta quello calcolato.
fn suoni_leggi(at: u64, n: usize) -> Option<Vec<u8>> {
    let _t = crate::misure::qui(crate::misure::FILE);
    if crate::mem::heap_free() < 48 << 20 {
        return None;
    }
    let s = st();
    let p = s.pool.as_mut()?;
    let ino = p.lookup(s.fs, &suoni_file()).ok()?;
    p.read(s.fs, ino, at, n).ok()
}

fn suoni_scrivi(at: u64, data: &[u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    let mut fai = || {
        p.mkdir_all(s.fs, "/Library/Audio")?;
        let ino = match p.lookup(s.fs, &suoni_file()) {
            Err(Error::NotFound) => p.create(s.fs, &suoni_file())?,
            i => i?,
        };
        if at == 0 {
            // La raccolta di una versione vecchia non la legge più nessuno.
            for e in p.readdir(s.fs, "/Library/Audio")?.iter().filter(|e| e.name.starts_with("strumenti-") && e.name != suoni::NOME) {
                p.unlink(s.fs, &format!("/Library/Audio/{}", e.name))?;
            }
            p.truncate(s.fs, ino, 0)?;
        }
        if p.stat(s.fs, ino)?.size != at {
            return Err(Error::Invalid);
        }
        p.write(s.fs, ino, at, data)?;
        p.save().map(|_| ())
    };
    fai().is_ok()
}

/// Le registrazioni di Diapason, in una cartella della Musica di chi le fa.
pub static NASTRI: nastri::Casa = nastri::Casa {
    lungo: |n| musica_lungo(&nastro(n)?),
    leggi: |n, at, q| musica_pezzo(&nastro(n)?, at, q),
    scrivi: |n, at, b, fine| nastro(n).is_some_and(|n| musica_scrivi(&n, at, b, fine)),
    libera: crate::mem::heap_free,
};
/// I brani che Diapason consegna: nella Musica, dove li trova anche l'app Musica.
pub static CONSEGNE: consegna::Casa = consegna::Casa { c_e: |n| musica_lungo(n).is_some(), scrivi: musica_scrivi, numero: musica_finito, via: musica_via };

/// Nel numero di un file che sta in casa, e non su una chiavetta (`Fs::fetch`).
pub const DI_CASA: u64 = 1 << 63;
/// Con `DI_CASA`: è una foto, non un brano.
pub const DI_FOTO: u64 = 1 << 62;
/// Con `DI_CASA`: un altro file di casa (`Casa`).
pub const DI_SEGUI: u64 = 1 << 61;
/// Quante foto di casa si elencano (quante ne tiene l'app Foto).
const FOTO_MAX: usize = 32768;
/// Quanto si legge di un brano per farlo vedere: l'etichetta con la copertina.
const TESTA_BRANO: usize = 192 << 10;

fn nastro(nome: &str) -> Option<String> {
    (!nome.contains('/')).then(|| format!("Diapason/{nome}"))
}

/// Il posto di un file della Musica di chi usa il computer.
fn in_musica(nome: &str) -> String {
    match &st().home {
        Some(h) => format!("{h}/Music/{nome}"),
        None => format!("/Library/Audio/Music/{nome}"),
    }
}

fn musica_lungo(nome: &str) -> Option<u64> {
    let path = in_musica(nome);
    let s = st();
    let p = s.pool.as_mut()?;
    p.lookup(s.fs, &path).and_then(|i| p.stat(s.fs, i)).ok().map(|x| x.size)
}

fn musica_pezzo(nome: &str, at: u64, n: usize) -> Option<Vec<u8>> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let path = in_musica(nome);
    let s = st();
    let p = s.pool.as_mut()?;
    p.lookup(s.fs, &path).and_then(|i| p.read(s.fs, i, at, n)).ok()
}

/// Mentre si registra o si consegna niente `sync` a ogni tratto: ci pensa il pool quando ne ha abbastanza in memoria.
fn musica_scrivi(nome: &str, at: u64, data: &[u8], fine: bool) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    if nome.split('/').any(|x| x.is_empty() || x.starts_with('.')) {
        return false;
    }
    let path = in_musica(nome);
    let dir = path.rsplit_once('/').map_or("", |x| x.0);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    let mut fai = || {
        let ino = match p.lookup(s.fs, &path) {
            Err(Error::NotFound) => p.mkdir_all(s.fs, dir).and_then(|_| p.create(s.fs, &path))?,
            i => i?,
        };
        p.write(s.fs, ino, at, data)?;
        if fine { p.save().map(|_| ()) } else { Ok(()) }
    };
    fai().is_ok()
}

fn musica_numero(nome: &str) -> u64 {
    let v = &mut st().brani;
    v.push(nome.into());
    DI_CASA | (v.len() - 1) as u64
}

/// Un file consegnato è tutto sul disco.
fn musica_finito(nome: &str) -> u64 {
    crate::console::puts(&format!("[musica] scritto {nome}, {} KB\n", musica_lungo(nome).unwrap_or(0) >> 10));
    musica_numero(nome)
}

/// Tutto un brano di casa, se in memoria c'è posto: due volte, mentre passa a chi lo suona.
pub fn musica_leggi(h: u64) -> Result<Vec<u8>, &'static str> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let nome = st().brani.get((h & !DI_CASA) as usize).ok_or("Il disco non risponde")?.clone();
    let n = musica_lungo(&nome).ok_or("Il file non c'è più")? as usize;
    if crate::mem::heap_free() < 2 * n + (24 << 20) {
        return Err("Memoria insufficiente per un file così grande");
    }
    musica_pezzo(&nome, 0, n).ok_or("Il disco non risponde")
}

/// La casa aperta è di questo utente: anche ciò che scrive da qui conta nel suo limite di spazio.
pub fn casa_di(uid: u32) {
    let s = st();
    let (Some(h), Some(p)) = (s.home.as_ref(), s.pool.as_mut()) else { return };
    if let Err(e) = p.give(s.fs, h, uid).and_then(|_| p.save()) {
        kprintln!(&format!("[avviso] Kintsugi: la casa aperta non è ancora del suo utente ({:?})", e));
    }
}

/// La casa di chi è entrato per la scrivania (`haiku_desk::custodia`). Senza utenti: `/carta/.casa`, con i
/// documenti e la musica dove stanno già.
pub struct CasaDisco;

fn in_casa(rel: &str) -> String {
    let (prima, resto) = rel.split_once('/').map_or((rel, None), |(a, b)| (a, Some(b)));
    let base = match prima {
        ".Shared" => "/Users/Shared".into(),
        "Documents" => carta_dir(),
        "Music" => in_musica("").trim_end_matches('/').into(),
        _ => return format!("{}/{rel}", st().home.clone().unwrap_or_else(|| format!("{CARTA}/.casa"))),
    };
    resto.map_or_else(|| base.clone(), |r| format!("{base}/{r}"))
}

/// Dove sta in casa un percorso del disco, come lo dice `in_casa`; `None` se la scrivania non lo mostra.
fn da_casa(path: &str) -> Option<String> {
    let mut basi: Vec<(String, &str)> = [".Shared", "Documents", "Music"].iter().map(|n| (in_casa(n), *n)).collect();
    basi.push((in_casa("").trim_end_matches('/').into(), ""));
    basi.sort_by_key(|b| core::cmp::Reverse(b.0.len()));
    let (rel, nome) = basi.iter().find_map(|(b, n)| Some((path.strip_prefix(&b[..])?.strip_prefix('/')?, *n)))?;
    let rel: String = if nome.is_empty() { rel.into() } else { format!("{nome}/{rel}") };
    mostrato(&rel).then_some(rel).filter(|r| r != ".Trash" && r != ".Shared")
}

/// La scrivania mostra questo percorso della casa?
fn mostrato(rel: &str) -> bool {
    let nascosto = rel.split('/').enumerate().any(|(i, n)| n.starts_with('.') && n != ".obsidian" && !(i == 0 && (n == ".Trash" || n == ".Shared")));
    let dentro = |d: &str| rel.strip_prefix(d).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    !nascosto && !dentro("Library") && !dentro("Music/Diapason")
}

/// Il file di casa numero `h`, intero, se in memoria c'è posto.
pub fn casa_leggi(h: u64) -> Result<Vec<u8>, &'static str> {
    if h & DI_FOTO != 0 {
        return foto_leggi(h, usize::MAX);
    }
    if h & DI_SEGUI == 0 {
        return musica_leggi(h);
    }
    let path = st().segui.get((h & !(DI_CASA | DI_SEGUI)) as usize).ok_or("Il disco non risponde")?.clone();
    let s = st();
    let p = s.pool.as_mut().ok_or("Il disco non risponde")?;
    let ino = p.lookup(s.fs, &path).map_err(|_| "Il file non c'è più")?;
    let n = p.stat(s.fs, ino).map_err(|_| "Il disco non risponde")?.size as usize;
    if crate::mem::heap_free() < 2 * n + (24 << 20) {
        return Err("Memoria insufficiente per un file così grande");
    }
    p.read(s.fs, ino, 0, n).map_err(|_| "Il disco non risponde")
}

/// Sposta copiando: un file per volta, tolto solo dopo che la copia c'è.
fn trasloca(p: &mut Pool, fs: DsId, da: &str, a: &str) -> Result<(), Error> {
    let x = p.lookup(fs, da).and_then(|i| p.stat(fs, i))?;
    if x.ftype == kintsugi::FileType::Dir {
        p.mkdir_all(fs, a)?;
        for e in p.readdir(fs, da)? {
            trasloca(p, fs, &format!("{da}/{}", e.name), &format!("{a}/{}", e.name))?;
        }
        return p.rmdir(fs, da).map(drop);
    }
    if crate::mem::heap_free() < 2 * x.size as usize + (24 << 20) {
        return Err(Error::NoSpace);
    }
    let i = p.lookup(fs, da)?;
    let d = p.read(fs, i, 0, x.size as usize)?;
    p.write_file(fs, a, &d)?;
    p.unlink(fs, da).map(drop)
}

impl haiku_desk::custodia::Disco for CasaDisco {
    fn casa(&self) -> String {
        st().home.clone().unwrap_or_default()
    }

    fn lista(&mut self, da: &str) -> Vec<haiku_desk::custodia::Voce> {
        use haiku_desk::custodia::Voce;
        let voce = |rel: String| {
            let path = in_casa(&rel);
            let s = st();
            let p = s.pool.as_mut()?;
            let x = p.lookup(s.fs, &path).and_then(|i| p.stat(s.fs, i)).ok()?;
            let cartella = x.ftype == kintsugi::FileType::Dir;
            (cartella || x.ftype == kintsugi::FileType::File).then(|| Voce { rel, cartella, size: x.size, mtime: ((x.mtime - 1_767_225_600).max(0) / 60) as u32 })
        };
        let mut out: Vec<Voce> = Vec::new();
        if da.is_empty() {
            st().segui.clear();
        } else {
            out.extend(voce(da.into()));
            if !out.first().is_some_and(|v| v.cartella) {
                return out;
            }
        }
        // In ampiezza: ogni cartella viene prima di quello che contiene.
        let mut i = out.len();
        let mut dir = String::from(da);
        loop {
            let path = in_casa(&dir);
            let s = st();
            let Some(p) = s.pool.as_mut() else { break };
            let mut nomi: Vec<String> = p.readdir(s.fs, path.trim_end_matches('/')).unwrap_or_default().into_iter().map(|e| e.name).collect();
            if dir.is_empty() {
                nomi.extend([".Shared".into(), "Documents".into(), "Music".into()]);
                nomi.sort();
                nomi.dedup();
            }
            for nome in nomi {
                let rel = if dir.is_empty() { nome } else { format!("{dir}/{nome}") };
                if mostrato(&rel) && out.len() < 8192 {
                    out.extend(voce(rel));
                }
            }
            while i < out.len() && !out[i].cartella {
                i += 1;
            }
            let Some(v) = out.get(i) else { break };
            dir = v.rel.clone();
            i += 1;
        }
        // Il Cestino c'è già: non è una voce sua.
        out.retain(|v| v.rel != ".Trash" && v.rel != ".Shared");
        if !out.is_empty() {
            crate::console::puts(&format!("[casa] {} tra file e cartelle\n", out.len()));
        }
        out
    }

    fn cerca_cancellati(&mut self, testo: &str) -> Option<u64> {
        caccia(st().fs, "/", testo, None)
    }

    fn cancellati(&mut self, ricerca: u64) -> Option<Vec<haiku_desk::apps::server::Cancellato>> {
        deleted_next(ricerca)
    }

    fn rimetti(&mut self, rel: &str, copia: u64) -> Result<u32, &'static str> {
        riporta(st().fs, &in_casa(rel), copia)
    }

    fn leggi(&mut self, rel: &str, n: usize) -> Option<Vec<u8>> {
        let path = in_casa(rel);
        let s = st();
        let p = s.pool.as_mut()?;
        let ino = p.lookup(s.fs, &path).ok()?;
        let size = p.stat(s.fs, ino).ok()?.size as usize;
        p.read(s.fs, ino, 0, n.min(size)).ok()
    }

    /// Prima tutto in un file nascosto, poi il nome: a metà resta quello di prima.
    fn scrivi(&mut self, rel: &str, dati: &[u8]) -> bool {
        let path = in_casa(rel);
        let s = st();
        let Some(p) = s.pool.as_mut() else { return false };
        let Some((dir, _)) = path.rsplit_once('/') else { return false };
        let temp = format!("{dir}/.casa-salvataggio");
        let _ = p.unlink(s.fs, &temp);
        let ok = p.mkdir_all(s.fs, dir).and_then(|_| p.write_file(s.fs, &temp, dati)).and_then(|_| p.rename(s.fs, &temp, &path)).and_then(|_| p.save()).is_ok();
        if !ok {
            let _ = p.unlink(s.fs, &temp);
        }
        crate::console::puts(&format!("[casa] {} {rel}\n", if ok { "salvato" } else { "NON salvato" }));
        ok
    }

    fn cartella(&mut self, rel: &str) -> bool {
        let path = in_casa(rel);
        let s = st();
        s.pool.as_mut().is_some_and(|p| p.mkdir_all(s.fs, &path).and_then(|_| p.save()).is_ok())
    }

    fn sposta(&mut self, da: &str, a: &str) -> bool {
        let (da, a) = (in_casa(da), in_casa(a));
        let s = st();
        let Some(p) = s.pool.as_mut() else { return false };
        let Some((dir, _)) = a.rsplit_once('/') else { return false };
        // Fra la casa e Condivisa il nome può non bastare: allora si copia.
        p.mkdir_all(s.fs, dir).and_then(|_| p.rename(s.fs, &da, &a).or_else(|_| trasloca(p, s.fs, &da, &a))).and_then(|_| p.save()).is_ok()
    }

    fn togli(&mut self, rel: &str) -> bool {
        let path = in_casa(rel);
        let s = st();
        let Some(p) = s.pool.as_mut() else { return false };
        let r = match p.lookup(s.fs, &path).and_then(|i| p.stat(s.fs, i)) {
            Ok(x) if x.ftype == kintsugi::FileType::Dir => p.rmdir(s.fs, &path),
            Ok(_) => p.unlink(s.fs, &path),
            Err(Error::NotFound) => return true,
            Err(e) => Err(e),
        };
        // Una cartella con dentro qualcosa che la scrivania non vede (file nascosti) resta.
        let resta = matches!(r, Err(Error::NotEmpty));
        (r.is_ok() && p.save().is_ok()) || resta
    }

    fn numero(&mut self, rel: &str) -> u64 {
        let path = in_casa(rel);
        let v = &mut st().segui;
        v.push(path);
        DI_CASA | DI_SEGUI | (v.len() - 1) as u64
    }

    fn memoria(&self) -> usize {
        crate::mem::heap_free()
    }
}

/// I brani nella Musica di chi è entrato, e nelle cartelle lì dentro: cartella, nome, inizio, numero e grandezza. Le
/// registrazioni restano di Diapason.
pub fn musica_files() -> Vec<(String, String, Vec<u8>, u64, u64)> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    s.brani.clear();
    let Some(p) = s.pool.as_mut() else { return Vec::new() };
    let mut out = Vec::new();
    let mut cartelle = alloc::vec![String::new()];
    while let Some(c) = cartelle.pop() {
        for e in p.readdir(s.fs, in_musica(&c).trim_end_matches('/')).unwrap_or_default().into_iter().filter(|e| !e.name.starts_with('.')) {
            let nome = if c.is_empty() { e.name.clone() } else { format!("{c}/{}", e.name) };
            match e.ftype {
                kintsugi::FileType::File if out.len() < 512 => {
                    let Ok(size) = p.stat(s.fs, e.ino).map(|x| x.size) else { continue };
                    let Ok(b) = p.read(s.fs, e.ino, 0, TESTA_BRANO.min(size as usize)) else { continue };
                    out.push((c.clone(), e.name, b, musica_numero(&nome), size));
                }
                kintsugi::FileType::Dir if c.is_empty() && nome != "Diapason" => cartelle.push(nome),
                _ => {}
            }
        }
    }
    if !out.is_empty() {
        crate::console::puts(&format!("[musica] {} in casa\n", out.len()));
    }
    out
}

/// Cancella un file della Musica; una cartella rimasta vuota se ne va.
fn musica_via(nome: &str) {
    let path = in_musica(nome);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return };
    let _ = p.unlink(s.fs, &path);
    if let Some((c, _)) = nome.rsplit_once('/') {
        let _ = p.rmdir(s.fs, &in_musica(c));
    }
    let _ = p.save();
}

fn app_casa(id: &str) -> String {
    format!("/Library/Application Support/{id}/casa")
}

/// I file che un'app teneva per sé fino a dicembre 2026, in un pezzo solo.
pub fn app_vecchia(id: &str) -> Option<Vec<u8>> {
    read(&app_casa(id))
}

/// I file che un'app Linux, Windows o Mac tiene per sé: in questa cartella, uno per uno. Il numero è l'inode.
struct Casa {
    dir: String,
    /// C'è qualcosa da chiudere.
    nuovo: Cell<bool>,
}

pub fn app_home(id: &str) -> Option<Rc<dyn Store>> {
    let c = Casa { dir: format!("/Library/Application Support/{id}/home"), nuovo: Cell::new(false) };
    c.con(|p, fs| p.mkdir_all(fs, &c.dir))?;
    Some(Rc::new(c))
}

impl Casa {
    fn con<R>(&self, f: impl FnOnce(&mut Pool, DsId) -> Result<R, Error>) -> Option<R> {
        let s = st();
        f(s.pool.as_mut()?, s.fs).ok()
    }
    fn cambia(&self, f: impl FnOnce(&mut Pool, DsId) -> Result<(), Error>) -> bool {
        self.nuovo.set(true);
        self.con(f).is_some()
    }
    fn p(&self, path: &str) -> String {
        format!("{}/{path}", self.dir)
    }
    /// Fa `f` su `path`; se non riesce perché manca la cartella, la fa e riprova.
    fn dentro<R>(p: &mut Pool, fs: DsId, path: &str, f: impl Fn(&mut Pool) -> Result<R, Error>) -> Result<R, Error> {
        match (f(p), path.rsplit_once('/')) {
            (Err(Error::NotFound), Some((d, _))) => p.mkdir_all(fs, d).and_then(|_| f(p)),
            (r, _) => r,
        }
    }
}

impl Store for Casa {
    fn all(&self) -> Vec<Item> {
        let (mut v, mut dirs) = (Vec::new(), alloc::vec![String::new()]);
        while let Some(d) = dirs.pop() {
            for e in self.con(|p, fs| p.readdir(fs, &self.p(&d))).unwrap_or_default() {
                let path = if d.is_empty() { e.name } else { format!("{d}/{}", e.name) };
                let Some(x) = self.con(|p, fs| p.stat(fs, e.ino)) else { continue };
                let (what, to) = match e.ftype {
                    kintsugi::FileType::Dir => (What::Dir, None),
                    kintsugi::FileType::File => (What::File, None),
                    kintsugi::FileType::Symlink => (What::Link, self.con(|p, fs| p.readlink(fs, &self.p(&path)))),
                };
                if what == What::Dir {
                    dirs.push(path.clone());
                }
                v.push(Item { path, n: e.ino, stat: Stat { what, size: x.size, mtime: x.mtime.max(0) as u64 * 1_000_000_000, exec: x.mode & 0o100 != 0 }, to: to.unwrap_or_default() });
            }
        }
        v
    }
    fn read(&self, n: u64, off: u64, len: usize) -> Vec<u8> {
        self.con(|p, fs| p.read(fs, n, off, len)).unwrap_or_default()
    }
    fn write(&self, n: u64, off: u64, b: &[u8]) -> bool {
        self.room().0 >= b.len() as u64 && self.cambia(|p, fs| p.write(fs, n, off, b).map(|_| ()))
    }
    fn resize(&self, n: u64, len: u64) -> bool {
        self.cambia(|p, fs| p.truncate(fs, n, len))
    }
    fn make(&self, path: &str, what: What, to: &str) -> Option<u64> {
        let path = self.p(path);
        self.nuovo.set(true);
        self.con(|p, fs| {
            Self::dentro(p, fs, &path, |p| match what {
                What::Dir => p.mkdir(fs, &path),
                // C'è già: l'ha fatto adesso un'altra finestra della stessa app, e vince l'ultima che scrive.
                What::File => p.create(fs, &path).or_else(|e| if e == Error::Exists { p.lookup(fs, &path).and_then(|i| p.truncate(fs, i, 0).map(|_| i)) } else { Err(e) }),
                What::Link => p.symlink(fs, &path, to),
            })
        })
    }
    fn rename(&self, from: &str, to: &str) -> bool {
        let (a, b) = (self.p(from), self.p(to));
        self.cambia(|p, fs| Self::dentro(p, fs, &b, |p| p.lookup(fs, &a).ok().map_or(Err(Error::Exists), |_| p.rename(fs, &a, &b))))
    }
    fn remove(&self, path: &str) -> bool {
        let f = self.p(path);
        self.cambia(|p, fs| p.unlink(fs, &f).or_else(|_| p.rmdir(fs, &f)))
    }
    fn set_exec(&self, path: &str, on: bool) {
        self.cambia(|p, fs| p.chmod(fs, &self.p(path), if on { 0o755 } else { 0o644 }, 0, 0));
    }
    /// Un ventesimo del disco, al massimo 256 MB, resta al sistema.
    fn room(&self) -> (u64, u64) {
        self.con(|p, fs| p.available(fs).map(|f| (f, p.space().1))).map_or((0, 0), |(f, all)| (f.saturating_sub((all / 20).min(256 << 20)), all))
    }
    fn sync(&self) {
        if self.nuovo.replace(false) {
            self.con(|p, _| p.save());
        }
    }
}

/// Toglie una cartella con tutto quello che contiene.
fn togli(p: &mut Pool, fs: DsId, dir: String) {
    let _t = crate::misure::qui(crate::misure::FILE);
    let mut dirs = alloc::vec![dir];
    let mut i = 0;
    while let Some(d) = dirs.get(i).cloned() {
        for e in p.readdir(fs, &d).unwrap_or_default() {
            let f = format!("{d}/{}", e.name);
            if e.ftype == kintsugi::FileType::Dir {
                dirs.push(f);
            } else {
                let _ = p.unlink(fs, &f);
            }
        }
        i += 1;
    }
    dirs.iter().rev().for_each(|d| _ = p.rmdir(fs, d));
}

/// Seme della chiave con cui questo computer firma le app che prepara: nasce la prima volta che serve.
pub fn app_seed() -> Option<[u8; 32]> {
    const F: &str = "/Library/PackageKey";
    if let Some(b) = read(F) {
        return b.try_into().ok();
    }
    let k = crate::rng::bytes32();
    write(F, &k).then_some(k)
}

pub fn app_op(o: haiku_desk::pacchetti::Op) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    use haiku_desk::pacchetti::Op;
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    let temp = |id: &str| format!("/Applications/.{id}.nuova");
    let r = match o {
        // A pezzi: niente `sync` a ogni pezzo, ci pensa il pool quando ne ha abbastanza in memoria.
        Op::Pezzo(id, at, b) => {
            let f = temp(id);
            let ino = if at > 0 {
                p.lookup(s.fs, &f)
            } else {
                let _ = p.unlink(s.fs, &f);
                p.mkdir_all(s.fs, "/Applications/.Trash").and_then(|_| p.create(s.fs, &f)).and_then(|i| p.share(s.fs, i).map(|_| i))
            };
            return ino.and_then(|i| p.write(s.fs, i, at, b)).is_ok();
        }
        Op::Metti(id) => p.save().and_then(|_| p.rename(s.fs, &temp(id), &app_file(id, false))),
        Op::Lascia(id) => p.unlink(s.fs, &temp(id)),
        Op::Casa(id) => p.unlink(s.fs, &app_casa(id)),
        // Scrittura completa su un file a parte, poi il nome: a metà resta l'app di prima.
        Op::Scrivi(id, b) => {
            let temp = temp(id);
            let r = p.mkdir_all(s.fs, "/Applications/.Trash").and_then(|_| p.write_file(s.fs, &temp, b)).and_then(|_| p.save()).and_then(|_| p.rename(s.fs, &temp, &app_file(id, false)));
            if r.is_err() {
                let _ = p.unlink(s.fs, &temp);
            }
            r
        }
        Op::Sposta(id, cestino) => p.rename(s.fs, &app_file(id, !cestino), &app_file(id, cestino)),
        Op::Togli(id, cestino) => p.unlink(s.fs, &app_file(id, cestino)),
        Op::Dati(id) => {
            togli(p, s.fs, format!("/Library/Application Support/{id}"));
            // Cookie e dati di un sito installato (`Storage::dentro`).
            if let Some(h) = &s.home {
                let (dir, capo) = (format!("{h}/Library/Web"), format!("app.{id}."));
                for e in p.readdir(s.fs, &dir).unwrap_or_default().into_iter().filter(|e| e.name.starts_with(&capo)) {
                    togli(p, s.fs, format!("{dir}/{}", e.name));
                }
            }
            Ok(())
        }
    };
    r.and_then(|_| p.save()).is_ok()
}

/// All'avvio: ogni app su disco (id, quanti byte, nel Cestino). Toglie i resti di una scrittura interrotta.
pub fn apps() -> Vec<(String, u64, bool)> {
    let s = st();
    let mut v = Vec::new();
    let Some(p) = s.pool.as_mut() else { return v };
    for (dir, cestino) in [("/Applications", false), ("/Applications/.Trash", true)] {
        for e in p.readdir(s.fs, dir).unwrap_or_default() {
            let path = format!("{dir}/{}", e.name);
            if e.name.starts_with('.') && e.name.ends_with(".nuova") {
                let _ = p.unlink(s.fs, &path);
            } else if let (Some(id), Ok(x)) = (e.name.strip_suffix(".hpk"), p.lookup(s.fs, &path).and_then(|i| p.stat(s.fs, i))) {
                // I file che aveva ancora aperti dopo averli tolti, quando il computer si è spento.
                togli(p, s.fs, format!("/Library/Application Support/{id}/home/{}", haiku_cushion::files::GONE));
                v.push((id.into(), x.size, cestino));
            }
        }
    }
    v
}

/// Copia nel pool i documenti iniziali (dal disco di avvio HAIKUFS1).
pub fn import(files: &[(&str, &str)]) -> usize {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return 0 };
    let mut n = 0;
    for (name, text) in files {
        if p.write_file(s.fs, &format!("{}/{}", DOCS, name), text.as_bytes()).is_ok() {
            n += 1;
        }
    }
    let _ = p.save();
    n
}

/// Documenti di testo dell'utente per la scrivania (nome, testo), letti dal pool.
pub fn documents() -> &'static [(&'static str, &'static str)] {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return &[] };
    let Ok(list) = p.readdir(s.fs, DOCS) else { return &[] };
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for e in list {
        if e.ftype != kintsugi::FileType::File {
            continue;
        }
        let Ok(mut b) = p.read_file(s.fs, &format!("{}/{}", DOCS, e.name)) else { continue };
        b.truncate(DOC_MAX);
        let text = String::from_utf8(b).unwrap_or_else(|_| String::from("(contenuto non testuale)"));
        out.push((Box::leak(e.name.into_boxed_str()), Box::leak(text.into_boxed_str())));
    }
    Box::leak(out.into_boxed_slice())
}

/// Spazio della suite Office, separato dal ponte legacy a 8 KiB di /documenti.
/// Il percorso /carta resta per mantenere accessibili i documenti esistenti.
/// Un file per documento, non un'immagine dell'intero file manager.
/// Documenti dell'utente: `Documents` della sua casa cifrata, o `/carta` se non c'è.
fn carta_dir() -> String {
    st().home.as_ref().map_or_else(|| CARTA.into(), |h| format!("{}/Documents", h))
}

/// Il servizio dei file a pezzi (docs/servizio-file.md) sulla casa di chi è entrato.
pub const SERVIZIO: Servizio = Servizio {
    apri: |path, modo| if path.starts_with("casa:/") { file_open(path, modo) } else { usbvol::apri(path, modo) },
    leggi: |h, off, buf| {
        if h & usbvol::MANIGLIA != 0 {
            return usbvol::leggi(h, off, buf);
        }
        let got = files(|f, p, _| f.read(p, h as usize, off, buf.len()).ok())??;
        buf[..got.len()].copy_from_slice(&got);
        Some(got.len())
    },
    scrivi: |h, off, data| {
        if h & usbvol::MANIGLIA != 0 {
            return usbvol::scrivi(h, off, data);
        }
        files(|f, p, _| f.write(p, h as usize, off, data).is_ok()).unwrap_or(false)
    },
    misura: |h| if h & usbvol::MANIGLIA != 0 { usbvol::misura(h) } else { files(|f, p, _| f.size(p, h as usize).ok())? },
    chiudi: |h, keep| {
        if h & usbvol::MANIGLIA != 0 {
            return usbvol::chiudi(h, keep);
        }
        files(|f, p, _| f.close(p, h as usize, keep).is_ok()).unwrap_or(false)
    },
    spazio: |v| if v == "casa:" { files(|_, p, _| p.space()) } else { usbvol::spazio(v) },
    cartella: usbvol::cartella,
    rinomina: usbvol::rinomina,
    togli: usbvol::togli,
    voce: usbvol::voce,
    espelli: usbvol::espelli,
    errore: usbvol::errore,
};

fn files<R>(f: impl FnOnce(&mut kintsugi::service::Files, &mut Pool, DsId) -> R) -> Option<R> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    Some(f(&mut s.files, s.pool.as_mut()?, s.fs))
}

/// `casa:/…` sta nella casa di chi è entrato (senza utenti in `/carta`) e non ne esce.
fn file_open(path: &str, modo: Modo) -> Option<u64> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let path = match path.strip_prefix("impostazioni:/") {
        // Solo i nomi di `salvate::VOCI`, in `/Library`.
        Some(n) => format!("/Library/{}", haiku_desk::salvate::VOCI.iter().find(|v| v.nome == n)?.nome),
        None => {
            let rel = path.strip_prefix("casa:/")?;
            if !rel.split('/').all(|p| !p.is_empty() && !p.starts_with('.')) {
                return None;
            }
            format!("{}/{}", st().home.as_deref().unwrap_or(CARTA), rel)
        }
    };
    let mode = match modo {
        Modo::Leggi => Mode::Read,
        Modo::Nuovo => Mode::New,
        Modo::Sostituisci => Mode::Replace,
        Modo::Modifica => Mode::Modify,
    };
    files(|f, p, ds| {
        if matches!(mode, Mode::New | Mode::Replace) {
            p.mkdir_all(ds, path.rsplit_once('/')?.0).ok()?;
        }
        f.open(p, ds, &path, mode).ok().map(|h| h as u64)
    })?
}

/// Le versioni di un documento rimaste nelle copie automatiche (minuti dal 1/1/2026, contenuto): al massimo 12 e
/// 8 MB in tutto.
pub fn carta_copies(name: &str) -> Vec<(u32, Vec<u8>)> {
    let _t = crate::misure::qui(crate::misure::FILE);
    if !carta_name(name) {
        return Vec::new();
    }
    let path = format!("{}/{}", carta_dir(), name);
    let s = st();
    let (Some(p), fs) = (s.pool.as_mut(), s.fs) else { return Vec::new() };
    let mut left = 8u64 << 20;
    let mut out = Vec::new();
    for v in p.versions(fs, &path, 12).unwrap_or_default() {
        if v.size > left.min(CARTA_MAX) {
            continue;
        }
        if let Ok(b) = p.read_version(fs, v.snap, &path) {
            left -= v.size;
            out.push(((v.mtime - 1_767_225_600).max(0) as u32 / 60, b));
        }
    }
    out
}

pub fn carta_write(name: &str, data: &[u8], replace: bool) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let root = carta_dir();
    let s = st();
    s.pool.as_mut().is_some_and(|p| carta::write(p, s.fs, &root, name, data, replace))
}

/// Un file di `~/Library` dell'utente della sessione, nella casa cifrata: `Tables` (i tavoli: nomi e fogli aperti),
/// `Seals` (le versioni dei documenti).
pub fn library_read(nome: &str) -> Option<Vec<u8>> {
    let s = st();
    let h = s.home.clone()?;
    s.pool.as_mut()?.read_file(s.fs, &format!("{}/Library/{}", h, nome)).ok()
}

pub fn library_write(nome: &str, data: &[u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let (Some(h), Some(p)) = (s.home.clone(), s.pool.as_mut()) else { return false };
    p.mkdir_all(s.fs, &format!("{}/Library", h)).is_ok() && p.write_file(s.fs, &format!("{}/Library/{}", h, nome), data).and_then(|_| p.save()).is_ok()
}

/// Cookie e dati dei siti di chi ha la casa aperta adesso, in `~/Library/Web`. La cartella si decide qui: quello che
/// resta da scrivere quando entra un'altra persona non finisce in casa sua.
struct Siti(String);

pub fn siti() -> web::storage::Storage {
    let casa = st().home.as_ref();
    casa.map_or_else(Default::default, |h| web::storage::Storage::on(Rc::new(Siti(format!("{h}/Library/Web")))))
}

impl Siti {
    fn con<T>(&self, nome: &str, f: impl FnOnce(&mut Pool, DsId, &str) -> Result<T, Error>) -> Option<T> {
        let s = st();
        f(s.pool.as_mut()?, s.fs, &format!("{}/{}", self.0, nome)).ok()
    }
}

impl web::vault::Disk for Siti {
    fn list(&self, head: &str) -> Vec<(String, u64)> {
        let v = self.con("", |p, fs, _| {
            let v = p.readdir(fs, &self.0)?.into_iter().filter(|e| e.name.starts_with(head));
            v.map(|e| Ok((e.name, p.stat(fs, e.ino)?.size))).collect()
        });
        v.unwrap_or_default()
    }
    fn read(&self, nome: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        self.con(nome, |p, fs, path| p.lookup(fs, path).and_then(|i| p.read(fs, i, at, n)))
    }
    fn write(&self, nome: &str, at: u64, b: &[u8]) -> bool {
        let r = self.con(nome, |p, fs, path| {
            let ino = match p.lookup(fs, path) {
                Err(Error::NotFound) => {
                    p.mkdir_all(fs, &self.0)?;
                    p.create(fs, path)?
                }
                i => i?,
            };
            match p.stat(fs, ino)?.size {
                n if n < at => return Err(Error::Invalid),
                n if n > at => p.truncate(fs, ino, at)?,
                _ => {}
            }
            p.write(fs, ino, at, b)
        });
        r.is_some()
    }
    fn remove(&self, nome: &str) {
        self.con(nome, |p, fs, path| p.unlink(fs, path));
    }
    fn sync(&self) -> bool {
        self.con("", |p, _, _| p.save()).is_some()
    }
    fn room(&self) -> u64 {
        self.con("", |p, fs, _| p.available(fs)).unwrap_or(0)
    }
}

/// Documenti con le sottocartelle (nome relativo, `Lavoro/Nota.md`): fino a 512 file e 16 MB.
pub fn carta_files() -> Vec<(String, Vec<u8>)> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let root = carta_dir();
    let s = st();
    s.pool.as_mut().map_or_else(Vec::new, |p| carta::files(p, s.fs, &root))
}

/// Le foto in `Pictures` di chi ha la casa aperta: nome, numero (`Fs::fetch`) e grandezza.
pub fn photo_files() -> Vec<(String, u64, u64)> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    s.foto.clear();
    let Some(dir) = s.home.as_ref().map(|h| format!("{}/Pictures", h)) else { return Vec::new() };
    let Some(p) = s.pool.as_mut() else { return Vec::new() };
    let Ok(list) = p.readdir(s.fs, &dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in list {
        let n = e.name.to_ascii_lowercase();
        if e.ftype != kintsugi::FileType::File || e.name.starts_with('.') || ![".jpg", ".jpeg", ".png", ".webp"].iter().any(|x| n.ends_with(x)) { continue; }
        let Some(size) = p.stat(s.fs, e.ino).ok().map(|f| f.size).filter(|&n| n <= 8 << 20) else { continue };
        out.push((e.name, DI_CASA | DI_FOTO | s.foto.len() as u64, size));
        s.foto.push(out[out.len() - 1].0.clone());
        if out.len() == FOTO_MAX { break; }
    }
    out
}

/// Riempie `o` dal byte `at` del file di casa numero `h`.
pub fn casa_pezzo(h: u64, at: u64, o: &mut [u8]) -> Result<(), &'static str> {
    let n = (h & !(DI_CASA | DI_FOTO | DI_SEGUI)) as usize;
    let path = if h & (DI_FOTO | DI_SEGUI) == DI_SEGUI {
        st().segui.get(n).cloned()
    } else if h & DI_FOTO != 0 {
        foto_path(h)
    } else {
        st().brani.get(n).map(|n| in_musica(n))
    };
    let path = path.ok_or("Il file non c'è più")?;
    let s = st();
    let p = s.pool.as_mut().ok_or("Il disco non risponde")?;
    let ino = p.lookup(s.fs, &path).map_err(|_| "Il file non c'è più")?;
    let b = p.read(s.fs, ino, at, o.len()).ok().filter(|b| b.len() == o.len()).ok_or("Il disco non risponde")?;
    o.copy_from_slice(&b);
    Ok(())
}

fn foto_path(h: u64) -> Option<String> {
    let s = st();
    let nome = s.foto.get((h & !(DI_CASA | DI_FOTO)) as usize)?;
    Some(format!("{}/Pictures/{nome}", s.home.as_ref()?))
}

/// I primi `n` byte della foto numero `h`; tutta con `usize::MAX`.
pub fn foto_leggi(h: u64, n: usize) -> Result<Vec<u8>, &'static str> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let path = foto_path(h).ok_or("Il file non c'è più")?;
    let s = st();
    let p = s.pool.as_mut().ok_or("Il disco non risponde")?;
    let ino = p.lookup(s.fs, &path).map_err(|_| "Il file non c'è più")?;
    let size = p.stat(s.fs, ino).map_err(|_| "Il disco non risponde")?.size as usize;
    p.read(s.fs, ino, 0, n.min(size)).map_err(|_| "Il disco non risponde")
}

/// La voce di `Library/Thumbnails` di una foto: cambia la grandezza, cambia il nome.
pub fn foto_voce(h: u64, size: u64) -> String {
    format!("{size} {}", st().foto.get((h & !(DI_CASA | DI_FOTO)) as usize).map_or("", |n| n))
}

/// La grandezza della foto numero `h` adesso.
pub fn foto_lunga(h: u64) -> Option<u64> {
    let path = foto_path(h)?;
    let s = st();
    let p = s.pool.as_mut()?;
    p.lookup(s.fs, &path).and_then(|i| p.stat(s.fs, i)).ok().map(|x| x.size)
}

/// `n` byte di un file di `~/Library` dal byte `at` (meno, se finisce prima).
pub fn library_pezzo(nome: &str, at: u64, n: usize) -> Option<Vec<u8>> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let h = s.home.clone()?;
    let p = s.pool.as_mut()?;
    let ino = p.lookup(s.fs, &format!("{h}/Library/{nome}")).ok()?;
    let size = p.stat(s.fs, ino).ok()?.size;
    p.read(s.fs, ino, at, n.min(size.saturating_sub(at) as usize)).ok()
}

/// Tiene di un file di `~/Library` solo i tratti dati (posizione, lunghezza), in fila.
pub fn library_tieni(nome: &str, tratti: &[(u64, u32)]) -> bool {
    let nuovo = format!("{nome}.new");
    let s = st();
    let (Some(h), Some(p)) = (s.home.clone(), s.pool.as_mut()) else { return false };
    let (da, a) = (format!("{h}/Library/{nome}"), format!("{h}/Library/{nuovo}"));
    let _ = p.unlink(s.fs, &a);
    let mut fai = || {
        let (vecchio, ino) = (p.lookup(s.fs, &da)?, p.create(s.fs, &a)?);
        let mut fine = 0;
        for &(at, n) in tratti {
            let d = p.read(s.fs, vecchio, at, n as usize)?;
            p.write(s.fs, ino, fine, &d)?;
            fine += n as u64;
        }
        p.unlink(s.fs, &da)?;
        p.rename(s.fs, &a, &da)?;
        p.sync()
    };
    fai().is_ok()
}

/// In fondo a un file di `~/Library`; `salva` porta tutto sul disco. Torna dove ha scritto.
pub fn library_append(nome: &str, data: &[u8], salva: bool) -> Option<u64> {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let (Some(h), Some(p)) = (s.home.clone(), s.pool.as_mut()) else { return None };
    let path = format!("{h}/Library/{nome}");
    let mut fai = || {
        let ino = match p.lookup(s.fs, &path) {
            Err(Error::NotFound) => p.mkdir_all(s.fs, &format!("{h}/Library")).and_then(|_| p.create(s.fs, &path))?,
            i => i?,
        };
        let at = p.stat(s.fs, ino)?.size;
        p.write(s.fs, ino, at, data)?;
        if salva {
            p.save()?;
        }
        Ok::<_, Error>(at)
    };
    fai().ok()
}

/// Scatti e video della Fotocamera in `Pictures` della casa (cifrata) della persona. Falso se non
/// c'è una casa aperta o il nome non è semplice.
pub fn photo_write(name: &str, data: &[u8]) -> bool {
    let _t = crate::misure::qui(crate::misure::FILE);
    if name.is_empty() || name.starts_with('.') || name.contains('/') {
        return false;
    }
    let s = st();
    let Some(dir) = s.home.as_ref().map(|h| format!("{}/Pictures", h)) else { return false };
    let Some(p) = s.pool.as_mut() else { return false };
    let ok = p.mkdir_all(s.fs, &dir).is_ok() && p.write_file(s.fs, &format!("{}/{}", dir, name), data).is_ok();
    ok && p.save().is_ok()
}

/// Riporta su Kintsugi la cartella `/disco` del file manager (i documenti di `DOCS`):
/// scrive i file nuovi o cambiati, rimuove quelli cancellati. Le sottocartelle non si salvano.
pub fn save_docs<const N: usize>(v: &Vfs<N>) {
    let Some(d) = v.resolve(ROOT, "/disco") else { return };
    let s = st();
    let fs = s.fs;
    let Some(p) = s.pool.as_mut() else { return };
    let mut want: Vec<(String, &'static str)> = v
        .children(d)
        .filter(|&id| !v.is_dir(id))
        .map(|id| (String::from(v.name(id)), v.body(id)))
        .collect();
    if p.info(fs).is_ok_and(|i| i.nocase) {
        kintsugi::fold::distinct(want.iter_mut().map(|w| &mut w.0));
    }
    let _ = p.mkdir_all(fs, DOCS);
    let Ok(list) = p.readdir(fs, DOCS) else { return };
    for e in list.iter().filter(|e| e.ftype == kintsugi::FileType::File) {
        if !want.iter().any(|(w, _)| *w == e.name) {
            let _ = p.unlink(fs, &format!("{}/{}", DOCS, e.name));
        }
    }
    for (name, body) in &want {
        let path = format!("{}/{}", DOCS, name);
        if p.read_file(fs, &path).ok().as_deref() == Some(body.as_bytes()) {
            continue;
        }
        let _ = p.write_file(fs, &path, body.as_bytes());
    }
    let _ = p.save();
}

/// File del pool per i protocolli di rete (`haiku_server::vfs::Store`). I percorsi arrivano già
/// puliti da `Gate`. `/volumi/NOME/...` è il volume NOME; tutto il resto è il volume di sistema.
/// Un volume cifrato non sbloccato non si apre: le richieste ricevono «non trovato».
pub struct PoolStore;

use haiku_server::vfs::FsError;

impl PoolStore {
    /// Il volume `name` esiste nel pool.
    pub fn volume(name: &str) -> Option<DsId> {
        st().pool.as_ref()?.find(name)
    }

    fn route(path: &str) -> Option<(DsId, String)> {
        let p = st().pool.as_ref()?;
        if let Some(rest) = path.strip_prefix("/volumi/") {
            let (name, inner) = match rest.split_once('/') {
                Some((n, i)) => (n, format!("/{i}")),
                None => (rest, String::from("/")),
            };
            return Some((p.find(name)?, inner));
        }
        Some((st().fs, String::from(path)))
    }

    /// Una modifica a nome di `who`, salvata.
    fn change(path: &str, who: Option<haiku_server::Uid>, f: impl FnOnce(&mut Pool, DsId, &str) -> Result<(), Error>) -> Result<(), FsError> {
        let (ds, path) = Self::route(path).ok_or(FsError::Failed)?;
        let p = st().pool.as_mut().ok_or(FsError::Failed)?;
        p.set_owner(who.unwrap_or(0));
        let r = f(p, ds, &path).and_then(|_| p.save());
        p.set_owner(0);
        r.map(|_| ()).map_err(|e| if matches!(e, Error::Quota | Error::NoSpace) { FsError::Full } else { FsError::Failed })
    }
}

impl haiku_server::vfs::Store for PoolStore {
    fn stat(&mut self, path: &str) -> Option<haiku_server::vfs::Entry> {
        let (ds, path) = Self::route(path)?;
        let p = st().pool.as_mut()?;
        let ino = p.lookup(ds, &path).ok()?;
        let s = p.stat(ds, ino).ok()?;
        let name = path.rsplit('/').next().unwrap_or("");
        Some(haiku_server::vfs::Entry { name: String::from(name), dir: s.ftype == kintsugi::FileType::Dir, size: s.size })
    }
    fn list(&mut self, path: &str) -> Option<Vec<haiku_server::vfs::Entry>> {
        let (ds, path) = Self::route(path)?;
        let p = st().pool.as_mut()?;
        let es = p.readdir(ds, &path).ok()?;
        let mut out = Vec::new();
        for e in es {
            let s = p.stat(ds, e.ino).ok()?;
            out.push(haiku_server::vfs::Entry { name: e.name, dir: e.ftype == kintsugi::FileType::Dir, size: s.size });
        }
        Some(out)
    }
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let (ds, path) = Self::route(path)?;
        st().pool.as_mut()?.read_file(ds, &path).ok()
    }
    fn write(&mut self, path: &str, data: &[u8], who: Option<haiku_server::Uid>) -> Result<(), FsError> {
        Self::change(path, who, |p, ds, path| p.write_file(ds, path, data).map(|_| ()))
    }
    fn mkdir(&mut self, path: &str, who: Option<haiku_server::Uid>) -> Result<(), FsError> {
        Self::change(path, who, |p, ds, path| p.mkdir(ds, path).map(|_| ()))
    }
    fn remove(&mut self, path: &str) -> bool {
        let Some((ds, path)) = Self::route(path) else { return false };
        let Some(p) = st().pool.as_mut() else { return false };
        let dir = p.lookup(ds, &path).ok().and_then(|i| p.stat(ds, i).ok()).map(|s| s.ftype == kintsugi::FileType::Dir);
        let r = match dir {
            Some(true) => p.rmdir(ds, &path),
            Some(false) => p.unlink(ds, &path),
            None => return false,
        };
        r.and_then(|_| p.save()).is_ok()
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError> {
        let (a, from) = Self::route(from).ok_or(FsError::Failed)?;
        Self::change(to, None, |p, b, to| if a == b { p.rename(a, &from, to) } else { Err(Error::Invalid) })
    }
    fn may(&mut self, path: &str, acc: &haiku_server::Accounts, who: Option<haiku_server::Uid>, op: haiku_server::vfs::Op) -> bool {
        use haiku_server::vfs::Op;
        let Some((ds, path)) = Self::route(path) else { return false };
        let Some(p) = st().pool.as_mut() else { return false };
        let groups: Vec<u32> = who.and_then(|u| acc.user(u)).map_or(Vec::new(), |u| acc.groups().iter().map(|g| g.gid).filter(|g| u.in_group(*g)).collect());
        let s = kintsugi::acl::Subject { uid: who, groups: &groups };
        let r = match p.rights(ds, &path, &s) {
            Ok(r) => r,
            // Ciò che non c'è lo dice chi lo apre; ogni altro errore vuol dire no.
            Err(e) => return e == Error::NotFound,
        };
        match op {
            Op::Read => r.deny & acl::READ == 0,
            Op::Write => r.deny & acl::WRITE == 0,
            Op::AddFile => r.deny & acl::WRITE == 0,
            Op::AddDir => r.deny & acl::APPEND == 0,
            Op::Delete => {
                let dir = path.trim_end_matches('/').rsplit_once('/').map_or("/", |x| x.0);
                let up = p.rights(ds, dir, &s).unwrap_or(acl::Rights { allow: 0, deny: acl::ALL });
                r.deny & acl::DELETE == 0 && (r.allow & acl::DELETE != 0 || up.deny & acl::DELETE_CHILD == 0)
            }
        }
    }
}

/// Le cartelle dentro `path` (di una condivisione) e chi può usarle: `None` = come la condivisione.
pub fn folder_rules(path: &str) -> Vec<(String, haiku_desk::apps::server::Riservata)> {
    use haiku_server::Access;
    let Some((ds, path)) = PoolStore::route(path) else { return Vec::new() };
    let Some(p) = st().pool.as_mut() else { return Vec::new() };
    let mut out = Vec::new();
    for e in p.readdir(ds, &path).unwrap_or_default().into_iter().filter(|e| e.ftype == kintsugi::FileType::Dir) {
        let Ok(l) = p.acl(ds, &format!("{}/{}", path.trim_end_matches('/'), e.name)) else { continue };
        let own: Vec<_> = l.iter().filter(|a| !a.inherited).collect();
        let who = own.iter().filter(|a| a.allow).filter_map(|a| match a.who {
            acl::Who::User(u) => Some((u, if a.mask & acl::WRITE != 0 { Access::ReadWrite } else { Access::Read })),
            _ => None,
        });
        out.push((e.name, (!own.is_empty()).then(|| who.collect())));
    }
    out
}

/// Limite di una cartella (`uid` vuoto) o di un utente nel volume che la contiene: occupati e massimo, in
/// byte (massimo 0: nessuno).
pub fn space_limit(path: &str, uid: Option<u32>) -> (u64, u64) {
    let get = || -> Option<(u64, u64)> {
        let (ds, inner) = PoolStore::route(path)?;
        let p = st().pool.as_mut()?;
        let of = match uid {
            Some(u) => kintsugi::LimitOf::User(u),
            None => kintsugi::LimitOf::Dir(p.lookup(ds, &inner).ok()?),
        };
        p.limits(ds).ok()?.iter().find(|l| l.of == of).map(|l| (l.used, l.max))
    };
    get().unwrap_or_default()
}

pub fn set_space_limit(path: &str, uid: Option<u32>, max: u64) -> bool {
    let Some((ds, inner)) = PoolStore::route(path) else { return false };
    let Some(p) = st().pool.as_mut() else { return false };
    let r = match uid {
        Some(u) => p.set_user_limit(ds, u, max),
        None => p.set_dir_limit(ds, &inner, max),
    };
    let who = uid.map_or(String::from("cartella"), |u| format!("utente {u}"));
    match r.and_then(|_| p.save()) {
        Ok(_) => crate::console::puts(&format!("[ok] Kintsugi: {path}, {who}: limite {} MB\n", max >> 20)),
        Err(e) => {
            crate::console::puts(&format!("[errore] Kintsugi: limite di {path}, {who}: {}\n", why(e)));
            return false;
        }
    }
    true
}

/// Comincia a cercare i file cancellati sotto `path` che le copie hanno ancora, con `text` nel nome; la ricerca
/// di prima si ferma.
pub fn deleted_find(path: &str, text: &str) -> Option<u64> {
    let (ds, inner) = PoolStore::route(path)?;
    caccia(ds, &inner, text, Some(inner.trim_end_matches('/').into()))
}

fn caccia(ds: DsId, dir: &str, text: &str, base: Option<String>) -> Option<u64> {
    let s = st();
    let h = s.pool.as_mut()?.hunt(ds, dir, text).ok()?;
    s.cacce += 1;
    s.caccia = Some((s.cacce, h, base));
    Some(s.cacce)
}

/// Quelli della prossima copia; `None` alla fine o se la ricerca non è più questa.
pub fn deleted_next(n: u64) -> Option<Vec<haiku_desk::apps::server::Cancellato>> {
    let s = st();
    let (_, h, base) = s.caccia.as_mut().filter(|c| c.0 == n)?;
    let Some(l) = s.pool.as_mut().and_then(|p| p.hunt_step(h)) else {
        s.caccia = None;
        return None;
    };
    let nome = |path: &str| match &*base {
        Some(b) => path.strip_prefix(&b[..]).map(|p| p.trim_start_matches('/').into()),
        None => da_casa(path),
    };
    Some(l.into_iter().filter_map(|d| Some(haiku_desk::apps::server::Cancellato {
        nome: nome(&d.path)?,
        cartella: d.ftype == kintsugi::FileType::Dir,
        quando: ((d.mtime - 1_767_225_600).max(0) / 60) as u32,
        byte: d.size,
        copia: d.snap,
        file: d.file,
    })).collect())
}

/// Prova in QEMU: un file della condivisione, cancellato dopo una copia, si ritrova e torna.
#[cfg(feature = "nas-test")]
pub fn prova_cancellati() {
    use haiku_server::vfs::Store;
    let mut s = PoolStore;
    let f = "/volumi/Prova/Persi/lettera.txt";
    // I dati di prova si caricano due volte: alla seconda il file è già tornato.
    if s.stat(f).is_some() {
        return;
    }
    let _ = s.mkdir("/volumi/Prova/Persi", None);
    let _ = s.write(f, b"cara anna", None);
    let copia = PoolStore::volume("Prova").zip(st().pool.as_mut()).is_some_and(|(ds, p)| p.snapshot(ds, "prova").is_ok());
    let _ = s.remove(f);
    let trova = |t: &str| {
        let n = deleted_find("/volumi/Prova", t).unwrap_or(0);
        core::iter::from_fn(|| deleted_next(n)).flatten().collect::<Vec<_>>()
    };
    let l = trova("LETTERA");
    let ok = copia && s.stat(f).is_none() && l.len() == 1 && l[0].nome == "Persi/lettera.txt" && bring_back(f, l[0].copia) == Ok(1) && s.stat(f).is_some_and(|e| e.size == 9) && trova("").is_empty();
    crate::console::puts(if ok { "[ok] Kintsugi: file cancellato ritrovato nella copia\n" } else { "[ERRORE] Kintsugi: file cancellato non ritrovato\n" });
}

/// Rimette un file cancellato com'era nella copia `snap`. I nomi e la grandezza non finiscono sul log.
pub fn bring_back(path: &str, snap: u64) -> Result<u32, &'static str> {
    let (ds, inner) = PoolStore::route(path).ok_or("Non riuscito")?;
    riporta(ds, &inner, snap)
}

fn riporta(ds: DsId, path: &str, snap: u64) -> Result<u32, &'static str> {
    let p = st().pool.as_mut().ok_or("Non riuscito")?;
    p.bring_back(ds, snap, path).and_then(|n| p.save().map(|_| n)).map_err(|e| match e {
        Error::NoSpace => "Non c'è abbastanza spazio",
        Error::Quota => "Supera il limite di spazio",
        Error::Exists => "Lì c'è già un file con questo nome",
        Error::Invalid => "Era in una cassaforte cancellata: non si può rimettere",
        _ => "Non riuscito",
    })
}

/// Riserva una cartella a questi utenti, con tutto ciò che c'è dentro; `None` = come la condivisione.
pub fn set_folder_rules(path: &str, who: haiku_desk::apps::server::Riservata) -> bool {
    use haiku_server::Access;
    let Some((ds, inner)) = PoolStore::route(path) else { return false };
    let Some(p) = st().pool.as_mut() else { return false };
    let mut l = Vec::new();
    if let Some(who) = &who {
        for (u, a) in who.iter().filter(|x| x.1 != Access::None) {
            l.push(acl::Ace::new(true, acl::Who::User(*u), if *a == Access::ReadWrite { acl::ALL_READ | acl::ALL_WRITE } else { acl::ALL_READ }));
        }
        l.push(acl::Ace::new(false, acl::Who::Everyone, acl::ALL));
    }
    match p.set_acl(ds, &inner, &l).and_then(|_| p.save()) {
        Ok(_) => {
            crate::console::puts(&match who {
                Some(_) => format!("[ok] Kintsugi: {} riservata a {} utenti\n", path, l.len() - 1),
                None => format!("[ok] Kintsugi: {} non è più riservata\n", path),
            });
            true
        }
        Err(e) => {
            crate::console::puts(&format!("[errore] Kintsugi: regole di {}: {}\n", path, why(e)));
            false
        }
    }
}

/// Casa cifrata dell'utente, `/Users/<nome>`: cassaforte Kintsugi aperta dalla sua password, con
/// un secondo posto per la chiave di recupero (docs/users.md). Senza disco si entra senza casa.
pub fn home(name: &str, op: HomeOp) -> Home {
    let _t = crate::misure::qui(crate::misure::FILE);
    let s = st();
    let Some(p) = s.pool.as_mut() else { return Home::Opened };
    let (fs, dir) = (s.fs, format!("/Users/{}", name));
    let r = carta::casa(p, fs, &dir, op);
    match r {
        Ok(k) => {
            kprintln!(&format!("[ok] casa di {} aperta{}", name, if k.is_some() { ", chiave di recupero nuova" } else { "" }));
            // Un solo utente alla volta: la casa di prima si richiude.
            // Le maniglie aperte erano della casa di prima.
            s.files = kintsugi::service::Files::new();
            if let Some(old) = s.home.replace(dir).filter(|o| *o != format!("/Users/{}", name)) {
                let _ = p.lock(fs, &old);
            }
            k.map_or(Home::Opened, Home::Recovery)
        }
        Err(e) => {
            kprintln!(&format!("[avviso] casa di {}: {:?}", name, e));
            Home::Refused
        }
    }
}

// --------------------------------------------------------------------- manutenzione

/// Deframmentazione dei dischi rigidi: dopo mezzo minuto di riposo, un passo (al massimo 4 MB per disco) ogni
/// mezzo secondo, un giro ogni 7 giorni di accensione o al riavvio.
const DEFRAG_IDLE_US: u64 = 30_000_000;
/// Riposo dopo cui si vuota il registro dei salvataggi.
const LOG_IDLE_US: u64 = 10_000_000;
/// Copie automatiche: ogni quanto si guarda se è ora, e il riposo che serve.
const PLAN_EVERY_US: u64 = 60_000_000;
const PLAN_IDLE_US: u64 = 2_000_000;
/// Pool da cui le copie automatiche si accendono da sole, e il segno che la scelta è già fatta.
const PLAN_MIN: u64 = 8 << 30;
const PLAN_FILE: &str = "/sistema/copie";
const DEFRAG_STEP_US: u64 = 500_000;
const DEFRAG_EVERY_US: u64 = 7 * 24 * 3600 * 1_000_000;

/// Un passo della deframmentazione; vero se ha lavorato.
fn defrag(p: &mut Pool, now_us: u64) -> bool {
    static mut STATE: (u64, Option<kintsugi::Defrag>) = (0, None);
    // SAFETY: kernel a thread singolo, usata solo da qui.
    let (next, st) = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    if now_us < *next || !p.has_slow() {
        return false;
    }
    let d = st.get_or_insert_default();
    let done = p.defrag_step(d);
    *next = timer::now_us() + DEFRAG_STEP_US;
    match done {
        Ok(false) => return true,
        Ok(true) => kprintln!(&format!("[ok] Kintsugi: file in ordine sul disco rigido: {} KB spostati, {} salti in meno", d.moved * 4, d.joined)),
        Err(e) => kprintln!(&format!("[errore] Kintsugi: deframmentazione ferma: {}", why(e))),
    }
    *st = None;
    *next = now_us + DEFRAG_EVERY_US;
    true
}

/// Tiering (dati freddi sull'HDD, caldi sull'SSD) al massimo una volta al minuto.
const TIER_EVERY_US: u64 = 60_000_000;
/// Inattività prima del tiering, e prima della verifica programmata.
const TIER_IDLE_US: u64 = 10_000_000;
const SCRUB_IDLE_US: u64 = 120_000_000;
/// Blocchi da 4 KB spostati al massimo per giro di tiering (64 MB), a piccoli passi.
const TIER_BUDGET: u64 = 16_384;
/// Ogni quanto guardare se lo spazio libero è a pezzetti.
const COMPACT_EVERY_US: u64 = 600_000_000;
const SCRUB_FILE: &str = "/sistema/ultima-verifica";

use haiku_disks::gpt::Guid;
use haiku_disks::pool::{days, scrub_due, Protection};
use haiku_disks::relitto::Relitto;
use haiku_disks::smart::{verdict, Level, Smart};

/// Ogni quanto ricontrollare se la verifica è dovuta, per un sistema che resta acceso per giorni.
const SCRUB_RECHECK_US: u64 = 3_600_000_000;

/// Ogni quanto si rilegge la salute dei dischi (comandi veri al disco: non a ogni giro).
const SMART_EVERY_US: u64 = 3_600_000_000;

/// Avvisi nuovi sui dischi, da mostrare alla persona: titolo e testo.
pub fn alerts() -> Vec<(String, String)> {
    core::mem::take(&mut st().alerts)
}

/// Cambia a ogni disco collegato o scollegato: chi mostra l'elenco lo rilegge.
static CHANGES: AtomicU32 = AtomicU32::new(0);

pub fn changes() -> u32 {
    CHANGES.load(Ordering::Relaxed)
}

/// Il disco `dev` ha la partizione `part`.
pub fn holds(dev: Box<dyn haiku_blk::Block>, part: Option<Guid>) -> bool {
    let Some((b, g)) = BlkDisk::new(dev).zip(part) else { return false };
    let d: part::Shared = Rc::new(RefCell::new(Box::new(b)));
    has_part(&d, g)
}

fn has_part(d: &part::Shared, g: Guid) -> bool {
    haiku_disks::gpt::Table::read(d).is_ok_and(|(t, _)| t.parts.iter().any(|p| p.guid == g))
}

/// Il pool scrive ciò che ha in sospeso.
pub fn sync() {
    if let Some(p) = &mut st().pool {
        if let Err(e) = p.sync() {
            kprintln!(&format!("[errore] Kintsugi: salvataggio non riuscito ({:?})", e));
        }
    }
}

/// Il pool usa (o legge ancora) il disco `i`: il suo posto nell'elenco non si riusa.
fn in_pool(s: &State, i: usize) -> bool {
    s.members.iter().flatten().chain(&s.olds).any(|m| m.0 == i)
}

/// Disco collegato a sistema acceso: compare in Dischi. Non si monta e non si scrive nulla.
/// `system`: è il disco da cui il sistema è partito.
pub fn attach(name: &str, dev: Box<dyn haiku_blk::Block>, system: bool) -> bool {
    let model = String::from(dev.info().model.as_str().trim());
    let Some(b) = BlkDisk::new(dev) else { return false };
    let raw = Some(b.dev.clone());
    let e = Entry { name: name.into(), model, bus: Bus::Nvme, dev: Rc::new(RefCell::new(Box::new(b))), protected: Vec::new(), busy: false, boot: false, dead: false, external: true, system, raw, smart: None };
    let s = st();
    if !system {
        s.alerts.push(("Disco collegato".into(), format!("{}: lo trovi in Dischi", e.model)));
    }
    // Gli indici sono di tutti (pool, Dischi): si riusa il posto di un disco esterno andato via.
    match (0..s.disks.len()).find(|&i| s.disks[i].external && s.disks[i].dead && !in_pool(s, i)) {
        Some(i) => s.disks[i] = e,
        None => s.disks.push(e),
    }
    CHANGES.fetch_add(1, Ordering::Relaxed);
    haiku_desk::apps::dischi::CAMBI.fetch_add(1, Ordering::Relaxed);
    true
}

/// Il disco `name` se ne va. `asked`: c'è ancora, quindi il pool, se lo usa, scrive prima ciò che ha.
pub fn detach(name: &str, asked: bool) {
    let s = st();
    let Some(i) = s.disks.iter().position(|e| e.external && !e.dead && e.name == name) else { return };
    let used = in_pool(s, i);
    let mut safe = true;
    if asked && used {
        safe = s.pool.as_mut().is_none_or(|p| p.sync().is_ok());
    }
    let e = &mut s.disks[i];
    (e.dead, e.raw, e.smart) = (true, None, None);
    if asked && safe && !used {
        let t = format!("Ora puoi staccare {}", e.model);
        s.alerts.push(("Disco scollegato".into(), t));
    }
    while let Some(n) = s.disks.len().checked_sub(1).filter(|&n| s.disks[n].external && s.disks[n].dead && !in_pool(s, n)) {
        s.disks.truncate(n);
    }
    CHANGES.fetch_add(1, Ordering::Relaxed);
    haiku_desk::apps::dischi::CAMBI.fetch_add(1, Ordering::Relaxed);
}

/// Dischi del pool usciti a sistema acceso, o mancanti dall'avvio: registro e avviso, una volta.
fn watch_pool() {
    let s = st();
    let Some(p) = s.pool.as_ref() else { return };
    let missing = p.missing();
    for &n in missing.iter().filter(|n| !s.gone.contains(n)) {
        let name = s.labels.get(n).cloned().unwrap_or_default();
        if let Some(&Some((i, _))) = s.members.get(n) {
            s.disks[i].dead = true;
            kprintln!(&format!("[errore] Kintsugi: il disco {} del pool ({}) non risponde più: si va avanti senza", n + 1, name));
        }
        if p.spare_for(n).is_some() {
            continue; // ci pensa la scorta, qui sotto
        }
        let safe = p.datasets().iter().all(|d| d.kind != kintsugi::DsKind::Fs || d.props.copies > 1 || d.props.parity > 0);
        let tail = if safe { "i dati protetti ci sono" } else { "i volumi non protetti possono aver perso file" };
        s.alerts.push(("Manca un disco del pool".into(), format!("Sostituiscilo da Dischi: {} ({})", tail, name)));
    }
    s.gone = missing;
    // Una scorta che non risponde: si dice, ma il pool è intero.
    for (n, _) in p.spares().into_iter().filter(|x| !x.1) {
        if let Some(&Some((i, _))) = s.members.get(n) {
            if !s.disks[i].dead {
                s.disks[i].dead = true;
                kprintln!(&format!("[avviso] Kintsugi: il disco di scorta {} non risponde più", s.disks[i].name));
                s.alerts.push(("Il disco di scorta non risponde".into(), "I dati sono a posto: ricollegalo o cambialo da Dischi".into()));
            }
        }
    }
    if let Some(&Some((i, _))) = p.scia().filter(|x| !x.1).and_then(|(n, _)| s.members.get(n)) {
        if !s.disks[i].dead {
            s.disks[i].dead = true;
            kprintln!(&format!("[avviso] Kintsugi: la memoria veloce {} non risponde più", s.disks[i].name));
            s.alerts.push(("La memoria veloce non risponde".into(), "I dati ci sono tutti, ma i dischi vanno più piano: ricollegala o cambiala da Dischi".into()));
        }
    }
    use_spares();
}

/// Mette le scorte al posto dei dischi che mancano.
fn use_spares() {
    let s = st();
    for n in s.gone.clone() {
        let Some(p) = s.pool.as_mut() else { return };
        let Some(k) = p.spare_for(n).filter(|k| !s.tried.contains(&(n, *k))) else { continue };
        s.tried.push((n, k));
        let r = p.use_spare(n);
        // Anche se il giro non è partito, la scorta può essere già entrata.
        if p.spares().iter().any(|x| x.0 == k) || p.missing().contains(&n) {
            kprintln!(&format!("[errore] Kintsugi: la scorta non è entrata ({:?})", r.err()));
            s.alerts.push(("Manca un disco del pool".into(), "La scorta non è entrata: sostituisci il disco da Dischi".into()));
            continue;
        }
        s.olds.extend(s.members[n].take());
        let_go();
        s.members[n] = s.members[k].take();
        s.labels[n] = core::mem::take(&mut s.labels[k]);
        s.gone.retain(|x| *x != n);
        s.tried.clear();
        s.work = Some(Work::Replace(n));
        kprintln!(&format!("[ok] Kintsugi: la scorta {} è entrata al posto del disco {} del pool: si ricostruisce", s.labels[n], n + 1));
        s.alerts.push(("Un disco si è rotto, la scorta è entrata".into(), "I dati si ricostruiscono da soli: poi cambia il disco rotto".into()));
    }
}

/// Legge la salute dei dischi che la danno. Avvisa quando peggiora.
fn watch_health() {
    let s = st();
    for e in s.disks.iter_mut().filter(|e| !e.dead) {
        let Some(raw) = &e.raw else { continue };
        let Ok(Some(h)) = raw.borrow_mut().health() else { continue };
        let old = e.smart.replace(h).map_or(Level::Good, |o| verdict(&o).0);
        let (lv, msg, _) = verdict(&h);
        if lv > old {
            kprintln!(&format!("[avviso] {} ({}): {}", e.name, e.model, msg));
            s.alerts.push((format!("Disco {}", e.model), msg.into()));
        }
    }
    // Il pool consuma di più l'SSD già più consumato: così non si rompono tutti insieme.
    if let Some(p) = s.pool.as_mut() {
        for (slot, m) in s.members.iter().enumerate() {
            let used = m.and_then(|m| s.disks.get(m.0)?.smart?.percent_used);
            p.set_wear(slot, used.unwrap_or(0));
        }
    }
}

/// Manutenzione del pool di sistema, dal ciclo della scrivania. `idle_us`: tempo dall'ultimo input.
/// Lavora solo a sistema fermo, a piccoli passi.
/// L'ora per le date dei file: l'orologio si legge una volta al minuto, in mezzo conta il timer.
pub fn clock(now_us: u64) {
    static mut BASE: (u64, u64) = (0, 0);
    // SAFETY: kernel a thread singolo, usata solo da qui.
    let b = unsafe { &mut *core::ptr::addr_of_mut!(BASE) };
    if b.0 == 0 || now_us >= b.1 + 60_000_000 {
        *b = (crate::rtc::unix(), now_us);
    }
    if let Some(p) = st().pool.as_mut() {
        p.set_time((b.0 + (now_us - b.1) / 1_000_000) as i64);
    }
}

pub fn housekeeping(now_us: u64, idle_us: u64) {
    let _t = crate::misure::qui(crate::misure::FILE);
    clock(now_us);
    static mut NEXT_TIER: u64 = 0;
    static mut NEXT_COMPACT: u64 = 0;
    static mut NEXT_SCRUB: u64 = 0;
    static mut NEXT_SMART: u64 = 0;
    static mut NEXT_PLAN: u64 = 0;
    watch_pool();
    let_go();
    cover_work(now_us, idle_us);
    // SAFETY: kernel a thread singolo, usata solo da qui.
    let next_smart = unsafe { &mut *core::ptr::addr_of_mut!(NEXT_SMART) };
    if now_us >= *next_smart {
        *next_smart = now_us + SMART_EVERY_US;
        watch_health();
    }
    if let Some(g) = st().pool.as_ref().and_then(|p| p.progress()) {
        // Un lavoro per volta: gli altri aspettano. Riordinare si fa solo a sistema fermo, e intanto non ferma
        // le copie automatiche e il resto.
        if !g.tidy || idle_us >= TIER_IDLE_US {
            return work(idle_us);
        }
    }
    crate::system::step(now_us, idle_us);
    let Some(p) = st().pool.as_mut() else { return };
    // SAFETY: kernel a thread singolo, usate solo da qui.
    let (next_tier, next_scrub) = unsafe { (&mut *core::ptr::addr_of_mut!(NEXT_TIER), &mut *core::ptr::addr_of_mut!(NEXT_SCRUB)) };
    if idle_us >= TIER_IDLE_US && now_us >= *next_tier {
        *next_tier = now_us + TIER_EVERY_US;
        match p.start_maintain(TIER_BUDGET) {
            Ok(r) if r.promoted > 0 => kprintln!(&format!("[ok] Kintsugi: tiering, {} blocchi sull'SSD", r.promoted)),
            Ok(_) => {}
            Err(e) => kprintln!(&format!("[avviso] Kintsugi: tiering non riuscito ({:?})", e)),
        }
        // SAFETY: kernel a thread singolo, usata solo da qui.
        let next_compact = unsafe { &mut *core::ptr::addr_of_mut!(NEXT_COMPACT) };
        if p.progress().is_none() && now_us >= *next_compact {
            *next_compact = now_us + COMPACT_EVERY_US;
            match p.start_compact() {
                Ok(true) => *next_compact = now_us,
                Ok(false) => {}
                Err(e) => kprintln!(&format!("[avviso] Kintsugi: spazio libero non compattato: {}", why(e))),
            }
        }
        if p.progress().is_some() {
            st().work = Some(Work::Tidy);
            return;
        }
    }
    // SAFETY: kernel a thread singolo, usata solo da qui.
    let next_plan = unsafe { &mut *core::ptr::addr_of_mut!(NEXT_PLAN) };
    if idle_us >= PLAN_IDLE_US && now_us >= *next_plan {
        // Uno per volta; finché ce n'è, al giro dopo.
        *next_plan = now_us + PLAN_EVERY_US;
        match p.plan_step() {
            Ok(None) => {}
            Ok(Some(x)) => {
                *next_plan = now_us;
                kprintln!(&match x {
                    Planned::Made(n) => format!("[ok] Kintsugi: copia automatica {}", n),
                    Planned::Dropped(n) => format!("[ok] Kintsugi: tolta la copia automatica {}", n),
                });
                return;
            }
            Err(e) => kprintln!(&format!("[errore] Kintsugi: copie automatiche: {}", why(e))),
        }
    }
    if idle_us >= LOG_IDLE_US && p.logged() {
        // A sistema fermo i salvataggi passano dal registro al loro posto: libera ciò che non serve più.
        if let Err(e) = p.sync() {
            kprintln!(&format!("[errore] Kintsugi: chiusura della transazione non riuscita ({:?})", e));
        }
        return;
    }
    if idle_us >= DEFRAG_IDLE_US && defrag(p, now_us) {
        return;
    }
    if idle_us >= SCRUB_IDLE_US && now_us >= *next_scrub {
        // Al primo riposo dopo l'avvio, poi una volta l'ora: la data scritta evita i doppioni.
        *next_scrub = now_us + SCRUB_RECHECK_US;
        let (y, m, d, ..) = rtc::datetime();
        if !scrub_due(last_scrub(), days(y, m, d)) {
            return;
        }
        recount_limits();
        if let Err(e) = start_check(false) {
            kprintln!(&format!("[errore] Kintsugi: verifica programmata non riuscita: {}", e));
        }
    }
}

/// I conti dei limiti di spazio, rifatti dai file: un sistema più vecchio, avviato dall'altro slot, non li tiene.
fn recount_limits() {
    let Some(p) = st().pool.as_mut() else { return };
    let vols: Vec<(DsId, String)> = p.datasets().iter().filter(|d| d.kind == kintsugi::DsKind::Fs && !p.is_locked(d.id)).map(|d| (d.id, d.name.clone())).collect();
    for (ds, name) in vols {
        match p.recount_limits(ds) {
            Ok(false) => {}
            Ok(true) => kprintln!(&format!("[ok] Kintsugi: volume {name}: limiti di spazio ricontati")),
            Err(e) => kprintln!(&format!("[errore] Kintsugi: volume {name}: limiti di spazio non ricontati: {}", why(e))),
        }
    }
}

/// Giorno dell'ultima verifica completa del pool (giorni dal 1970).
fn last_scrub() -> Option<u32> {
    let s = st();
    let fs = s.fs;
    s.pool.as_mut()?.read_file(fs, SCRUB_FILE).ok().filter(|b| b.len() == 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
