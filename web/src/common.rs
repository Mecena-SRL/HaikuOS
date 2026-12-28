//! Quello che le pagine aperte di un sito si dividono: le basi di dati di IndexedDB, chi le tiene aperte, chi aspetta di
//! cambiarle, le transazioni in corso, le serrature (`navigator.locks`) e la posta fra una scheda e l'altra. Ogni pagina
//! (o worker) ha un posto: quando se ne va, quello che teneva torna libero.
use crate::storage::{key, wide, Origin, Shared};
use crate::vault::{Full, Spot, Undo, Vault};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::mem::take;

/// Nell'archivio di un sito: `B` + numero + nome = una base di dati, com'è fatta; `i` + numero = i suoi dati.
const BASE: u8 = b'B';
pub const DATA: u8 = b'i';

/// Una connessione. `told`: sa che qualcuno vuole cambiare la base di dati.
struct Conn {
    seat: u32,
    base: Rc<str>,
    told: bool,
}
/// Chi è in fila per degli archivi di una base di dati: una transazione. Una serratura è in fila per l'archivio `LOCK` di una
/// base che si chiama come lei; chi vuole aprire o cancellare una base di dati, per `OPEN`: uno alla volta.
struct Tx {
    seat: u32,
    base: Rc<str>,
    scope: Vec<u32>,
    write: bool,
    /// Quante file non sono ancora arrivate a lei: 0 = può andare.
    wait: usize,
    /// Com'erano prima gli archivi che ha cambiato.
    undo: Option<Undo>,
}
const LOCK: u32 = u32::MAX;
const OPEN: u32 = LOCK - 1;
impl Tx {
    /// È una transazione vera?
    fn real(&self) -> bool {
        self.scope.first().is_none_or(|s| *s < OPEN)
    }
}
/// La fila per un archivio: chi c'è, in ordine d'arrivo, e se lo cambia. I primi `on`, fino al numero `last`, ce l'hanno: uno
/// che lo cambia, o tanti che leggono soltanto.
#[derive(Default)]
struct Line {
    all: BTreeMap<u32, bool>,
    on: usize,
    last: u32,
}
/// Quello che una pagina aspettava. `[n, GO, 0]`: tocca al numero `n`; `[n, GONE, 0]`: `n` non c'è più; se no qualcuno chiede
/// alla connessione `n` di chiudersi, per portare la base di dati da una versione a un'altra (0 = per cancellarla).
pub type Note = [f64; 3];
const GO: f64 = -1.0;
const GONE: f64 = -2.0;

/// Un posto preso.
#[derive(Default)]
struct Place {
    /// È di una pagina, non di un worker.
    page: bool,
    /// La pagina dorme nella cronologia.
    asleep: bool,
    /// Mentre dormiva è successo qualcosa che doveva sapere: chi ci torna la riapre da capo.
    lost: bool,
    /// C'è qualcosa da sapere: le note, o la posta.
    news: bool,
    notes: VecDeque<Note>,
    /// Le stanze che ascolta, la posta da leggere, e quanto pesa.
    rooms: BTreeSet<Box<str>>,
    post: Vec<Post>,
    weight: usize,
}
/// Una lettera: in che stanza, e i byte.
type Post = (Rc<str>, Rc<[u8]>);
/// Byte che una pagina può avere da leggere: quello che arriva di più si perde.
const POST: usize = 16 << 20;

fn note(seats: &mut BTreeMap<u32, Place>, seat: u32, n: Note) {
    if let Some(p) = seats.get_mut(&seat).filter(|p| p.notes.back() != Some(&n)) {
        p.notes.push_back(n);
        p.news = true;
    }
}

#[derive(Default)]
pub struct Common {
    /// Quanti numeri ha dato: a chi arriva da `START` in su, a chi passa davanti a tutti da lì in giù.
    last: u32,
    first: u32,
    conns: BTreeMap<u32, Conn>,
    txs: BTreeMap<u32, Tx>,
    lines: BTreeMap<(Rc<str>, u32), Line>,
    seats: BTreeMap<u32, Place>,
}
const START: u32 = 1 << 31;

