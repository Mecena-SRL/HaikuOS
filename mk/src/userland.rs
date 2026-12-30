//! Parte comune delle app nel livello utente (ring 3 su x86-64, EL0 su ARM64).
//! Ogni architettura mette solo: pagine e mappatura, ingresso/uscita, trappola. Qui: controllo dei
//! puntatori, copia dei messaggi, sandbox e registro. Regole in docs/app-sandbox.md.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::bus::Bus;
use crate::ledger::{Ledger, Res};
use crate::sandbox::{content, draw_with_data, input_with, AppManifest, Call, Deny, Keys, Reply, Sandboxes, Screen, Sound, CALL_BYTES, KEY_FILE, MAX_FILE, MAX_SURF};

pub const PAGE: usize = 4096;
/// Slot dell'app di prova a un solo thread.
pub const APP: u8 = 1;
/// App insieme (slot `1..MAX_APPS`; lo slot 0 è il monolite).
pub const MAX_APPS: usize = 12;
/// Thread per app: uno stack a testa.
pub const MAX_THREADS: usize = 4;
/// Pagine di codice (sola lettura, eseguibili): 16 KB.
pub const CODE_PAGES: usize = 4;
/// Pagine di dati (scrivibili, non eseguibili): 64 KB, contigue (pixel della finestra compresi).
pub const DATA_PAGES: usize = 16;
/// Pagine di un'app: codice, dati, uno stack per thread.
pub const PAGES: usize = CODE_PAGES + DATA_PAGES + MAX_THREADS;
/// Esito di un'app uscita da sola. Un guasto dà `1 + codice` dell'architettura.
pub const EXITED: u64 = 0;
/// Esito di una chiamata con puntatori fuori dall'app: rifiutata senza leggere.
pub const EFAULT: u64 = u64::MAX;
/// Numero della chiamata di sistema (registro dell'architettura): messaggio alla sandbox.
pub const SYS_MSG: u64 = 0;
/// Fine del thread: l'app resta viva con le sue quote, il core torna al kernel.
pub const SYS_THREAD_END: u64 = 1;
/// Nuovo thread dell'app dall'indirizzo nel primo argomento (nel suo codice), che riceve il suo numero.
/// Esito: il numero (da 1), o `EFAULT` se l'indirizzo è sbagliato o l'app ne ha già quanti ne può avere.
pub const SYS_THREAD_START: u64 = 2;

#[repr(C, align(4096))]
pub struct Page(pub [u8; PAGE]);

impl Page {
    pub const ZERO: Page = Page([0; PAGE]);
}

/// Pagine al massimo per un'app (codice, dati e stack): 128 MB, per i fotogrammi di Proiettore. x86-64 mette quante tabelle delle
/// pagine servono (`paging::PTS`); ARM64 per ora resta dentro la sua statica (`PAGES`, `load_at`
/// rifiuta il resto). Il codice da solo al massimo `MAX_CODE` (4 MB).
pub const MAX_SPACE: usize = 32768;
pub const MAX_CODE: usize = 1024;

/// Pagine di codice e di dati di un eseguibile ELF PIE a base 0: codice dall'inizio, dati dalla
/// prima pagina dopo il codice (`apps/app.ld`), `.bss` compreso. `None` se non entra.
pub fn layout(elf: &[u8], machine: u16) -> Option<(usize, usize)> {
    use haiku_elfload::{parse_app, PF_W};
    let img = parse_app(elf, machine).ok()?;
    let (mut code, mut data) = (0usize, 0usize);
    for seg in img.segments() {
        let seg = seg.ok()?;
        let end = usize::try_from(seg.vaddr.checked_add(seg.memsz)?).ok()?;
        if seg.memsz == 0 {
            continue;
        }
        if seg.flags & PF_W == 0 { code = code.max(end) } else { data = data.max(end) }
    }
    let code = code.div_ceil(PAGE).max(1);
    let data = data.div_ceil(PAGE).saturating_sub(code).max(1);
    (img.pie && code <= MAX_CODE && code + data + MAX_THREADS <= MAX_SPACE).then_some((code, data))
}

/// Memoria dell'app vista dal kernel: `code` pagine di codice a `base`, `data` pagine di dati
/// dopo, poi uno stack per thread. `pages` ne ha `code + data + MAX_THREADS`.
pub struct Space<'a> {
    pub base: u64,
    pub pages: &'a mut [Page],
    pub code: usize,
    pub data: usize,
    /// Le pagine sono già a zero (memoria unificata appena data): il caricamento non le riscrive,
    /// così quelle mai usate non occupano RAM.
    pub zeroed: bool,
}

