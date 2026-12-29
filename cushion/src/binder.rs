//! Binder: il centralino con cui le app Android si parlano (`/dev/binder`, `hwbinder`, `vndbinder`). In Linux è un driver del
//! kernel; qui è nostro, scritto dal protocollo, e vive dentro una sessione: non c'è modo di parlare con un'altra app.
//! Della memoria dei processi sa solo quello che gli dice `Peers`.

use alloc::{collections::{BTreeMap, VecDeque}, rc::{Rc, Weak}, vec::Vec};

pub(crate) trait Peers {
    fn read(&mut self, pid: i32, at: u64, len: u64) -> Result<Vec<u8>, i64>;
    /// Scrive anche dove il processo può solo leggere: è la sua zona di arrivo.
    fn put(&mut self, pid: i32, at: u64, b: &[u8]) -> Result<(), i64>;
    /// Dà a `to` un descrittore uguale a `fd` di `from`.
    fn dup(&mut self, from: i32, fd: u32, to: i32) -> Result<u32, i64>;
    /// L'utente effettivo di chi manda.
    fn uid(&mut self, pid: i32) -> u32;
}

const BC_TRANSACTION: u32 = 0x4040_6300;
const BC_REPLY: u32 = 0x4040_6301;
const BC_FREE_BUFFER: u32 = 0x4008_6303;
const BC_INCREFS: u32 = 0x4004_6304;
const BC_ACQUIRE: u32 = 0x4004_6305;
const BC_RELEASE: u32 = 0x4004_6306;
const BC_DECREFS: u32 = 0x4004_6307;
const BC_INCREFS_DONE: u32 = 0x4010_6308;
const BC_ACQUIRE_DONE: u32 = 0x4010_6309;
const BC_REGISTER_LOOPER: u32 = 0x630B;
const BC_ENTER_LOOPER: u32 = 0x630C;
const BC_EXIT_LOOPER: u32 = 0x630D;
const BC_REQUEST_DEATH: u32 = 0x400C_630E;
const BC_CLEAR_DEATH: u32 = 0x400C_630F;
const BC_DEAD_DONE: u32 = 0x4008_6310;
const BC_TRANSACTION_SG: u32 = 0x4048_6311;
const BC_REPLY_SG: u32 = 0x4048_6312;

const BR_TRANSACTION: u32 = 0x8040_7202;
const BR_TRANSACTION_SEC_CTX: u32 = 0x8048_7202;
const BR_REPLY: u32 = 0x8040_7203;
const BR_DEAD_REPLY: u32 = 0x7205;
const BR_COMPLETE: u32 = 0x7206;
const BR_INCREFS: u32 = 0x8010_7207;
const BR_ACQUIRE: u32 = 0x8010_7208;
const BR_RELEASE: u32 = 0x8010_7209;
const BR_DECREFS: u32 = 0x8010_720A;
const BR_NOOP: u32 = 0x720C;
const BR_SPAWN_LOOPER: u32 = 0x720D;
const BR_DEAD_BINDER: u32 = 0x8008_720F;
const BR_CLEAR_DONE: u32 = 0x8008_7210;
const BR_FAILED_REPLY: u32 = 0x7211;

const BINDER: u32 = 0x7362_2A85;
const WEAK_BINDER: u32 = 0x7762_2A85;
const HANDLE: u32 = 0x7368_2A85;
const WEAK_HANDLE: u32 = 0x7768_2A85;
const FD: u32 = 0x6664_2A85;
const FDA: u32 = 0x6664_6185;
const PTR: u32 = 0x7074_2A85;

const ONE_WAY: u32 = 1;
const ACCEPT_FDS: u32 = 0x10;
/// Il nodo vuole sapere il contesto di sicurezza di chi chiama (`servicemanager`).
const WANTS_CTX: u32 = 0x1000;
const CONTEXT: &[u8] = b"u:r:untrusted_app:s0\0";

fn num(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |x| x.iter().rev().fold(0, |v, &c| v << 8 | c as u64))
}