impl Common {
    /// Quante cose guarda chi le guarda tutte.
    pub fn crowd(&self) -> usize {
        self.conns.len() + self.txs.len()
    }
    fn next(&mut self) -> u32 {
        self.last += 1;
        START + self.last
    }

    // ── File ──────────────────────────────────────────────────────────────────────────────

    /// Si mette in fila. Se non tocca subito a lei ([`Common::free`]) lo dirà una nota.
    fn queue(&mut self, id: u32, seat: u32, base: Rc<str>, mut scope: Vec<u32>, write: bool) -> u32 {
        scope.sort_unstable();
        scope.dedup();
        let mut wait = 0;
        for s in &scope {
            let l = self.lines.entry((base.clone(), *s)).or_default();
            if l.on == 0 || !write && l.on == l.all.len() && l.all.values().next() == Some(&false) {
                (l.on, l.last) = (l.on + 1, id);
            } else {
                wait += 1;
            }
            l.all.insert(id, write);
        }
        self.txs.insert(id, Tx { seat, base, scope, write, wait, undo: None });
        id
    }
    /// Esce dalle file: chi aspettava lei va avanti.
    fn quit(&mut self, id: u32) -> Option<Tx> {
        let t = self.txs.remove(&id)?;
        for s in &t.scope {
            let k = (t.base.clone(), *s);
            let Some(l) = self.lines.get_mut(&k) else { continue };
            l.all.remove(&id);
            l.on -= (l.on > 0 && id <= l.last) as usize;
            while let Some((id, write)) = l.all.range(if l.on == 0 { 0 } else { l.last + 1 }..).next().map(|x| (*x.0, *x.1)) {
                if l.on > 0 && (write || l.all.values().next() == Some(&true)) {
                    break;
                }
                (l.on, l.last) = (l.on + 1, id);
                let Some(t) = self.txs.get_mut(&id) else { continue };
                t.wait -= 1;
                if t.wait == 0 {
                    note(&mut self.seats, t.seat, [id as f64, GO, 0.0]);
                }
            }
            if l.all.is_empty() {
                self.lines.remove(&k);
            }
        }
        Some(t)
    }
    /// Tocca a lei? `None` = non c'è più.
    pub fn free(&self, id: u32) -> Option<bool> {
        self.txs.get(&id).map(|t| t.wait == 0)
    }

    // ── Aprire, cambiare versione, chiudere ───────────────────────────────────────────────

    /// Si mette in fila per aprire o cancellare una base di dati.
    pub fn ask(&mut self, seat: u32, base: &str) -> u32 {
        let id = self.next();
        self.queue(id, seat, base.into(), alloc::vec![OPEN], true)
    }
    /// Chi vuole cambiare una base di dati guardi se adesso può.
    fn wake(&mut self, base: &Rc<str>) {
        let first = self.lines.get(&(base.clone(), OPEN)).and_then(|l| l.all.keys().next());
        if let Some((id, t)) = first.and_then(|id| self.txs.get_key_value(id)) {
            note(&mut self.seats, t.seat, [*id as f64, GO, 0.0]);
        }
    }
    pub fn connect(&mut self, seat: u32, base: &str) -> u32 {
        let id = self.next();
        self.conns.insert(id, Conn { seat, base: base.into(), told: false });
        id
    }
    pub fn close(&mut self, id: u32) {
        if let Some(c) = self.conns.remove(&id) {
            self.wake(&c.base);
        }
    }
    /// Chiede a chi tiene aperta una base di dati di chiuderla: chi dorme non può rispondere, e la perde.
    pub fn call(&mut self, base: &str, old: u64, new: u64) {
        let seats = &mut self.seats;
        self.conns.retain(|id, c| {
            let Some(p) = seats.get_mut(&c.seat).filter(|_| &*c.base == base) else { return true };
            p.lost |= p.asleep;
            c.told = false;
            if !p.asleep {
                note(seats, c.seat, [*id as f64, old as f64, new as f64]);
                return true;
            }
            false
        });
    }
    /// Una connessione l'ha saputo.
    pub fn told(&mut self, id: u32) {
        let Some(c) = self.conns.get_mut(&id) else { return };
        c.told = true;
        let base = c.base.clone();
        self.wake(&base);
    }
    /// Chi tiene ancora aperta una base di dati: nessuno, qualcuno, qualcuno che lo sa già.
    pub fn left(&self, base: &str) -> u8 {
        let mut v = self.conns.values().filter(|c| &*c.base == base).peekable();
        if v.peek().is_none() { 0 } else { 1 + v.all(|c| c.told) as u8 }
    }

