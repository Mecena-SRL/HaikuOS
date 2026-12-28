//! Quello che le pagine aperte di un sito si dividono: le basi di dati di IndexedDB, chi le tiene aperte, chi aspetta di
//! cambiarle, le transazioni in corso, le serrature (`navigator.locks`) e la posta fra una scheda e l'altra. Ogni pagina
//! (o worker) ha un posto: quando se ne va, quello che teneva torna libero.
use crate::storage::{key, wide, Origin, Shared};
use crate::vault::{Full, Undo, Vault};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// Nell'archivio di un sito: `B` + numero + nome = una base di dati, com'è fatta; `i` + numero = i suoi dati.
const BASE: u8 = b'B';
pub const DATA: u8 = b'i';

/// Una connessione. `call`: qualcuno vuole cambiare la base di dati (versione di adesso, versione nuova o 0 se si cancella),
/// e questa pagina non l'ha ancora saputo; `told`: lo sa.
struct Conn {
    id: u32,
    seat: u32,
    base: String,
    call: Option<(u64, u64)>,
    told: bool,
}
/// Una transazione: quali archivi, se li cambia, e com'erano prima. Una serratura è una transazione sull'archivio `LOCK`
/// di una base di dati che si chiama come lei.
struct Tx {
    id: u32,
    seat: u32,
    base: String,
    scope: Vec<u32>,
    write: bool,
    undo: Option<Undo>,
}
const LOCK: u32 = u32::MAX;

/// Un posto preso.
#[derive(Default)]
struct Place {
    /// È di una pagina, non di un worker.
    page: bool,
    /// La pagina dorme nella cronologia.
    asleep: bool,
    /// Mentre dormiva è successo qualcosa che doveva sapere: chi ci torna la riapre da capo.
    lost: bool,
    /// Le stanze che ascolta, la posta da leggere, e quanto pesa.
    rooms: BTreeSet<Box<str>>,
    post: Vec<Post>,
    weight: usize,
}
/// Una lettera: in che stanza, e i byte.
type Post = (Rc<str>, Rc<[u8]>);
/// Byte che una pagina può avere da leggere: quello che arriva di più si perde.
const POST: usize = 16 << 20;

#[derive(Default)]
pub struct Common {
    last: u32,
    /// Cresce quando cambia qualcosa che una pagina può aspettare.
    pub news: u32,
    /// Chi vuole aprire o cancellare una base di dati: uno alla volta per nome, in ordine d'arrivo.
    asks: Vec<(u32, u32, String)>,
    conns: Vec<Conn>,
    /// In ordine di nascita.
    txs: Vec<Tx>,
    seats: BTreeMap<u32, Place>,
}