impl<'a> Space<'a> {
    /// Spazio con le misure di sempre (`CODE_PAGES`, `DATA_PAGES`): app di prova e ELF piccoli.
    pub fn new(base: u64, pages: &'a mut [Page]) -> Space<'a> {
        Space { base, pages, code: CODE_PAGES, data: DATA_PAGES, zeroed: false }
    }

    /// Zona di una pagina: codice, dati o lo stack di un thread. Un accesso non attraversa zone.
    fn zone(&self, p: usize) -> usize {
        if p < self.code { 0 } else if p < self.code + self.data { 1 } else { p }
    }

    pub fn data_va(&self) -> u64 {
        self.base + (self.code * PAGE) as u64
    }

    /// Cima dello stack del thread `t` (`< MAX_THREADS`).
    pub fn stack_top(&self, t: usize) -> u64 {
        self.base + ((self.code + self.data + 1 + t.min(MAX_THREADS - 1)) * PAGE) as u64
    }

    /// Byte dell'app in `[va, va+len)`, dentro una sola zona (codice, dati o uno stack);
    /// `write` vietato sul codice. `None` se esce dall'app o attraversa due zone.
    pub fn bytes(&mut self, va: u64, len: usize, write: bool) -> Option<&mut [u8]> {
        let off = usize::try_from(va.checked_sub(self.base)?).ok()?;
        let end = off.checked_add(len)?;
        let (p, last) = (off / PAGE, end.saturating_sub(1) / PAGE);
        if end > self.pages.len() * PAGE || self.zone(p) != self.zone(last) || (write && self.zone(p) == 0) {
            return None;
        }
        // SAFETY: `pages` è un array contiguo di pagine; l'intervallo è dentro.
        let all = unsafe { core::slice::from_raw_parts_mut(self.pages.as_mut_ptr() as *mut u8, self.pages.len() * PAGE) };
        // Limiti validi anche per ciò che la CPU esegue in anticipo (Spectre v1).
        let off = haiku_caps::nospec(off, all.len() + 1);
        let len = haiku_caps::nospec(len, all.len() - off + 1);
        all.get_mut(off..off + len)
    }

    /// Carica il programma (resto della pagina = `fill`, istruzione che fa guasto) e azzera il resto.
    pub fn load(&mut self, prog: &[u8], fill: &[u8]) {
        let code = self.code;
        for (k, p) in self.pages.iter_mut().enumerate() {
            if !self.zeroed {
                p.0 = [0; PAGE];
            }
            if k < code {
                for (i, b) in p.0.iter_mut().enumerate() {
                    *b = fill[i % fill.len()];
                }
            }
        }
        let n = prog.len().min(PAGE);
        self.pages[0].0[..n].copy_from_slice(&prog[..n]);
    }
    /// Carica un eseguibile ELF (64 bit, 32 se `EM_386`) per `machine`: codice (non scrivibile) nelle prime `code`
    /// pagine, dati (non eseguibili) nelle `data` dopo; ogni segmento sta in una zona.
    /// Un PIE va a `base` (scelta a caso da chi chiama: ASLR) e il kernel ne applica le rilocazioni,
    /// solo nei dati. Restituisce l'ingresso.
    pub fn load_elf(&mut self, elf: &[u8], machine: u16, fill: &[u8]) -> Option<u64> {
        use haiku_elfload::{parse_app, PF_W, PF_X};
        let img = parse_app(elf, machine).ok()?;
        let slide = if img.pie { self.base } else { 0 };
        self.load(&[], fill);
        for seg in img.segments() {
            let seg = seg.ok()?;
            let off = usize::try_from((seg.vaddr.checked_add(slide)?).checked_sub(self.base)?).ok()?;
            let len = usize::try_from(seg.memsz).ok()?;
            let (z, end) = (self.zone(off / PAGE), off.checked_add(len)?);
            let ok = match z {
                0 => seg.flags & PF_W == 0 && end <= self.code * PAGE,
                1 => seg.flags & PF_X == 0 && end <= (self.code + self.data) * PAGE,
                _ => false,
            };
            if len == 0 {
                continue;
            }
            if !ok {
                return None;
            }
            // SAFETY: come in `bytes`.
            let all = unsafe { core::slice::from_raw_parts_mut(self.pages.as_mut_ptr() as *mut u8, self.pages.len() * PAGE) };
            let dst = &mut all[off..end];
            let n = seg.file.len();
            dst[..n].copy_from_slice(seg.file);
            if !self.zeroed || z == 0 {
                dst[n..].fill(0);
            }
        }
        img.relocs(|at, add| {
            let v = slide.checked_add(add).ok_or(haiku_elfload::Error::OutOfRange)?;
            let n = img.word();
            let dst = self.bytes(slide.wrapping_add(at), n, true).ok_or(haiku_elfload::Error::OutOfRange)?;
            dst.copy_from_slice(&v.to_le_bytes()[..n]);
            Ok(())
        })
        .ok()?;
        let entry = img.entry.checked_add(slide)?;
        (entry.checked_sub(self.base)? < (self.code * PAGE) as u64).then_some(entry)
    }
}

/// Esito di un thread fermato perché la sua app è in chiusura.
pub const KILLED: u64 = u64::MAX - 2;

/// Thread vivi di ogni app e chiusura. Un guasto o un'uscita chiudono l'app intera, ma pagine,
/// tabelle e slot si riusano solo a zero thread vivi: gli altri thread si fermano alla prossima
/// trappola o al prossimo tick del timer.
pub struct Life([AtomicU32; MAX_APPS]);

const DYING: u32 = 1 << 31;

impl Life {
    pub const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; MAX_APPS])
    }

    /// Un thread entra nell'app. Falso se l'app è in chiusura.
    pub fn enter(&self, app: u8) -> bool {
        let s = &self.0[app as usize];
        s.fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| (v & DYING == 0).then_some(v + 1)).is_ok()
    }

    /// Un thread esce. Vero se era l'ultimo di un'app in chiusura: ora va liberata.
    pub fn leave(&self, app: u8) -> bool {
        self.0[app as usize].fetch_sub(1, Ordering::AcqRel) == DYING | 1
    }

    /// Mette l'app in chiusura. Vero se nessun thread è vivo: va liberata subito.
    pub fn kill(&self, app: u8) -> bool {
        self.0[app as usize].fetch_or(DYING, Ordering::AcqRel) == 0
    }

    pub fn dying(&self, app: u8) -> bool {
        self.0[app as usize].load(Ordering::Acquire) & DYING != 0
    }

    /// App chiusa e a zero thread vivi: la sua memoria si può restituire.
    pub fn gone(&self, app: u8) -> bool {
        self.0[app as usize].load(Ordering::Acquire) == DYING
    }

    /// Prepara lo slot per una nuova app. Falso se un thread della vecchia è ancora vivo.
    pub fn reuse(&self, app: u8) -> bool {
        let s = &self.0[app as usize];
        s.fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| (v & !DYING == 0).then_some(0)).is_ok()
    }
}

/// Finestra di un'app: `WIN_W` x `WIN_H` pixel, un indice di colore per pixel.
pub const WIN_W: usize = 160;
pub const WIN_H: usize = 240;
/// Nella finestra di un'app a comandi: comandi di disegno da 0, dichiarazione da `DECL_AT`.
pub const DECL_AT: usize = 2 + crate::sandbox::MAX_PAINT as usize;

/// Finestre delle app tenute dal monolite: il compositore le legge, solo `Draw` le scrive.
pub struct Windows(pub [[u8; WIN_W * WIN_H]; MAX_APPS]);

impl Screen for Windows {
    fn draw(&mut self, app: u8, x: u16, y: u16, w: u16, h: u16, px: &[u8]) -> bool {
        let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
        let Some(win) = self.0.get_mut(app as usize) else { return false };
        if w == 0 || px.len() != w * h || x + w > WIN_W || y + h > WIN_H {
            return false;
        }
        for (r, row) in px.chunks(w).enumerate() {
            let o = (y + r) * WIN_W + x;
            win[o..o + w].copy_from_slice(row);
        }
        true
    }
    /// Dichiarazione: lunghezza (u16) poi i byte, da `DECL_AT` (dopo i comandi di disegno).
    fn declare(&mut self, app: u8, d: &[u8]) -> bool {
        let Some(win) = self.0.get_mut(app as usize) else { return false };
        if DECL_AT + 2 + d.len() > win.len() {
            return false;
        }
        win[DECL_AT..DECL_AT + 2].copy_from_slice(&(d.len() as u16).to_le_bytes());
        win[DECL_AT + 2..DECL_AT + 2 + d.len()].copy_from_slice(d);
        true
    }
    /// Comandi: lunghezza (u16) poi i byte, al posto dei pixel.
    fn paint(&mut self, app: u8, cmds: &[u8]) -> bool {
        let Some(win) = self.0.get_mut(app as usize) else { return false };
        if cmds.len() + 2 > DECL_AT {
            return false;
        }
        win[..2].copy_from_slice(&(cmds.len() as u16).to_le_bytes());
        win[2..2 + cmds.len()].copy_from_slice(cmds);
        true
    }
}

/// Una richiesta `File` in attesa per app e la sua risposta. Il kernel le serve fuori dalla
/// trappola (`Monolith::file_req`, `file_answer`): l'app non tocca mai il disco.
pub struct FileBox {
    /// op, h, off; `op` 0 = nessuna richiesta.
    pub req: (u8, u16, u32),
    pub n: u16,
    pub data: [u8; MAX_FILE as usize],
    pub out_n: u16,
    pub out: [u8; MAX_FILE as usize],
}

/// Tasti per app, 16 in coda ciascuna: se la coda è piena il tasto nuovo si perde.
pub struct KeyQueue([([u32; 16], u8, u8); MAX_APPS]);