    // ── Transazioni e serrature ───────────────────────────────────────────────────────────

    pub fn begin(&mut self, conn: u32, scope: Vec<u32>, write: bool) -> Option<u32> {
        let c = self.conns.get(&conn)?;
        let (seat, base, id) = (c.seat, c.base.clone(), self.next());
        Some(self.queue(id, seat, base, scope, write))
    }
    /// Una pagina ha ancora transazioni in corso?
    pub fn busy(&self, seat: u32) -> bool {
        self.txs.values().any(|t| t.seat == seat && t.real())
    }
    /// Una pagina ha una transazione che sta girando? Un worker che apre la stessa base di dati resterebbe ad aspettarla.
    pub fn tied(&self) -> bool {
        self.txs.values().filter(|t| t.real() && self.seats.get(&t.seat).is_some_and(|p| p.page)).take(16).any(|t| t.wait == 0)
    }
    /// Si mette in fila per una serratura. `steal` = passa davanti a tutti, e la toglie a chi ce l'ha.
    pub fn lock(&mut self, seat: u32, name: &str, shared: bool, steal: bool) -> u32 {
        let (mut id, base) = (self.next(), Rc::from(name));
        if steal {
            self.first += 1;
            id = START - self.first;
            let had = self.lines.get_mut(&(Rc::clone(&base), LOCK)).map_or(Vec::new(), |l| (0..take(&mut l.on)).filter_map(|_| l.all.pop_first()).collect());
            for (id, _) in had {
                self.txs.remove(&id).into_iter().for_each(|t| note(&mut self.seats, t.seat, [id as f64, GONE, 0.0]));
            }
        }
        self.queue(id, seat, base, alloc::vec![LOCK], !shared)
    }
    /// Ogni serratura: nome, se si può tenere in tanti, di chi è, se ce l'ha già.
    pub fn locks(&self) -> impl Iterator<Item = (&str, bool, u32, bool)> {
        self.txs.values().filter(|t| t.scope == [LOCK]).map(|t| (&*t.base, !t.write, t.seat, t.wait == 0))
    }

    // ── Posta fra le schede ───────────────────────────────────────────────────────────────

    /// Una pagina ascolta una stanza, o smette.
    pub fn join(&mut self, seat: u32, room: &str, on: bool) {
        let Some(p) = self.seats.get_mut(&seat) else { return };
        if on { p.rooms.insert(room.into()); } else { p.rooms.remove(room); }
    }
    /// Qualcun altro ascolta questa stanza?
    pub fn heard(&self, seat: u32, room: &str) -> bool {
        self.seats.iter().any(|(id, p)| *id != seat && p.rooms.contains(room))
    }
    /// Una lettera per tutti gli altri che ascoltano una stanza. Chi dorme trova al risveglio quelle di `localStorage`
    /// (`s`); a un canale avrebbe dovuto rispondere: è persa.
    pub fn post(&mut self, seat: u32, room: &str, b: &[u8]) {
        let m: Post = (room.into(), b.into());
        for p in self.seats.iter_mut().filter(|(id, p)| **id != seat && p.rooms.contains(room)).map(|p| p.1) {
            let weight = p.weight + b.len() + 64;
            if p.asleep && room != "s" || weight > POST {
                p.lost = true;
            } else {
                p.post.push(m.clone());
                (p.weight, p.news) = (weight, true);
            }
        }
    }
    pub fn letters(&mut self, seat: u32) -> Vec<Post> {
        self.seats.get_mut(&seat).map_or(Vec::new(), |p| {
            p.weight = 0;
            take(&mut p.post)
        })
    }
}