fn set(b: &mut [u8], at: usize, v: u64, n: usize) {
    b[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

/// Un comando di ritorno con le sue parole.
fn br(code: u32, words: &[u64]) -> Vec<u8> {
    let mut v = code.to_le_bytes().to_vec();
    words.iter().for_each(|w| v.extend(w.to_le_bytes()));
    v
}

type Who = (u32, i32);

struct Node {
    owner: u32,
    ptr: u64,
    cookie: u64,
    flags: u32,
    /// Maniglie e messaggi in volo che lo tengono.
    holds: u32,
    /// Messaggi senza risposta: uno per volta, gli altri in fila.
    busy: bool,
    queue: VecDeque<Work>,
}

#[derive(Default)]
struct Ref {
    node: u64,
    strong: u32,
    weak: u32,
    death: Option<u64>,
}

struct Buf {
    len: u64,
    /// Maniglie date col messaggio, e il nodo a cui è diretto: si lasciano con `BC_FREE_BUFFER`.
    handles: Vec<u32>,
    node: Option<u64>,
    one_way: bool,
}

/// Qualcosa da leggere: i byte del comando, e chi aspetta risposta.
struct Work {
    out: Vec<u8>,
    from: Option<Who>,
    /// Vero per un messaggio o una risposta: dopo di questo la lettura finisce.
    last: bool,
}

impl Work {
    fn new(code: u32, words: &[u64]) -> Work {
        Work { out: br(code, words), from: None, last: false }
    }
}

enum Frame {
    /// Ho chiamato e aspetto.
    Sent,
    /// Devo rispondere a questo.
    Got(Who),
}

#[derive(Default)]
struct Thread {
    todo: VecDeque<Work>,
    stack: Vec<Frame>,
    looper: bool,
    idle: bool,
}

struct Proc {
    ctx: u8,
    pid: i32,
    alive: Weak<u32>,
    /// Zona di arrivo (`mmap`): dove comincia, quanto è lunga, cosa è occupato.
    base: u64,
    size: u64,
    bufs: BTreeMap<u64, Buf>,
    refs: BTreeMap<u32, Ref>,
    todo: VecDeque<Work>,
    threads: BTreeMap<i32, Thread>,
    max: u32,
    asked: bool,
    spawned: u32,
}

impl Proc {
    fn alloc(&mut self, len: u64) -> Option<u64> {
        let len = len.checked_next_multiple_of(8)?.max(8);
        let mut at = 0;
        for (&s, b) in &self.bufs {
            if s - at >= len {
                break;
            }
            at = s + b.len;
        }
        (len <= self.size.checked_sub(at)?).then(|| {
            self.bufs.insert(at, Buf { len, handles: Vec::new(), node: None, one_way: false });
            at
        })
    }

    fn thread(&mut self, tid: i32) -> &mut Thread {
        self.threads.entry(tid).or_default()
    }
}

#[derive(Default)]
pub(crate) struct Binder {
    procs: BTreeMap<u32, Proc>,
    nodes: BTreeMap<u64, Node>,
    manager: [Option<u64>; 3],
    next: u64,
}

impl Binder {
    /// `open` di un centralino: `ctx` 0 `binder`, 1 `hwbinder`, 2 `vndbinder`. Finché il valore vive, il processo c'è.
    pub fn open(&mut self, ctx: u8, pid: i32) -> Rc<u32> {
        self.next += 1;
        let id = Rc::new(self.next as u32);
        let p = Proc { ctx, pid, alive: Rc::downgrade(&id), base: 0, size: 0, bufs: BTreeMap::new(), refs: BTreeMap::new(), todo: VecDeque::new(), threads: BTreeMap::new(), max: 0, asked: false, spawned: 0 };
        self.procs.insert(*id, p);
        id
    }

    pub fn mapped(&mut self, id: u32, pid: i32, base: u64, size: u64) -> bool {
        self.procs.get_mut(&id).filter(|p| p.pid == pid && p.size == 0).map(|p| (p.base, p.size) = (base, size)).is_some()
    }

    /// Il processo è quello che l'ha aperto? Un figlio di `fork` deve aprirsene uno suo.
    pub fn owns(&self, id: u32, pid: i32) -> bool {
        self.procs.get(&id).is_some_and(|p| p.pid == pid)
    }

    /// Per `poll` ed `epoll`.
    pub fn ready(&self, id: u32) -> bool {
        self.procs.get(&id).is_some_and(|p| !p.todo.is_empty() || p.threads.values().any(|t| !t.todo.is_empty()))
    }

    pub fn max_threads(&mut self, id: u32, n: u32) {
        self.procs.get_mut(&id).into_iter().for_each(|p| p.max = n);
    }

    /// `SET_CONTEXT_MGR`: uno solo per centralino.
    pub fn manage(&mut self, id: u32, flags: u32) -> bool {
        let Some(ctx) = self.procs.get(&id).map(|p| p.ctx as usize) else { return false };
        if self.manager[ctx].is_some() {
            return false;
        }
        let n = self.node(id, 0, 0, flags);
        self.nodes.get_mut(&n).into_iter().for_each(|n| n.holds += 1);
        self.manager[ctx] = Some(n);
        true
    }

    /// Conti di `maniglia`, per `GET_NODE_INFO_FOR_REF`.
    pub fn holders(&self, id: u32, handle: u32) -> Option<u32> {
        let r = self.procs.get(&id)?.refs.get(&handle)?;
        Some(self.nodes.get(&r.node)?.holds)
    }

    fn node(&mut self, owner: u32, ptr: u64, cookie: u64, flags: u32) -> u64 {
        if let Some((&k, _)) = self.nodes.iter().find(|(_, n)| n.owner == owner && n.ptr == ptr) {
            return k;
        }
        self.next += 1;
        self.nodes.insert(self.next, Node { owner, ptr, cookie, flags, holds: 0, busy: false, queue: VecDeque::new() });
        self.next
    }

    /// Un comando per chi possiede il nodo: al thread `tid` se è quello che sta parlando.
    fn tell(&mut self, owner: u32, tid: i32, codes: [u32; 2], ptr: u64, cookie: u64) {
        let Some(p) = self.procs.get_mut(&owner) else { return };
        // `tid` non è zero solo se chi possiede il nodo è chi sta parlando: lo legge prima di andare avanti.
        let q = if tid != 0 { &mut p.thread(tid).todo } else { &mut p.todo };
        codes.into_iter().for_each(|c| q.push_back(Work::new(c, &[ptr, cookie])));
    }

    fn hold(&mut self, node: u64, tid: i32) {
        let Some(n) = self.nodes.get_mut(&node) else { return };
        n.holds += 1;
        // Il gestore del contesto non si conta: c'è finché c'è il suo processo.
        if n.holds == 1 && n.ptr != 0 {
            let (o, p, c) = (n.owner, n.ptr, n.cookie);
            self.tell(o, tid, [BR_INCREFS, BR_ACQUIRE], p, c);
        }
    }

    fn drop_hold(&mut self, node: u64) {
        let Some(n) = self.nodes.get_mut(&node) else { return };
        n.holds = n.holds.saturating_sub(1);
        if n.holds == 0 {
            let (o, p, c) = (n.owner, n.ptr, n.cookie);
            self.nodes.remove(&node);
            if p != 0 {
                self.tell(o, 0, [BR_RELEASE, BR_DECREFS], p, c);
            }
        }
    }

    /// La maniglia di `id` per il nodo, con un conto forte in più; `tid` è chi l'ha mandato.
    fn give(&mut self, id: u32, node: u64, tid: i32) -> u32 {
        let manager = self.manager.contains(&Some(node));
        let Some(p) = self.procs.get_mut(&id) else { return 0 };
        let had = p.refs.iter().find(|r| r.1.node == node).map(|r| *r.0);
        let h = had.unwrap_or_else(|| if manager { 0 } else { (1..).find(|i| !p.refs.contains_key(i)).unwrap_or(0) });
        p.refs.entry(h).or_insert_with(|| Ref { node, ..Ref::default() }).strong += 1;
        if had.is_none() {
            self.hold(node, tid);
        }
        h
    }

    /// `BC_INCREFS`, `ACQUIRE`, `RELEASE`, `DECREFS` su una maniglia.
    fn count(&mut self, id: u32, h: u32, strong: bool, up: bool) {
        let manager = self.procs.get(&id).and_then(|p| self.manager[p.ctx as usize]);
        let Some(p) = self.procs.get_mut(&id) else { return };
        // La maniglia 0 nasce alla prima volta che uno la prende.
        if h == 0 && up && !p.refs.contains_key(&0) {
            let Some(node) = manager else { return };
            p.refs.insert(0, Ref { node, ..Ref::default() });
            self.nodes.get_mut(&node).into_iter().for_each(|n| n.holds += 1);
        }
        let Some(r) = self.procs.get_mut(&id).and_then(|p| p.refs.get_mut(&h)) else { return };
        let c = if strong { &mut r.strong } else { &mut r.weak };
        *c = if up { c.saturating_add(1) } else { c.saturating_sub(1) };
        if r.strong == 0 && r.weak == 0 {
            let node = r.node;
            if let Some(p) = self.procs.get_mut(&id) {
                p.refs.remove(&h);
            }
            self.drop_hold(node);
        }
    }

    /// Il blocco di comandi di un thread: torna quanti byte ha consumato, anche se poi si ferma per un errore.
    pub fn write(&mut self, m: &mut dyn Peers, id: u32, tid: i32, cmds: &[u8]) -> (usize, Result<(), i64>) {
        let mut at = 0;
        while at + 4 <= cmds.len() {
            let c = num(cmds, at, 4) as u32;
            let len = (c >> 16 & 0x3FFF) as usize;
            let Some(a) = cmds.get(at + 4..at + 4 + len) else { return (at, Err(crate::EINVAL)) };
            let word = num(a, 0, 4) as u32;
            match c {
                BC_TRANSACTION | BC_REPLY | BC_TRANSACTION_SG | BC_REPLY_SG => {
                    if let Err(e) = self.send(m, id, tid, a, matches!(c, BC_REPLY | BC_REPLY_SG)) {
                        return (at, Err(e));
                    }
                }
                BC_FREE_BUFFER => self.free(id, num(a, 0, 8)),
                BC_INCREFS => self.count(id, word, false, true),
                BC_ACQUIRE => self.count(id, word, true, true),
                BC_RELEASE => self.count(id, word, true, false),
                BC_DECREFS => self.count(id, word, false, false),
                BC_INCREFS_DONE | BC_ACQUIRE_DONE => {}
                BC_ENTER_LOOPER | BC_REGISTER_LOOPER | BC_EXIT_LOOPER => {
                    if let Some(p) = self.procs.get_mut(&id) {
                        if c == BC_REGISTER_LOOPER {
                            (p.asked, p.spawned) = (false, p.spawned + 1);
                        }
                        p.thread(tid).looper = c != BC_EXIT_LOOPER;
                    }
                }
                BC_REQUEST_DEATH | BC_CLEAR_DEATH => self.death(id, tid, word, num(a, 4, 8), c == BC_REQUEST_DEATH),
                BC_DEAD_DONE => {}
                _ => return (at, Err(crate::EINVAL)),
            }
            at += 4 + len;
        }
        (at, Ok(()))
    }

    fn death(&mut self, id: u32, tid: i32, h: u32, cookie: u64, on: bool) {
        let Some(p) = self.procs.get_mut(&id) else { return };
        let Some(r) = p.refs.get_mut(&h) else { return };
        r.death = on.then_some(cookie);
        let dead = !self.nodes.get(&r.node).is_some_and(|n| self.procs.contains_key(&n.owner) || n.owner == id);
        let t = self.procs.get_mut(&id).map(|p| p.thread(tid));
        let Some(t) = t else { return };
        if on && dead {
            t.todo.push_back(Work::new(BR_DEAD_BINDER, &[cookie]));
        } else if !on {
            t.todo.push_back(Work::new(BR_CLEAR_DONE, &[cookie]));
        }
    }

    fn free(&mut self, id: u32, at: u64) {
        let Some(p) = self.procs.get_mut(&id) else { return };
        let Some(b) = at.checked_sub(p.base).and_then(|k| p.bufs.remove(&k)) else { return };
        b.handles.into_iter().for_each(|h| self.count(id, h, true, false));
        let Some(node) = b.node else { return };
        if b.one_way {
            if let Some(n) = self.nodes.get_mut(&node) {
                let next = n.queue.pop_front();
                n.busy = next.is_some();
                let owner = n.owner;
                if let (Some(w), Some(p)) = (next, self.procs.get_mut(&owner)) {
                    p.todo.push_back(w);
                }
            }
        }
        self.drop_hold(node);
    }

    fn fail(&mut self, id: u32, tid: i32, code: u32) {
        self.procs.get_mut(&id).into_iter().for_each(|p| p.thread(tid).todo.push_back(Work::new(code, &[])));
    }

    /// Il thread di `to` che, lungo la catena delle chiamate, aspetta proprio questa: a lui va la chiamata di ritorno.
    fn waiting_in(&self, mut who: Who, to: u32) -> Option<i32> {
        for _ in 0..64 {
            let t = self.procs.get(&who.0)?.threads.get(&who.1)?;
            who = t.stack.iter().rev().find_map(|f| match f {
                Frame::Got(w) => Some(*w),
                Frame::Sent => None,
            })?;
            if who.0 == to {
                return Some(who.1);
            }
        }
        None
    }

    /// Un messaggio o una risposta (`binder_transaction_data`). L'errore è solo di memoria di chi manda, prima di toccare
    /// qualcosa (così la chiamata si può rifare).
    fn send(&mut self, m: &mut dyn Peers, id: u32, tid: i32, a: &[u8], reply: bool) -> Result<(), i64> {
        let (handle, code, flags) = (num(a, 0, 4) as u32, num(a, 16, 4), num(a, 20, 4) as u32);
        let (size, offs) = (num(a, 32, 8), num(a, 40, 8));
        let Some(me) = self.procs.get(&id) else { return Err(crate::EINVAL) };
        let (pid, ctx) = (me.pid, me.ctx);
        // A chi va.
        let (node, to, back) = if reply {
            let got = self.procs.get_mut(&id).and_then(|p| match p.thread(tid).stack.last() {
                Some(Frame::Got(w)) => Some(*w),
                _ => None,
            });
            match got {
                Some(w) if self.procs.contains_key(&w.0) => (None, w.0, Some(w)),
                got => {
                    if let Some(p) = self.procs.get_mut(&id).filter(|_| got.is_some()) {
                        p.thread(tid).stack.pop();
                    }
                    self.fail(id, tid, if got.is_some() { BR_DEAD_REPLY } else { BR_FAILED_REPLY });
                    return Ok(());
                }
            }
        } else {
            let node = if handle == 0 { self.manager[ctx as usize] } else { me.refs.get(&handle).map(|r| r.node) };
            match node.and_then(|n| Some((n, self.nodes.get(&n)?.owner))).filter(|x| self.procs.contains_key(&x.1)) {
                Some((n, o)) => (Some(n), o, None),
                None => {
                    self.fail(id, tid, if node.is_some() || handle == 0 { BR_DEAD_REPLY } else { BR_FAILED_REPLY });
                    return Ok(());
                }
            }
        };
        let one_way = !reply && flags & ONE_WAY != 0;
        // Tutto quello che serve dalla memoria di chi manda, prima di cambiare qualcosa.
        let room = self.procs[&to].size;
        let fits = size <= room && offs <= room && offs % 8 == 0;
        let (mut data, offsets) = if fits { (m.read(pid, num(a, 48, 8), size)?, m.read(pid, num(a, 56, 8), offs)?) } else { (Vec::new(), Vec::new()) };
        let offsets: Vec<usize> = offsets.as_chunks::<8>().0.iter().map(|x| u64::from_le_bytes(*x) as usize).collect();
        // I pezzi fuori dal messaggio (`PTR`), messi in fila dietro.
        let mut extra: Vec<(usize, u64, Vec<u8>)> = Vec::new();
        let mut total = 0;
        let mut ok = fits;
        for (i, &o) in offsets.iter().enumerate() {
            if ok && o.checked_add(40).is_some_and(|e| e <= data.len()) && num(&data, o, 4) as u32 == PTR {
                let len = num(&data, o + 16, 8);
                ok = len <= room && total + len <= room;
                if ok {
                    extra.push((i, total, m.read(pid, num(&data, o + 8, 8), len)?));
                    total += len.next_multiple_of(8);
                }
            }
        }
        let ctx_len = node.and_then(|n| self.nodes.get(&n)).filter(|n| n.flags & WANTS_CTX != 0).map_or(0, |_| CONTEXT.len() as u64);
        let off_at = size.next_multiple_of(8);
        let extra_at = off_at + offs;
        let ctx_at = extra_at + total;
        let spot = if ok { self.procs.get_mut(&to).and_then(|p| p.alloc(ctx_at.checked_add(ctx_len)?)) } else { None };
        let Some(spot) = spot else {
            self.fail(id, tid, BR_FAILED_REPLY);
            return Ok(());
        };
        let (base, to_pid) = (self.procs[&to].base + spot, self.procs[&to].pid);
        // Traduzione degli oggetti.
        let accepts = reply || node.and_then(|n| self.nodes.get(&n)).is_some_and(|n| n.flags & 0x100 != 0 || n.ptr == 0);
        let mut handles = Vec::new();
        let mut end = 0;
        for &o in &offsets {
            let kind = num(&data, o, 4) as u32;
            let len = match kind {
                PTR => 40,
                FDA => 32,
                _ => 24,
            };
            if o < end || o % 4 != 0 || !o.checked_add(len).is_some_and(|e| e <= data.len()) {
                ok = false;
                break;
            }
            end = o + len;
            let val = num(&data, o + 8, 8);
            match kind {
                BINDER | WEAK_BINDER => {
                    let n = self.node(id, val, num(&data, o + 16, 8), num(&data, o + 4, 4) as u32);
                    if to != id {
                        let h = self.give(to, n, tid);
                        handles.push(h);
                        set(&mut data, o, if kind == BINDER { HANDLE } else { WEAK_HANDLE } as u64, 4);
                        set(&mut data, o + 8, h as u64, 8);
                        set(&mut data, o + 16, 0, 8);
                    }
                }
                HANDLE | WEAK_HANDLE => {
                    let Some(n) = self.procs[&id].refs.get(&(val as u32)).map(|r| r.node) else {
                        ok = false;
                        break;
                    };
                    let Some((owner, ptr, cookie)) = self.nodes.get(&n).map(|n| (n.owner, n.ptr, n.cookie)) else {
                        ok = false;
                        break;
                    };
                    if owner == to {
                        set(&mut data, o, if kind == HANDLE { BINDER } else { WEAK_BINDER } as u64, 4);
                        set(&mut data, o + 8, ptr, 8);
                        set(&mut data, o + 16, cookie, 8);
                    } else {
                        let h = self.give(to, n, tid);
                        handles.push(h);
                        set(&mut data, o + 8, h as u64, 8);
                    }
                }
                FD => match m.dup(pid, val as u32, to_pid) {
                    Ok(fd) if accepts || flags & ACCEPT_FDS != 0 => set(&mut data, o + 8, fd as u64, 8),
                    _ => ok = false,
                },
                PTR | FDA => {}
                _ => ok = false,
            }
        }
        // I pezzi: l'indirizzo nuovo va nel messaggio e, se hanno un padre, dentro il suo pezzo.
        for k in 0..extra.len() {
            let (i, at, o) = (extra[k].0, extra[k].1, offsets[extra[k].0]);
            let new = base + extra_at + at;
            if !ok {
                break;
            }
            set(&mut data, o + 8, new, 8);
            if num(&data, o + 4, 4) & 1 != 0 {
                let (parent, off) = (num(&data, o + 24, 8) as usize, num(&data, o + 32, 8) as usize);
                match extra[..k].iter().position(|x| x.0 == parent && parent < i) {
                    Some(p) if off.checked_add(8).is_some_and(|e| e <= extra[p].2.len()) => set(&mut extra[p].2, off, new, 8),
                    _ => ok = false,
                }
            }
        }
        // Gruppi di descrittori dentro un pezzo (`FDA`).
        for &o in &offsets {
            if !ok || num(&data, o, 4) as u32 != FDA {
                continue;
            }
            let (n, parent, off) = (num(&data, o + 8, 8) as usize, num(&data, o + 16, 8) as usize, num(&data, o + 24, 8) as usize);
            let buf = extra.iter_mut().find(|x| x.0 == parent).map(|x| &mut x.2);
            match buf.filter(|b| n <= b.len() / 4 && off.checked_add(n * 4).is_some_and(|e| e <= b.len())) {
                Some(b) => {
                    for at in (off..off + n * 4).step_by(4) {
                        match m.dup(pid, num(b, at, 4) as u32, to_pid) {
                            Ok(fd) => set(b, at, fd as u64, 4),
                            Err(_) => ok = false,
                        }
                    }
                }
                None => ok = false,
            }
        }
        let off_bytes: Vec<u8> = offsets.iter().flat_map(|&o| (o as u64).to_le_bytes()).collect();
        let ok = ok
            && m.put(to_pid, base, &data).is_ok()
            && m.put(to_pid, base + off_at, &off_bytes).is_ok()
            && extra.iter().all(|x| m.put(to_pid, base + extra_at + x.1, &x.2).is_ok())
            && (ctx_len == 0 || m.put(to_pid, base + ctx_at, CONTEXT).is_ok());
        if let Some(n) = node {
            self.hold(n, 0);
        }
        if let Some(b) = self.procs.get_mut(&to).and_then(|p| p.bufs.get_mut(&spot)) {
            (b.handles, b.node, b.one_way) = (handles, node, one_way);
        }
        if !ok {
            let b = self.procs[&to].base + spot;
            // Non è partito: niente fila da far avanzare.
            self.procs.get_mut(&to).and_then(|p| p.bufs.get_mut(&spot)).into_iter().for_each(|b| b.one_way = false);
            self.free(to, b);
            self.fail(id, tid, BR_FAILED_REPLY);
            return Ok(());
        }
        let (ptr, cookie) = node.and_then(|n| self.nodes.get(&n)).map_or((0, 0), |n| (n.ptr, n.cookie));
        let mut out = br(if reply { BR_REPLY } else if ctx_len > 0 { BR_TRANSACTION_SEC_CTX } else { BR_TRANSACTION }, &[ptr, cookie]);
        out.extend((code as u32).to_le_bytes());
        out.extend(flags.to_le_bytes());
        out.extend(if one_way { 0 } else { pid }.to_le_bytes());
        out.extend(m.uid(pid).to_le_bytes());
        [size, offs, base, base + off_at].into_iter().for_each(|w| out.extend(w.to_le_bytes()));
        if ctx_len > 0 {
            out.extend((base + ctx_at).to_le_bytes());
        }
        let work = Work { out, from: (!reply && !one_way).then_some((id, tid)), last: true };
        // Chi manda sa che è partito.
        let inner = if reply || one_way { None } else { self.waiting_in((id, tid), to) };
        if let Some(t) = self.procs.get_mut(&id).map(|p| p.thread(tid)) {
            if reply {
                t.stack.pop();
            }
            t.todo.push_back(Work::new(BR_COMPLETE, &[]));
            if !reply && !one_way {
                t.stack.push(Frame::Sent);
            }
        }
        if let Some(w) = back {
            if let Some(t) = self.procs.get_mut(&w.0).map(|p| p.thread(w.1)) {
                t.stack.pop();
                t.todo.push_back(work);
            }
        } else if one_way && node.and_then(|n| self.nodes.get_mut(&n)).is_some_and(|n| core::mem::replace(&mut n.busy, true)) {
            if let Some(n) = node.and_then(|n| self.nodes.get_mut(&n)) {
                n.queue.push_back(work);
            }
            return Ok(());
        } else if let Some(p) = self.procs.get_mut(&to) {
            match inner {
                Some(t) => p.thread(t).todo.push_back(work),
                None => p.todo.push_back(work),
            }
        }
        Ok(())
    }

    /// I comandi di ritorno per il thread, al massimo `max` byte. `None`: niente per ora.
    pub fn read(&mut self, id: u32, tid: i32, max: usize) -> Option<Vec<u8>> {
        let p = self.procs.get_mut(&id)?;
        let t = p.threads.entry(tid).or_default();
        let shared = t.looper && t.stack.is_empty() && t.todo.is_empty();
        if t.todo.is_empty() && !(shared && !p.todo.is_empty()) {
            t.idle = shared;
            return None;
        }
        t.idle = false;
        let mut out = br(BR_NOOP, &[]);
        loop {
            let t = p.threads.get_mut(&tid)?;
            let q = if t.todo.is_empty() && shared { &mut p.todo } else { &mut t.todo };
            if q.front().is_none_or(|w| out.len() + w.out.len() > max) {
                break;
            }
            let w = q.pop_front()?;
            t.stack.extend(w.from.map(Frame::Got));
            // Una risposta (o il suo fallimento) chiude la chiamata che aspettava.
            let code = num(&w.out, 0, 4) as u32;
            if matches!(code, BR_DEAD_REPLY | BR_FAILED_REPLY) && matches!(t.stack.last(), Some(Frame::Sent)) {
                t.stack.pop();
            }
            out.extend(w.out);
            if w.last || matches!(code, BR_DEAD_REPLY | BR_FAILED_REPLY) {
                break;
            }
        }
        // Nessun altro è pronto a prendere il prossimo: se ne chiede uno.
        if shared && !p.asked && p.spawned < p.max && !p.threads.values().any(|t| t.idle) {
            p.asked = true;
            out[..4].copy_from_slice(&BR_SPAWN_LOOPER.to_le_bytes());
        }
        (out.len() > 4).then_some(out)
    }

    /// `BINDER_THREAD_EXIT`, o il thread è morto: chi aspettava una sua risposta lo viene a sapere.
    pub fn exit(&mut self, id: u32, tid: i32) {
        let Some(t) = self.procs.get_mut(&id).and_then(|p| p.threads.remove(&tid)) else { return };
        let owed = t.stack.iter().filter_map(|f| if let Frame::Got(w) = f { Some(*w) } else { None });
        let unread = t.todo.iter().filter_map(|w| w.from);
        for w in owed.chain(unread).collect::<Vec<_>>() {
            self.fail(w.0, w.1, BR_DEAD_REPLY);
        }
    }

    /// I processi che hanno chiuso il centralino (o sono finiti).
    pub fn sweep(&mut self) -> bool {
        let dead: Vec<u32> = self.procs.iter().filter(|p| p.1.alive.strong_count() == 0).map(|p| *p.0).collect();
        for &id in &dead {
            let tids: Vec<i32> = self.procs.get(&id).map_or_else(Vec::new, |p| p.threads.keys().copied().collect());
            tids.into_iter().for_each(|t| self.exit(id, t));
            let Some(mut p) = self.procs.remove(&id) else { continue };
            let mut queued: Vec<Who> = p.todo.iter().filter_map(|w| w.from).collect();
            let mine: Vec<u64> = self.nodes.iter().filter(|n| n.1.owner == id).map(|n| *n.0).collect();
            for &n in &mine {
                queued.extend(self.nodes.get(&n).into_iter().flat_map(|n| n.queue.iter().filter_map(|w| w.from)));
                self.manager.iter_mut().filter(|m| **m == Some(n)).for_each(|m| *m = None);
                for q in self.procs.values_mut() {
                    q.todo.extend(q.refs.values().filter(|r| r.node == n).filter_map(|r| r.death).map(|c| Work::new(BR_DEAD_BINDER, &[c])));
                }
            }
            queued.into_iter().for_each(|w| self.fail(w.0, w.1, BR_DEAD_REPLY));
            core::mem::take(&mut p.refs).into_values().for_each(|r| self.drop_hold(r.node));
        }
        !dead.is_empty()
    }
}

#[cfg(test)]
#[path = "binder_prove.rs"]
mod prove;