impl KeyQueue {
    pub fn push(&mut self, app: u8, k: u32) -> bool {
        let Some((q, r, w)) = self.0.get_mut(app as usize) else { return false };
        if w.wrapping_sub(*r) >= 16 {
            return false;
        }
        q[*w as usize % 16] = k;
        *w = w.wrapping_add(1);
        true
    }
    /// Vero se l'app ha tasti che non ha ancora letto.
    pub fn pending(&self, app: u8) -> bool {
        self.0.get(app as usize).is_some_and(|(_, r, w)| r != w)
    }
    /// Un tasto della persona: due posti restano liberi per le risposte dei file. Falso se deve aspettare.
    pub fn push_user(&mut self, app: u8, k: u32) -> bool {
        self.0.get(app as usize).is_some_and(|(_, r, w)| w.wrapping_sub(*r) < 14) && self.push(app, k)
    }
    /// Svuota la coda (app chiusa o nuova).
    pub fn clear(&mut self, app: u8) {
        if let Some(e) = self.0.get_mut(app as usize) {
            *e = ([0; 16], 0, 0);
        }
    }
}

impl Keys for KeyQueue {
    fn next(&mut self, app: u8) -> Option<u32> {
        let (q, r, w) = self.0.get_mut(app as usize)?;
        (r != w).then(|| {
            *r = r.wrapping_add(1);
            q[r.wrapping_sub(1) as usize % 16]
        })
    }
}

/// Bitmap finita di un'app (`Call::Pixels`): dove sta nell'app, misure e un contatore che sale a ogni
/// consegna, per chi la mostra. `seq` 0: nessuna ancora. `tipo` 0: pixel; con [`FILM`] è il fotogramma di un filmato
/// com'esce dal decoder, e `stride` sono byte.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Front {
    pub va: u64,
    pub stride: u32,
    pub sw: u16,
    pub sh: u16,
    pub seq: u32,
    pub tipo: u32,
}

/// Bit di `Front::tipo`: tre piani uno dietro l'altro, luminanza (righe da `stride` byte, multiplo di 8) e i due colori a
/// metà misura; coi colori di BT.709 invece che di BT.601; coi livelli da 0 a 255 invece che da 16 a 235.
pub const FILM: u32 = 1;
pub const FILM_709: u32 = 2;
pub const FILM_PIENI: u32 = 4;

impl Front {
    /// Byte dal primo pixel all'ultimo della bitmap, se le misure sono ammesse: lati da 1 a `MAX_SURF`,
    /// riga non più corta della larghezza, al massimo 4 Mpixel, indirizzo allineato a 4.
    fn bytes(&self) -> Option<usize> {
        let (sw, sh, st) = (self.sw as usize, self.sh as usize, self.stride as usize);
        let film = self.tipo & FILM != 0;
        let righe = if film { sh + sh.div_ceil(2) } else { sh };
        let ok = (1..=MAX_SURF as usize).contains(&sw) && (1..=MAX_SURF as usize).contains(&sh) && st >= sw && st <= 2 * MAX_SURF as usize && self.va & 3 == 0;
        let ok = ok && if film { st % 8 == 0 && st * righe <= 1 << 24 && self.tipo < 8 } else { st * sh <= 1 << 22 && self.tipo == 0 };
        ok.then(|| if film { st * righe } else { ((sh - 1) * st + sw) * 4 })
    }
}

/// Monolite visto dalle app: registro delle quote, sandbox, canale, finestre.
pub struct Monolith {
    pub q: Ledger<MAX_APPS>,
    pub sb: Sandboxes<MAX_APPS>,
    pub bus: Bus<MAX_APPS, 4>,
    pub win: Windows,
    pub keys: KeyQueue,
    /// Ora per `Time` (ms dall'avvio, secondi del giorno, data): la aggiorna il kernel.
    pub clock: (u32, u32, [u8; 3]),
    pub files: [FileBox; MAX_APPS],
    /// Ultima bitmap finita di ogni app a pixel (`Call::Pixels`).
    pub front: [Front; MAX_APPS],
    /// Per `cpu_threads`: thread concessi l'ultima volta, e se la quota è stata abbassata apposta.
    cpu: [(u16, bool); MAX_APPS],
    /// Thread chiesti dall'app (`SYS_THREAD_START`) e non ancora finiti, un bit a testa.
    extra: [u32; MAX_APPS],
    /// Che cosa ha chiesto ogni app da quando è partita: disegno, file, rete, suono, tempo e quote, tasti, messaggi
    /// (docs/monitor.md).
    pub asks: [[u32; 7]; MAX_APPS],
    /// Chi suona per le app, coi permessi già controllati: lo mette il kernel che ha un motore audio.
    pub sound: Player,
}

/// La casella di `Monolith::asks` di una chiamata.
fn ask(c: &Call) -> usize {
    match c {
        Call::Draw { .. } | Call::Paint { .. } | Call::Declare { .. } | Call::Pixels { .. } => 0,
        Call::File { op: 30..=34, .. } => 2,
        Call::Read { .. } | Call::File { .. } => 1,
        Call::Sound(_) => 3,
        Call::Input => 5,
        Call::Send { .. } => 6,
        Call::Want(_) | Call::Idle | Call::Exit | Call::Time => 4,
    }
}

/// App, chiamata e pagina dati (campioni all'inizio).
pub type Player = fn(u8, Sound, &mut [u8]) -> Reply;

/// Nessun motore: l'app resta muta.
fn mute(_: u8, _: Sound, _: &mut [u8]) -> Reply {
    Reply::Denied(Deny::Quota)
}

impl Monolith {
    pub fn new(total: Res) -> Self {
        Self { q: Ledger::new(total, 10, Res::default()), sb: Sandboxes::default(), bus: Bus::new(4), win: Windows([[0; WIN_W * WIN_H]; MAX_APPS]), keys: KeyQueue([([0; 16], 0, 0); MAX_APPS]), clock: (0, 0, [0; 3]), files: core::array::from_fn(|_| FileBox { req: (0, 0, 0), n: 0, data: [0; MAX_FILE as usize], out_n: 0, out: [0; MAX_FILE as usize] }), front: [Front { va: 0, stride: 0, sw: 0, sh: 0, seq: 0, tipo: 0 }; MAX_APPS], cpu: [(0, false); MAX_APPS], extra: [0; MAX_APPS], asks: [[0; 7]; MAX_APPS], sound: mute }
    }

    /// Come `new`, ma scritto direttamente in `*p`: le finestre (~150 KB) non passano dallo stack,
    /// che nei kernel è piccolo (16 KB su ARM64).
    ///
    /// # Safety
    /// `p` valido e scrivibile; il vecchio contenuto non viene distrutto.
    pub unsafe fn init_at(p: *mut Monolith, total: Res) {
        use core::ptr::addr_of_mut;
        addr_of_mut!((*p).q).write(Ledger::new(total, 10, Res::default()));
        addr_of_mut!((*p).sb).write(Sandboxes::default());
        addr_of_mut!((*p).bus).write(Bus::new(4));
        addr_of_mut!((*p).win).write_bytes(0, 1);
        addr_of_mut!((*p).keys).write_bytes(0, 1);
        addr_of_mut!((*p).clock).write((0, 0, [0; 3]));
        addr_of_mut!((*p).files).write_bytes(0, 1);
        addr_of_mut!((*p).front).write_bytes(0, 1);
        addr_of_mut!((*p).cpu).write_bytes(0, 1);
        addr_of_mut!((*p).extra).write_bytes(0, 1);
        addr_of_mut!((*p).asks).write_bytes(0, 1);
        addr_of_mut!((*p).sound).write(mute);
    }