impl Origin {
    /// Prende un posto.
    pub fn sit(&mut self, page: bool) -> u32 {
        let id = self.common.next();
        self.common.seats.insert(id, Place { page, ..Place::default() });
        id
    }
    /// Una pagina esce dalle file in cui è, e se finisce lascia anche il resto.
    fn leave(&mut self, seat: u32, all: bool) {
        let v: Vec<u32> = self.common.txs.iter().filter(|t| t.1.seat == seat).map(|t| *t.0).collect();
        self.common.seats.get_mut(&seat).into_iter().for_each(|p| p.lost |= !v.is_empty());
        if all {
            self.common.seats.remove(&seat);
        }
        for id in v {
            self.end(id, false);
        }
        if all {
            let v: Vec<Conn> = self.common.conns.extract_if(.., |_, c| c.seat == seat).map(|c| c.1).collect();
            v.iter().for_each(|c| self.common.wake(&c.base));
        }
    }
    /// I dati non ci sono più: neanche chi li teneva aperti.
    pub fn forget_all(&mut self) {
        let c = &mut self.common;
        let v: Vec<u32> = c.txs.iter().filter(|t| t.1.real()).map(|t| *t.0).collect();
        for id in v {
            c.quit(id);
        }
        for (id, x) in take(&mut c.conns) {
            note(&mut c.seats, x.seat, [id as f64, GONE, 0.0]);
            c.wake(&x.base);
        }
        c.seats.values_mut().for_each(|p| p.lost |= p.asleep);
    }

    /// Cambia l'archivio dentro una transazione; `None` = non c'è più.
    pub fn change(&mut self, tx: u32, f: impl FnOnce(&mut Vault, &mut Undo) -> Result<(), Full>) -> Option<Result<(), Full>> {
        let Origin { common, vault, .. } = self;
        let t = common.txs.get_mut(&tx)?;
        if t.undo.is_none() {
            t.undo = Some(vault.begin());
        }
        Some(f(vault, t.undo.as_mut()?))
    }
    /// Finisce una transazione: quello che ha cambiato vale, o non è mai successo.
    pub fn end(&mut self, tx: u32, ok: bool) -> bool {
        let Some(t) = self.common.quit(tx) else { return false };
        if let Some(u) = t.undo {
            if ok { self.vault.commit(u) } else { self.vault.rollback(u) }
        }
        true
    }

    /// Com'è fatta una base di dati.
    pub fn base(&self, id: u32) -> Option<Spot> {
        self.vault.under(&key(BASE, &[&id.to_be_bytes()])).next().map(|x| x.1)
    }
    /// Le basi di dati: numero, nome e com'è fatta ognuna.
    pub fn bases(&self) -> impl Iterator<Item = (u32, &str, Spot)> {
        self.vault.under(&[BASE]).map(|x| (wide(&x.0[1..]), str::from_utf8(x.0.get(5..).unwrap_or(&[])).unwrap_or(""), x.1))
    }
    /// Un numero per una base di dati nuova.
    pub fn new_base(&mut self) -> u32 {
        self.last += 1;
        self.last
    }
    pub fn base_key(id: u32, name: &str) -> Vec<u8> {
        key(BASE, &[&id.to_be_bytes(), name.as_bytes()])
    }
}

/// Il posto di una pagina.
pub struct Seat {
    pub store: Shared,
    pub id: u32,
}