impl Common {
    /// Quante cose ci sono da guardare.
    pub fn len(&self) -> usize {
        self.asks.len() + self.conns.len() + self.txs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn next(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    // ── Aprire, cambiare versione, chiudere ───────────────────────────────────────────────

    pub fn ask(&mut self, seat: u32, base: &str) -> u32 {
        let id = self.next();
        self.asks.push((id, seat, base.into()));
        id
    }
    /// Tocca a lui? Chi dorme non fa aspettare nessuno.
    pub fn first(&self, id: u32) -> bool {
        let Some(me) = self.asks.iter().find(|a| a.0 == id) else { return false };
        self.asks.iter().find(|a| a.2 == me.2 && self.seats.get(&a.1).is_some_and(|p| !p.asleep)).is_some_and(|a| a.0 == id)
    }
    pub fn served(&mut self, id: u32) {
        self.asks.retain(|a| a.0 != id);
        self.news += 1;
    }
    pub fn connect(&mut self, seat: u32, base: &str) -> u32 {
        let id = self.next();
        self.conns.push(Conn { id, seat, base: base.into(), call: None, told: false });
        id
    }
    pub fn connected(&self, id: u32) -> bool {
        self.conns.iter().any(|c| c.id == id)
    }
    pub fn close(&mut self, id: u32) {
        self.conns.retain(|c| c.id != id);
        self.news += 1;
    }
    /// Chiede a chi tiene aperta una base di dati di chiuderla: chi dorme non può rispondere, e la perde.
    pub fn call(&mut self, base: &str, old: u64, new: u64) {
        self.conns.retain(|c| match self.seats.get_mut(&c.seat) {
            Some(p) if p.asleep && c.base == base => {
                p.lost = true;
                false
            }
            _ => true,
        });
        for c in self.conns.iter_mut().filter(|c| c.base == base) {
            (c.call, c.told) = (Some((old, new)), false);
        }
        self.news += 1;
    }
    /// Le connessioni di una pagina a cui è stato chiesto, che ancora non lo sanno.
    pub fn calls(&mut self, seat: u32) -> Vec<(u32, u64, u64)> {
        self.conns.iter_mut().filter(|c| c.seat == seat).filter_map(|c| c.call.take().map(|v| (c.id, v.0, v.1))).collect()
    }
    pub fn told(&mut self, id: u32) {
        self.conns.iter_mut().filter(|c| c.id == id).for_each(|c| c.told = true);
        self.news += 1;
    }
    /// Chi tiene ancora aperta una base di dati: nessuno, qualcuno, qualcuno che lo sa già.
    pub fn left(&self, base: &str) -> u8 {
        let mut v = self.conns.iter().filter(|c| c.base == base).peekable();
        if v.peek().is_none() { 0 } else { 1 + v.all(|c| c.told) as u8 }
    }

    // ── Transazioni ───────────────────────────────────────────────────────────────────────

    pub fn begin(&mut self, conn: u32, scope: Vec<u32>, write: bool) -> Option<u32> {
        let c = self.conns.iter().find(|c| c.id == conn)?;
        let (seat, base) = (c.seat, c.base.clone());
        let id = self.next();
        self.txs.push(Tx { id, seat, base, scope, write, undo: None });
        Some(id)
    }
    /// Può cominciare, cioè nessuna nata prima tocca gli stessi archivi (due che leggono soltanto non si danno fastidio)?
    /// `None` = non c'è più.
    pub fn free(&self, id: u32) -> Option<bool> {
        let i = self.txs.iter().position(|t| t.id == id)?;
        let me = &self.txs[i];
        Some(!self.txs[..i].iter().any(|t| t.base == me.base && (t.write || me.write) && t.scope.iter().any(|s| me.scope.contains(s))))
    }
    /// Una pagina ha ancora transazioni in corso? (Le serrature non contano.)
    pub fn busy(&self, seat: u32) -> bool {
        self.txs.iter().any(|t| t.seat == seat && t.scope != [LOCK])
    }

    /// Una pagina ha una transazione che sta girando? Un worker che apre la stessa base di dati resterebbe ad aspettarla.
    pub fn tied(&self) -> bool {
        self.txs.iter().filter(|t| t.scope != [LOCK] && self.seats.get(&t.seat).is_some_and(|p| p.page)).take(16).any(|t| self.free(t.id) == Some(true))
    }

    // ── Serrature ─────────────────────────────────────────────────────────────────────────

    /// Si mette in fila per una serratura: [`Common::free`] dice quando è sua. `steal` = la toglie a chi ce l'ha.
    pub fn lock(&mut self, seat: u32, name: &str, shared: bool, steal: bool) -> u32 {
        let id = self.next();
        let t = Tx { id, seat, base: name.into(), scope: alloc::vec![LOCK], write: !shared, undo: None };
        if steal {
            let had: Vec<u32> = self.locks().filter(|l| l.1 == name && l.4).map(|l| l.0).collect();
            self.txs.retain(|t| !had.contains(&t.id));
            self.txs.insert(0, t);
        } else {
            self.txs.push(t);
        }
        self.news += 1;
        id
    }
    /// Ogni serratura: numero, nome, se si può tenere in tanti, di chi è, se ce l'ha già.
    pub fn locks(&self) -> impl Iterator<Item = (u32, &str, bool, u32, bool)> {
        self.txs.iter().filter(|t| t.scope == [LOCK]).map(|t| (t.id, &*t.base, !t.write, t.seat, self.free(t.id) == Some(true)))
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
                p.weight = weight;
            }
        }
        self.news += 1;
    }
    pub fn letters(&mut self, seat: u32) -> Vec<Post> {
        self.seats.get_mut(&seat).map_or(Vec::new(), |p| {
            p.weight = 0;
            core::mem::take(&mut p.post)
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
    /// Lascia andare le transazioni di una pagina, e se la pagina finisce anche il resto.
    fn leave(&mut self, seat: u32, all: bool) {
        for t in self.common.txs.extract_if(.., |t| t.seat == seat) {
            t.undo.into_iter().for_each(|u| self.vault.rollback(u));
            self.common.seats.get_mut(&seat).into_iter().for_each(|p| p.lost = true);
        }
        if all {
            self.common.conns.retain(|c| c.seat != seat);
            self.common.asks.retain(|a| a.1 != seat);
            self.common.seats.remove(&seat);
        }
        self.common.news += 1;
    }
    /// I dati non ci sono più: neanche chi li teneva aperti.
    pub fn forget_all(&mut self) {
        let c = &mut self.common;
        c.txs.retain(|t| t.scope == [LOCK]);
        c.conns.clear();
        c.seats.values_mut().for_each(|p| p.lost = p.asleep);
        c.news += 1;
    }

    /// Cambia l'archivio dentro una transazione; `None` = non c'è più.
    pub fn change(&mut self, tx: u32, f: impl FnOnce(&mut Vault, &mut Undo) -> Result<(), Full>) -> Option<Result<(), Full>> {
        let Origin { common, vault, .. } = self;
        let t = common.txs.iter_mut().find(|t| t.id == tx)?;
        if t.undo.is_none() {
            t.undo = Some(vault.begin());
        }
        Some(f(vault, t.undo.as_mut()?))
    }
    /// Finisce una transazione: quello che ha cambiato vale, o non è mai successo.
    pub fn end(&mut self, tx: u32, ok: bool) -> bool {
        let Some(i) = self.common.txs.iter().position(|t| t.id == tx) else { return false };
        if let Some(u) = self.common.txs.remove(i).undo {
            if ok { self.vault.commit(u) } else { self.vault.rollback(u) }
        }
        self.common.news += 1;
        true
    }

    /// Le basi di dati: numero, nome e com'è fatta ognuna.
    pub fn bases(&self) -> impl Iterator<Item = (u32, &str, crate::vault::Spot)> {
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
    /// Le novità che ha già visto.
    pub seen: u32,
}

impl Seat {
    pub fn new(store: Shared, page: bool) -> Seat {
        let id = store.borrow_mut().sit(page);
        let seen = store.borrow().common.news;
        Seat { store, id, seen }
    }
    /// È cambiato qualcosa dall'ultima volta?
    pub fn news(&mut self) -> bool {
        let n = self.store.borrow().common.news;
        core::mem::replace(&mut self.seen, n) != n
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