    /// Avvia l'app `app` col minimo. Falso se il registro o il manifest la rifiutano.
    pub fn launch(&mut self, app: u8, m: &AppManifest) -> bool {
        self.keys.clear(app);
        if let Some(f) = self.files.get_mut(app as usize) {
            f.req.0 = 0;
        }
        if let Some(f) = self.front.get_mut(app as usize) {
            *f = Front::default();
        }
        if let Some(c) = self.cpu.get_mut(app as usize) {
            *c = (0, false);
        }
        if let Some(x) = self.extra.get_mut(app as usize) {
            *x = 0;
        }
        if let Some(a) = self.asks.get_mut(app as usize) {
            *a = [0; 7];
        }
        // La finestra dell'app di prima (disegno e dichiarazione) non passa a questa.
        if let Some(w) = self.win.0.get_mut(app as usize) {
            w.fill(0);
        }
        self.sb.launch(&mut self.q, &mut self.bus, app, m).is_ok()
    }

    /// Quota in vigore dell'app.
    pub fn grant(&self, app: u8) -> Option<Res> {
        self.sb.grant(app)
    }

    /// Thread che l'app può far girare adesso, avendone `live` non finiti (lo chiede l'organizzatore
    /// della CPU a ogni passo). La quota segue l'uso, dalla stessa strada delle richieste dell'app
    /// (permessi e tetto del manifest): quella dei thread finiti torna subito alle altre app, quella
    /// che manca arriva appena si libera. Se l'app o il monolite l'hanno abbassata apposta, resta così
    /// finché non la rialzano. Almeno uno, zero solo se l'app non può girare in sottofondo.
    pub fn cpu_threads(&mut self, app: u8, live: usize) -> usize {
        let Some(g) = self.sb.grant(app) else { return live }; // app chiusa: i thread si fermano da soli
        if !self.sb.may_run(app) {
            return 0;
        }
        let (seen, held) = &mut self.cpu[app as usize];
        if g.cpu_threads != *seen {
            *held = g.cpu_threads < *seen;
        }
        let want = live.min(u16::MAX as usize) as u16;
        let mut have = g.cpu_threads;
        if want < have || (want > have && !*held) {
            self.sb.handle(&mut self.q, app, Call::Want(Res { cpu_threads: want, ..g }));
            have = self.sb.grant(app).map_or(0, |g| g.cpu_threads);
        }
        *seen = have;
        (have as usize).clamp(1, live.max(1))
    }

    /// `SYS_THREAD_START`: un thread in più dell'app da `entry`. Il numero, se l'indirizzo è nel suo codice
    /// e il manifest ne permette ancora uno. Il core glielo dà poi `cpu_threads`, come agli altri.
    pub fn thread_start(&mut self, app: u8, sp: &Space, entry: u64) -> Option<usize> {
        let max = (self.sb.max(app)?.cpu_threads as usize).min(MAX_THREADS);
        entry.checked_sub(sp.base).filter(|&o| o < (sp.code * PAGE) as u64)?;
        let x = self.extra.get_mut(app as usize)?;
        let t = (1..max).find(|t| *x & 1 << t == 0)?;
        *x |= 1 << t;
        // Una quota abbassata da `Idle` non vale più: c'è di nuovo da fare.
        self.cpu[app as usize] = (0, false);
        Some(t)
    }

    /// Il thread `t` chiesto dall'app è finito: il suo numero si può riusare.
    pub fn thread_end(&mut self, app: u8, t: usize) {
        if let Some(x) = self.extra.get_mut(app as usize) {
            *x &= !(1 << t);
        }
    }

    /// Chiamata di sistema: `msg` e `reply` sono indirizzi dell'app. Restituisce l'esito per l'app
    /// e `true` se l'app è uscita (il kernel non deve tornare all'app).
    pub fn call(&mut self, app: u8, sp: &mut Space, msg: u64, reply: u64) -> (u64, bool) {
        let mut buf = [0u8; CALL_BYTES];
        match sp.bytes(msg, CALL_BYTES, false) {
            Some(b) => buf.copy_from_slice(b),
            None => return (EFAULT, false),
        }
        if sp.bytes(reply, CALL_BYTES, true).is_none() {
            return (EFAULT, false);
        }
        let call = Call::decode(&buf);
        if let (Some(c), Some(a)) = (&call, self.asks.get_mut(app as usize)) {
            a[ask(c)] = a[ask(c)].saturating_add(1);
        }
        let r = match call {
            Some(c @ (Call::Draw { .. } | Call::Paint { .. } | Call::Declare { .. })) => {
                let page = sp.bytes(sp.data_va(), sp.data * PAGE, false).unwrap_or(&mut []);
                draw_with_data(&self.sb, &mut self.win, app, c, page)
            }
            Some(Call::Input) => input_with(&self.sb, &mut self.keys, app),
            Some(c @ Call::Pixels { len }) => match self.sb.caps(app).map(|caps| content(caps, c)) {
                None => Reply::Denied(Deny::UnknownApp),
                Some(Reply::Ok) => self.present(app, sp, len),
                Some(r) => r,
            },
            Some(c @ Call::Sound(s)) => match self.sb.caps(app).map(|caps| content(caps, c)) {
                None => Reply::Denied(Deny::UnknownApp),
                Some(Reply::Ok) => (self.sound)(app, s, sp.bytes(sp.data_va(), sp.data * PAGE, true).unwrap_or(&mut [])),
                Some(r) => r,
            },
            Some(Call::File { op, h, off, len }) if self.sb.caps(app).is_some() && len <= MAX_FILE => {
                let page = sp.bytes(sp.data_va(), sp.data * PAGE, true).unwrap_or(&mut []);
                let f = &mut self.files[app as usize];
                match op {
                    0 => match page.get_mut(..f.out_n as usize) {
                        Some(p) => {
                            p.copy_from_slice(&f.out[..f.out_n as usize]);
                            Reply::Data(f.out_n)
                        }
                        None => Reply::Denied(Deny::BadCall),
                    },
                    1..=63 => match crate::sandbox::first(page, len as usize) {
                        Some(d) => {
                            f.data[..d.len()].copy_from_slice(d);
                            (f.req, f.n) = ((op, h, off), len);
                            Reply::Ok
                        }
                        None => Reply::Denied(Deny::BadCall),
                    },
                    _ => Reply::Denied(Deny::BadCall),
                }
            }
            Some(Call::Time) if self.sb.caps(app).is_some() => Reply::Time { ms: self.clock.0, day_s: self.clock.1, date: self.clock.2 },
            // Aspetta un thread solo: la quota dell'app serve ancora agli altri.
            Some(Call::Idle) if self.extra[app as usize] != 0 => self.sb.grant(app).map_or(Reply::Denied(Deny::UnknownApp), Reply::Granted),
            Some(c) => self.sb.handle(&mut self.q, app, c),
            None => Reply::Denied(Deny::BadCall),
        };
        if let Some(out) = sp.bytes(reply, CALL_BYTES, true) {
            out.copy_from_slice(&r.encode());
        }
        (0, call == Some(Call::Exit))
    }