impl Seat {
    pub fn new(store: Shared, page: bool) -> Seat {
        let id = store.borrow_mut().sit(page);
        Seat { store, id }
    }
    /// È successo qualcosa dall'ultima volta? Le note, un po' per volta.
    pub fn news(&self) -> Option<Vec<Note>> {
        let mut o = self.store.borrow_mut();
        let p = o.common.seats.get_mut(&self.id).filter(|p| p.news)?;
        let n = p.notes.len().min(1000);
        p.news = n < p.notes.len();
        Some(p.notes.drain(..n).collect())
    }
    /// La pagina ha transazioni in corso?
    pub fn busy(&self) -> bool {
        self.store.borrow().common.busy(self.id)
    }
    /// La pagina va a dormire nella cronologia, o si sveglia. Falso = non può tornare com'era: teneva qualcosa che serve
    /// agli altri, o intanto è successo qualcosa che doveva sapere.
    pub fn sleep(&self, on: bool) -> bool {
        let mut o = self.store.borrow_mut();
        if on {
            o.leave(self.id, false);
        }
        o.common.seats.get_mut(&self.id).is_some_and(|p| {
            p.asleep = on;
            !p.lost
        })
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        if let Ok(mut o) = self.store.try_borrow_mut() {
            o.leave(self.id, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn chi_si_libera_avvisa_solo_chi_tocca() {
        let st = crate::storage::new_shared("https://a.test");
        let (a, b) = (Seat::new(st.clone(), true), Seat::new(st.clone(), true));
        let mut o = st.borrow_mut();
        let (ca, cb) = (o.common.connect(a.id, "x"), o.common.connect(b.id, "x"));
        let mut tx = |c, scope: &[u32], write| o.common.begin(c, scope.to_vec(), write).unwrap();
        // due leggono insieme; chi cambia lo stesso archivio aspetta tutti e due, e chi legge dopo aspetta lui
        let (r1, r2, w, r3, other) = (tx(ca, &[1], false), tx(cb, &[1, 2], false), tx(ca, &[2, 1], true), tx(cb, &[1], false), tx(ca, &[3], true));
        let free = |o: &Origin| [r1, r2, w, r3, other].map(|t| o.common.free(t));
        assert_eq!(free(&o), [true, true, false, false, true].map(Some));
        assert!(o.end(r2, true) && o.common.free(w) == Some(false));
        o.end(r1, true);
        assert_eq!(free(&o), [None, None, Some(true), Some(false), Some(true)]);
        // chi se ne va lascia il posto: la nota arriva alla pagina che aspettava, una volta sola
        o.leave(a.id, false);
        assert_eq!(free(&o), [None, None, None, Some(true), None]);
        drop(o);
        assert_eq!((a.news().unwrap(), b.news().unwrap()), (vec![[w as f64, GO, 0.0]], vec![[r3 as f64, GO, 0.0]]));
        assert!(a.news().is_none() && b.news().is_none());

        // serrature: in tanti, da soli, rubate
        let mut o = st.borrow_mut();
        let c = &mut o.common;
        let (s1, s2, e, s3) = (c.lock(a.id, "l", true, false), c.lock(b.id, "l", true, false), c.lock(a.id, "l", false, false), c.lock(b.id, "l", true, false));
        assert_eq!([s1, s2, e, s3].map(|t| c.free(t)), [true, true, false, false].map(Some));
        let t = c.lock(a.id, "l", false, true);
        assert_eq!([s1, s2, e, s3, t].map(|t| c.free(t)), [None, None, Some(false), Some(false), Some(true)]);
        // chi la aspettava rinuncia: quando si libera tocca a quello dopo
        c.quit(e);
        c.quit(t);
        assert_eq!((c.free(s3), c.locks().count()), (Some(true), 1));
        drop(o);
        assert_eq!((a.news().unwrap(), b.news().unwrap()), (vec![[s1 as f64, GONE, 0.0]], vec![[s2 as f64, GONE, 0.0], [s3 as f64, GO, 0.0]]));

        // aprire: uno alla volta; chi vuole cambiare la base di dati sa quando gli altri l'hanno chiusa
        let mut o = st.borrow_mut();
        let c = &mut o.common;
        let (q1, q2) = (c.ask(a.id, "x"), c.ask(b.id, "x"));
        assert_eq!((c.free(q1), c.free(q2), c.left("x")), (Some(true), Some(false), 1));
        c.call("x", 1, 2);
        c.told(ca);
        c.told(cb);
        assert_eq!(c.left("x"), 2);
        c.close(ca);
        c.close(cb);
        assert_eq!(c.left("x"), 0);
        c.quit(q1);
        assert!(c.lines.len() == 3 && c.free(q2) == Some(true));
        drop(o);
        assert_eq!(a.news().unwrap(), [[ca as f64, 1.0, 2.0], [q1 as f64, GO, 0.0]]);
        assert_eq!(b.news().unwrap(), [[cb as f64, 1.0, 2.0], [q2 as f64, GO, 0.0]]);
    }
}