    /// `Pixels`: il record all'inizio della pagina dati (`ptr`, `stride`, `sw`, `sh`, e da 20 byte in su `tipo`) dice dov'è la
    /// bitmap finita. Sta nei dati dell'app (una zona sola), allineata, con misure e riga ammesse.
    fn present(&mut self, app: u8, sp: &mut Space, len: u16) -> Reply {
        let Some(r) = sp.bytes(sp.data_va(), len as usize, false) else { return Reply::Denied(Deny::BadCall) };
        let le = |a: usize, n: usize| r[a..a + n].iter().rev().fold(0u64, |v, &b| v << 8 | b as u64);
        let f = Front { va: le(0, 8), stride: le(8, 4) as u32, sw: le(12, 2) as u16, sh: le(14, 2) as u16, seq: 0, tipo: if len >= 20 { le(16, 4) as u32 } else { 0 } };
        match f.bytes() {
            Some(n) if sp.bytes(f.va, n, false).is_some() => {
                let e = &mut self.front[app as usize];
                *e = Front { seq: e.seq.wrapping_add(1).max(1), ..f };
                Reply::Ok
            }
            _ => Reply::Denied(Deny::BadCall),
        }
    }

    /// Bitmap finita di `app` (l'ultima `Pixels`): i pixel sul posto, di sola lettura, con misure, riga e
    /// contatore. `None` se non ne ha consegnata una. Chi la legge tiene il monolite bloccato: l'app non
    /// cambia la bitmap finita mentre la mostrano (disegna nell'altra) e non può ripresentarla.
    pub fn surface<'a>(&self, app: u8, sp: &'a mut Space) -> Option<(&'a [u32], Front)> {
        let f = *self.front.get(app as usize)?;
        let n = f.bytes().filter(|_| f.seq != 0)?;
        let b = sp.bytes(f.va, n, false)?;
        if b.as_ptr() as usize & 3 != 0 {
            return None;
        }
        // SAFETY: `n` byte dentro le pagine dell'app (controllati da `bytes`), allineati a 4; l'app può
        // scrivere nella bitmap solo cambiando valori di pixel, che non hanno invarianti.
        Some((unsafe { core::slice::from_raw_parts(b.as_ptr() as *const u32, n / 4) }, f))
    }

    /// Richiesta `File` in attesa di `app` (op, h, off, byte), tolta dalla coda.
    pub fn file_req(&mut self, app: u8) -> Option<(u8, u16, u32, &[u8])> {
        let f = self.files.get_mut(app as usize)?;
        let (op, h, off) = core::mem::replace(&mut f.req, (0, 0, 0));
        (op != 0).then(|| (op, h, off, &f.data[..f.n as usize]))
    }

    /// Risposta a `File` (`None` = errore): l'app la prende con `op` 0 dopo il tasto `KEY_FILE`.
    pub fn file_answer(&mut self, app: u8, r: Option<&[u8]>) {
        let Some(f) = self.files.get_mut(app as usize) else { return };
        let n = r.map_or(0, |d| d.len().min(MAX_FILE as usize));
        f.out[..n].copy_from_slice(&r.unwrap_or(&[])[..n]);
        f.out_n = n as u16;
        self.keys.push(app, KEY_FILE | if r.is_some() { n as u32 } else { 0xFFFF });
    }

    /// Guasto dell'app: si ferma, le risorse tornano al sistema.
    pub fn fault(&mut self, app: u8) {
        self.sb.handle(&mut self.q, app, Call::Exit);
    }

    /// Nessuna risorsa concessa ad app: dopo un'uscita o un guasto deve valere.
    pub fn idle(&self) -> bool {
        self.q.granted() == Res::default()
    }
}

/// Manifest dell'app di prova: minimo piccolo, tetto 4 thread, 50% GPU, 4 MB.
pub const TEST_APP: AppManifest = AppManifest {
    name: "prova-utente",
    caps: haiku_caps::Caps::DISPLAY.union(haiku_caps::Caps::INPUT),
    min: Res { cpu_threads: 0, gpu_pct: 0, ram_kb: 64, vram_kb: 0 },
    max: Res { cpu_threads: 4, gpu_pct: 50, ram_kb: 4096, vram_kb: 0 },
};

/// Esiti delle quattro app di prova (stesse su ogni architettura).
pub struct Outcome {
    /// Chiede 4 thread, 40% GPU, 1 MB, poi esce.
    pub good: Option<u64>,
    /// Legge il kernel.
    pub peek: Option<u64>,
    /// Istruzione privilegiata.
    pub privileged: Option<u64>,
    /// Puntatore nel kernel passato alla chiamata.
    pub badptr: Option<u64>,
}

/// Messaggi usati dalle app di prova (inclusi nel loro codice).
pub const WANT_MSG: [u8; CALL_BYTES] = [1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0];
pub const EXIT_MSG: [u8; CALL_BYTES] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Controlla la risposta della prima app nella pagina dati (offset 0: `Want`, 16: `Exit`).
pub fn good_reply(sp: &mut Space) -> bool {
    let want = sp.bytes(sp.data_va(), CALL_BYTES, false).and_then(|b| Reply::decode(b));
    let exit = sp.bytes(sp.data_va() + 16, CALL_BYTES, false).and_then(|b| Reply::decode(b));
    matches!(want, Some(Reply::Granted(g)) if g.ram_kb == 1024 && g.gpu_pct == 40 && g.cpu_threads <= 4)
        && exit == Some(Reply::Granted(Res::default()))
}

/// Valore a 64 bit scritto dall'app nella pagina dati a `off`.
/// Pixel della finestra di `apps/ciao` all'inizio della sua pagina dati; poi le risposte.
pub const CIAO_PX: u64 = (CIAO_W * CIAO_H) as u64;
/// Finestra disegnata da `apps/ciao` (in alto a sinistra di quella dell'app).
pub const CIAO_W: usize = 64;
pub const CIAO_H: usize = 32;

/// Esito di `apps/ciao`: risposte a `Want` (1 thread, 64 KB), `Draw` ed `Exit` dopo i pixel,
/// calcolo `work(0)`; la finestra nel monolite è quella disegnata dall'app e non è vuota.
pub fn ciao_ok(m: &Monolith, app: u8, sp: &mut Space) -> bool {
    let reply = |sp: &mut Space, k: u64| sp.bytes(sp.data_va() + CIAO_PX + 16 * k, CALL_BYTES, false).and_then(|b| Reply::decode(b));
    let win = &m.win.0[app as usize];
    matches!(reply(sp, 0), Some(Reply::Granted(g)) if g.cpu_threads == 1 && g.ram_kb == 64)
        && reply(sp, 1) == Some(Reply::Ok)
        && reply(sp, 2) == Some(Reply::Granted(Res::default()))
        && data_u64(sp, CIAO_PX + 48) == work(0)
        && sp.bytes(sp.data_va(), CIAO_PX as usize, false).is_some_and(|b| b.chunks(CIAO_W).zip(win.chunks(WIN_W)).all(|(a, w)| a == &w[..CIAO_W]))
        && win.iter().any(|&p| p != 0)
}

/// App di prova `apps/grande`: pagine di dati scritte, e dove lascia la somma nella pagina dati.
pub const GRANDE_PAGES: usize = 256;
pub const GRANDE_SUM_AT: u64 = 32;
/// Pagina dati di `apps/fili`, a parole da 8 byte: fase, somma da sola, somma insieme, thread visti (bit),
/// rifiuti giusti, conti dei tre thread senza fine.
pub const FILI: [u64; 8] = [0, 8, 16, 24, 32, 40, 48, 56];

/// Pagina dati di `apps/suono`, dopo i campioni, a parole da 8 byte: fase, fotogrammi suonati, ritardo (µs), volte che il
/// tubo si è vuotato, fotogrammi registrati, quota rispettata.
pub const SUONO: u64 = 16384;

/// Somma attesa di `apps/grande`: per ogni pagina `k`, byte 7 per `k + 1` più byte 4095.
pub fn grande_sum() -> u64 {
    (0..GRANDE_PAGES).fold(0u64, |s, k| s + ((k as u8).wrapping_mul(7) ^ 0x5A) as u64 * (k as u64 + 1) + ((k >> 4) as u8 ^ 0xA5) as u64)
}

/// App di prova `apps/pixel`: bitmap 16x8 con la riga di 20 pixel; il pixel (x, y) della bitmap `b` vale
/// `pixel_pattern(b, x, y)`. Le risposte stanno nella pagina dati a `16 * (1 + k)` (0 `Want`, 1 e 2 le
/// consegne giuste, 3 e 4 le sbagliate, 5 `Exit`).
pub const PIXEL_W: usize = 16;
pub const PIXEL_H: usize = 8;
pub const PIXEL_STRIDE: usize = 20;

pub fn pixel_pattern(b: u32, x: u32, y: u32) -> u32 {
    (b << 20) ^ (x << 8) ^ (y << 16) ^ 0x5A5A
}

pub fn data_u64(sp: &mut Space, off: u64) -> u64 {
    sp.bytes(sp.data_va() + off, 8, false).map_or(0, |b| {
        let p = b.as_ptr() as *const u64;
        if p as usize % 8 == 0 {
            // SAFETY: 8 byte validi e allineati. Una lettura sola: l'app può scriverli intanto da un
            // altro core, e byte per byte (ARM64) si leggerebbe metà valore vecchio e metà nuovo.
            u64::from_le(unsafe { p.read_volatile() })
        } else {
            u64::from_le_bytes(b.try_into().unwrap())
        }
    })
}

/// Lavoro dei thread di prova: somma di splitmix64 su `WORK_LEN` numeri da `t * WORK_LEN`.
/// Ogni thread scrive il suo risultato nei dati a `WORK_OFF + 8 * t`.
pub const WORK_LEN: u64 = 1 << 16;
pub const WORK_OFF: u64 = 0x100;

/// Risultato atteso del thread `t` (stesso calcolo del codice dell'app).
pub fn work(t: u64) -> u64 {
    let mut acc = 0u64;
    for i in t * WORK_LEN..(t + 1) * WORK_LEN {
        let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        acc = acc.wrapping_add(z ^ (z >> 31));
    }
    acc
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn puntatori_fuori_dall_app_rifiutati() {
        let mut pages = [const { Page::ZERO }; PAGES];
        let mut sp = Space::new(0x1000_0000, &mut pages);
        assert!(sp.bytes(0x1000_0000, 12, false).is_some());
        assert!(sp.bytes(0x1000_0000, 12, true).is_none(), "codice in sola lettura");
        assert!(sp.bytes(0x0fff_fff8, 12, false).is_none());
        let data = 0x1000_0000 + (CODE_PAGES * PAGE) as u64;
        assert!(sp.bytes(data - 4, 12, false).is_none(), "a cavallo codice/dati");
        assert!(sp.bytes(data + PAGE as u64 - 4, 8, true).is_some(), "dati contigui su più pagine");
        let end = 0x1000_0000 + (PAGES * PAGE) as u64;
        assert!(sp.bytes(end - 4, 8, true).is_none(), "oltre l'ultimo stack");
        assert!(sp.bytes(end - PAGE as u64 - 4, 8, true).is_none(), "a cavallo tra due stack");
        assert!(sp.bytes(end - 8, 8, true).is_some());
        assert_eq!(sp.stack_top(MAX_THREADS - 1), end);
        assert!(sp.bytes(u64::MAX - 4, 12, false).is_none());
    }

    #[test]
    fn chiamata_esce_e_restituisce_tutto() {
        let mut pages = [const { Page::ZERO }; PAGES];
        let mut sp = Space::new(0x1000_0000, &mut pages);
        let mut prog = [0u8; 32];
        prog[..12].copy_from_slice(&WANT_MSG);
        prog[16..28].copy_from_slice(&EXIT_MSG);
        sp.load(&prog, &[0xCC]);
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(APP, &TEST_APP));
        assert_eq!(m.call(APP, &mut sp, 0x1000_0000, 0x1000_4000), (0, false));
        assert_eq!(m.call(APP, &mut sp, 0x1000_0010, 0x1000_4010), (0, true));
        assert!(good_reply(&mut sp));
        assert!(m.idle());
        assert_eq!(m.call(APP, &mut sp, 0x4000, 0x1000_4000).0, EFAULT);
        assert_eq!(m.call(APP, &mut sp, 0x1000_0000, 0x1000_0000).0, EFAULT, "risposta nel codice");
    }

    #[test]
    fn app_liberata_solo_a_zero_thread() {
        let l = Life::new();
        assert!(l.enter(1) && l.enter(1));
        assert!(!l.kill(1), "due thread vivi");
        assert!(!l.enter(1), "in chiusura: nessun nuovo thread");
        assert!(!l.reuse(1), "slot occupato");
        assert!(!l.leave(1));
        assert!(l.leave(1), "l'ultimo libera");
        assert!(l.reuse(1) && l.enter(1) && !l.dying(1));
        assert!(!l.leave(1), "app viva: niente da liberare");
        assert!(l.kill(1), "nessun thread: libera subito");
        assert!(!l.kill(1), "una volta sola");
    }

    #[test]
    fn draw_copia_i_pixel_nella_finestra() {
        let mut pages = [const { Page::ZERO }; PAGES];
        let mut sp = Space::new(0x1000_0000, &mut pages);
        let draw = |x: u16, w: u16, h: u16| Call::Draw { x, y: 1, w, h }.encode();
        let mut prog = [0u8; 32];
        prog[..12].copy_from_slice(&draw(2, 3, 2));
        prog[16..28].copy_from_slice(&draw(WIN_W as u16 - 2, 3, 2));
        sp.load(&prog, &[0xCC]);
        sp.pages[CODE_PAGES].0[..6].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(APP, &TEST_APP));
        let reply = |sp: &mut Space| Reply::decode(sp.bytes(0x1000_4800, CALL_BYTES, false).unwrap());
        m.call(APP, &mut sp, 0x1000_0000, 0x1000_4800);
        assert_eq!(reply(&mut sp), Some(Reply::Ok));
        let w = &m.win.0[APP as usize];
        assert_eq!((&w[WIN_W + 2..WIN_W + 5], &w[2 * WIN_W + 2..2 * WIN_W + 5]), (&[1, 2, 3][..], &[4, 5, 6][..]));
        m.call(APP, &mut sp, 0x1000_0010, 0x1000_4800);
        assert_eq!(reply(&mut sp), Some(Reply::Denied(Deny::BadCall)), "fuori dalla finestra");
        assert!(!m.win.draw(APP, 0, 0, 0, 1, &[]) && !m.win.draw(APP, 0, 0, 2, 2, &[1]), "misure sbagliate");
    }

    #[test]
    fn la_finestra_di_prima_non_passa_alla_nuova_app() {
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        m.win.0[APP as usize].fill(7);
        assert!(m.launch(APP, &TEST_APP));
        assert!(m.win.0[APP as usize].iter().all(|&b| b == 0));
    }

    #[test]
    fn pixels_consegna_la_bitmap_finita_e_rifiuta_il_resto() {
        let mut pages = [const { Page::ZERO }; PAGES];
        let mut sp = Space::new(0x1000_0000, &mut pages);
        let data = 0x1000_0000 + (CODE_PAGES * PAGE) as u64;
        let bmp = data + PAGE as u64;
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(APP, &TEST_APP));
        // Bitmap 8x4 con la riga di 10 pixel, nella seconda pagina dati; il pixel i vale i.
        for (i, w) in sp.pages[CODE_PAGES + 1].0.chunks_mut(4).take(40).enumerate() {
            w.copy_from_slice(&(i as u32).to_le_bytes());
        }
        let rec = |sp: &mut Space, va: u64, stride: u32, sw: u16, sh: u16| {
            let mut r = [0u8; 16];
            r[..8].copy_from_slice(&va.to_le_bytes());
            r[8..12].copy_from_slice(&stride.to_le_bytes());
            r[12..14].copy_from_slice(&sw.to_le_bytes());
            r[14..16].copy_from_slice(&sh.to_le_bytes());
            sp.pages[CODE_PAGES].0[..16].copy_from_slice(&r);
        };
        let send = |m: &mut Monolith, sp: &mut Space, len: u16| {
            sp.pages[0].0[..12].copy_from_slice(&Call::Pixels { len }.encode());
            m.call(APP, sp, 0x1000_0000, 0x1000_4800);
            Reply::decode(sp.bytes(0x1000_4800, CALL_BYTES, false).unwrap()).unwrap()
        };
        assert_eq!(Call::decode(&Call::Pixels { len: 16 }.encode()), Some(Call::Pixels { len: 16 }));
        assert!(m.surface(APP, &mut sp).is_none(), "ancora nessuna bitmap");
        rec(&mut sp, bmp, 10, 8, 4);
        assert_eq!(send(&mut m, &mut sp, 16), Reply::Ok);
        let (px, f) = m.surface(APP, &mut sp).unwrap();
        assert_eq!((f.sw, f.sh, f.stride, f.seq, px.len()), (8, 4, 10, 1, 38));
        assert_eq!((px[0], px[7], px[10], px[37]), (0, 7, 10, 37));
        rec(&mut sp, bmp + 4, 8, 8, 4);
        assert_eq!(send(&mut m, &mut sp, 16), Reply::Ok, "la seconda bitmap");
        assert_eq!(m.surface(APP, &mut sp).map(|(p, f)| (p[0], f.seq)), Some((1, 2)));
        // Un'immagine costante nel codice (sola lettura) va bene: è dell'app, e la si legge soltanto.
        rec(&mut sp, 0x1000_0000, 8, 8, 4);
        assert_eq!(send(&mut m, &mut sp, 16), Reply::Ok);
        rec(&mut sp, bmp + 4, 8, 8, 4);
        assert_eq!(send(&mut m, &mut sp, 16), Reply::Ok);
        // Rifiutate, e la bitmap finita resta quella di prima.
        let end = data + (DATA_PAGES * PAGE) as u64;
        for (va, st, sw, sh) in [
            (0x2000_0000, 8, 8, 4),
            (u64::MAX - 8, 8, 8, 4),
            (bmp + 2, 8, 8, 4),
            (bmp, 4, 8, 4),
            (bmp, 8, 0, 4),
            (bmp, 8, 8, 0),
            (bmp, 8192, 4097, 1),
            (bmp, 8, 4097, 1),
            (end - 16, 8, 8, 2),
            (bmp, 8192, 8192, 512),
        ] {
            rec(&mut sp, va, st, sw, sh);
            assert_eq!(send(&mut m, &mut sp, 16), Reply::Denied(Deny::BadCall), "{va:#x} {st} {sw}x{sh}");
        }
        assert_eq!(send(&mut m, &mut sp, 15), Reply::Denied(Deny::BadCall), "record corto");
        assert_eq!(send(&mut m, &mut sp, 65), Reply::Denied(Deny::BadCall), "record lungo");
        assert_eq!(m.front[APP as usize].seq, 4);
        // Un fotogramma di un filmato: tre piani, righe in byte.
        let film = |sp: &mut Space, m: &mut Monolith, va: u64, st: u32, (sw, sh): (u16, u16), tipo: u32| {
            rec(sp, va, st, sw, sh);
            sp.pages[CODE_PAGES].0[16..20].copy_from_slice(&tipo.to_le_bytes());
            send(m, sp, 20)
        };
        assert_eq!(film(&mut sp, &mut m, bmp, 16, (9, 5), FILM | FILM_709), Reply::Ok);
        assert_eq!(m.surface(APP, &mut sp).map(|(p, f)| (p.len(), f.tipo, f.seq)), Some((16 * 8 / 4, 3, 5)));
        assert_eq!(film(&mut sp, &mut m, end - 128, 16, (9, 5), FILM), Reply::Ok, "a filo della fine");
        for (va, st, mis, tipo) in [(bmp, 12, (9, 5), FILM), (bmp, 8, (9, 5), FILM), (bmp, 16, (9, 0), FILM), (end - 124, 16, (9, 5), FILM), (bmp, 16, (9, 5), 8 | FILM), (bmp, 16, (9, 5), FILM_709), (bmp + 1, 16, (9, 5), FILM), (bmp, 8192, (4096, 4096), FILM)] {
            assert_eq!(film(&mut sp, &mut m, va, st, mis, tipo), Reply::Denied(Deny::BadCall), "{va:#x} {st} {mis:?} {tipo}");
        }
        assert_eq!(film(&mut sp, &mut m, bmp, 8, (8, 4), 0), Reply::Ok, "tipo 0: pixel");
        // Senza DISPLAY, niente; una nuova app riparte senza bitmap.
        m.fault(APP);
        assert!(m.launch(APP, &AppManifest { caps: haiku_caps::Caps::INPUT, ..TEST_APP }));
        assert_eq!(m.front[APP as usize], Front::default());
        rec(&mut sp, bmp, 10, 8, 4);
        assert_eq!(send(&mut m, &mut sp, 16), Reply::Denied(Deny::NoPerm));
    }

    #[test]
    fn app_elf_nelle_sue_pagine() {
        use haiku_elfload::{EM_AARCH64, EM_X86_64};
        let mut pages = [const { Page::ZERO }; PAGES];
        let x86 = include_bytes!("../../apps/bin/ciao-x86_64.elf");
        let arm = include_bytes!("../../apps/bin/ciao-aarch64.elf");
        let (code, data) = layout(x86, EM_X86_64).unwrap();
        let mut sp = Space { code, data, ..Space::new(0x80_0000_0000, &mut pages) };
        assert_eq!(sp.load_elf(x86, EM_X86_64, &[0xCC]), Some(0x80_0000_0000));
        assert_eq!(sp.load_elf(arm, EM_X86_64, &[0xCC]), None, "macchina sbagliata");
        assert_eq!(data_u64(&mut sp, CIAO_PX + 48), 0, "dati azzerati (bss)");
        let (code, data) = layout(arm, EM_AARCH64).unwrap();
        let mut sp = Space { code, data, ..Space::new(0x8000_0000, sp.pages) };
        assert_eq!(sp.load_elf(arm, EM_AARCH64, &[0]), Some(0x8000_0000));
        assert_eq!(sp.load_elf(x86, EM_AARCH64, &[0]), None);
        // PIE: va a qualunque base (ASLR), l'ingresso segue.
        let mut sp = Space { code, data, ..Space::new(0x8123_4000, sp.pages) };
        assert_eq!(sp.load_elf(arm, EM_AARCH64, &[0]), Some(0x8123_4000));
        // Dati scrivibili spostati nella pagina del codice: rifiutato.
        let mut bad = arm.to_vec();
        let ph = u64::from_le_bytes(bad[32..40].try_into().unwrap()) as usize;
        let data = (0..8).map(|i| ph + 56 * i).find(|&o| bad[o] == 1 && bad[o + 4] & 2 != 0).unwrap(); // PT_LOAD RW
        bad[data + 16..data + 24].copy_from_slice(&0x100u64.to_le_bytes());
        assert_eq!(sp.load_elf(&bad, EM_AARCH64, &[0]), None);
    }

    #[test]
    fn quota_dei_thread_segue_l_uso() {
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(1, &TEST_APP) && m.launch(2, &TEST_APP));
        // 8 thread meno la riserva: la prima app ne prende 4, la seconda i 3 rimasti.
        assert_eq!((m.cpu_threads(1, 4), m.cpu_threads(2, 4)), (4, 3));
        // Due thread della prima finiscono: la loro quota passa alla seconda (tetto 4).
        assert_eq!((m.cpu_threads(1, 2), m.cpu_threads(2, 4)), (2, 4));
        assert_eq!(m.grant(1).unwrap().cpu_threads, 2);
        // L'app si dice ferma: la quota non risale da sola, solo se la richiede.
        m.sb.handle(&mut m.q, 2, Call::Idle);
        assert_eq!((m.cpu_threads(2, 4), m.cpu_threads(2, 4)), (1, 1));
        m.sb.handle(&mut m.q, 2, Call::Want(Res { cpu_threads: 3, ram_kb: 64, ..Res::default() }));
        assert_eq!(m.cpu_threads(2, 4), 4);
        // In sottofondo senza permesso: ferma. Chiusa: i thread devono poter uscire.
        m.sb.set_background(&mut m.q, 1, true);
        assert_eq!(m.cpu_threads(1, 2), 0);
        m.fault(2);
        assert_eq!(m.cpu_threads(2, 4), 4);
    }

    #[test]
    fn thread_chiesti_dall_app() {
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(1, &TEST_APP));
        assert!(m.launch(2, &AppManifest { max: Res { cpu_threads: 2, ..TEST_APP.max }, ..TEST_APP }));
        let mut pages: std::vec::Vec<Page> = (0..PAGES).map(|_| Page::ZERO).collect();
        let mut sp = Space::new(0x8000_0000, &mut pages);
        let (msg, reply) = (sp.data_va(), sp.data_va() + 16);
        let mut idle = |m: &mut Monolith| {
            sp.bytes(msg, CALL_BYTES, true).unwrap().copy_from_slice(&Call::Idle.encode());
            m.call(1, &mut sp, msg, reply);
        };
        // L'app ferma ha la quota minima; un thread nuovo gliela ridà, e non la perde se un altro aspetta.
        assert_eq!(m.cpu_threads(1, 1), 1);
        idle(&mut m);
        assert_eq!(m.cpu_threads(1, 1), 1);
        let mut p2: std::vec::Vec<Page> = (0..PAGES).map(|_| Page::ZERO).collect();
        let s2 = Space::new(0x8000_0000, &mut p2);
        let (code, end) = (s2.base, s2.data_va());
        assert_eq!((1..=4).map(|_| m.thread_start(1, &s2, end - 1)).collect::<std::vec::Vec<_>>(), [Some(1), Some(2), Some(3), None]);
        assert_eq!(m.cpu_threads(1, 4), 4);
        idle(&mut m);
        assert_eq!(m.cpu_threads(1, 4), 4);
        m.thread_end(1, 2);
        assert_eq!((m.thread_start(1, &s2, code), m.thread_start(1, &s2, code)), (Some(2), None));
        (1..4).for_each(|t| m.thread_end(1, t));
        idle(&mut m);
        assert_eq!(m.cpu_threads(1, 1), 1);
        // Fuori dal codice, manifest da due thread, app che non c'è.
        assert_eq!([0, code - 1, end, u64::MAX].map(|e| m.thread_start(1, &s2, e)), [None; 4]);
        assert_eq!((m.thread_start(2, &s2, code), m.thread_start(2, &s2, code)), (Some(1), None));
        assert_eq!((m.thread_start(3, &s2, code), m.thread_start(200, &s2, code)), (None, None));
        // Lo slot riusato non eredita i thread.
        m.fault(1);
        assert!(m.launch(1, &TEST_APP));
        assert_eq!(m.thread_start(1, &s2, code), Some(1));
    }

    /// Un pacchetto firmato può comunque portare un programma rovinato: il kernel lo rifiuta o lo
    /// carica nelle sue pagine, ma non si ferma mai.
    #[test]
    fn programmi_rovinati_non_fermano_il_kernel() {
        use haiku_elfload::{EM_AARCH64, EM_X86_64};
        let mut n = 0x9E37_79B9_7F4A_7C15u64;
        let mut caso = move || {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            n
        };
        for (sano, m) in [(&include_bytes!("../../apps/bin/punto-x86_64.elf")[..], EM_X86_64), (&include_bytes!("../../apps/bin/punto-aarch64.elf")[..], EM_AARCH64)] {
            let mut pages = [const { Page::ZERO }; 64];
            let (mut entrati, mut fuori) = (0, 0);
            for _ in 0..20_000 {
                let mut e = sano.to_vec();
                for _ in 0..1 + caso() % 4 {
                    // Metà dei colpi sulle intestazioni, dove fanno più danno; valori al limite o a caso.
                    let i = (caso() % if caso() & 1 == 0 { 512 } else { e.len() as u64 - 8 }) as usize;
                    match caso() % 4 {
                        0 => e[i] ^= 1 << (caso() % 8),
                        1 => e[i..i + 8].copy_from_slice(&u64::MAX.to_le_bytes()),
                        2 => e[i & !7..(i & !7) + 8].copy_from_slice(&(caso() >> (caso() % 64)).to_le_bytes()),
                        _ => e[i] = caso() as u8,
                    }
                }
                e.truncate(if caso() % 8 == 0 { (caso() % e.len() as u64) as usize } else { e.len() });
                let Some((code, data)) = layout(&e, m).filter(|(c, d)| c + d + MAX_THREADS <= pages.len()) else {
                    fuori += 1;
                    continue;
                };
                let k = code + data + MAX_THREADS;
                pages[k..].iter_mut().for_each(|p| p.0[0] = 0xA5);
                let mut sp = Space { base: 0x80_0000_0000, pages: &mut pages[..k], code, data, zeroed: false };
                if let Some(pc) = sp.load_elf(&e, m, &[0xCC]) {
                    assert!(pc >= sp.base && pc < sp.data_va(), "si parte dal codice");
                    entrati += 1;
                } else {
                    fuori += 1;
                }
                assert!(pages[k..].iter().all(|p| p.0[0] == 0xA5), "scritto fuori dall'app");
            }
            assert!(entrati > 500 && fuori > 500, "{entrati} {fuori}: la prova deve toccare tutte e due le strade");
        }
    }
}
