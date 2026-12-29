//! Due o tre processi finti che si parlano.
use super::*;
use alloc::vec;

/// La memoria di ogni processo: 64 KB.
struct Finti(BTreeMap<i32, Vec<u8>>, u32);

impl Peers for Finti {
    fn read(&mut self, pid: i32, at: u64, len: u64) -> Result<Vec<u8>, i64> {
        self.0[&pid].get(at as usize..(at + len) as usize).map(<[u8]>::to_vec).ok_or(crate::EFAULT)
    }
    fn put(&mut self, pid: i32, at: u64, b: &[u8]) -> Result<(), i64> {
        self.0.get_mut(&pid).unwrap()[at as usize..at as usize + b.len()].copy_from_slice(b);
        Ok(())
    }
    fn uid(&mut self, _: i32) -> u32 {
        1000
    }
    fn dup(&mut self, _: i32, fd: u32, _: i32) -> Result<u32, i64> {
        self.1 += 1;
        if fd == 99 { Err(crate::EBADF) } else { Ok(100 + self.1) }
    }
}

const MAP: u64 = 0x8000;

struct Mondo {
    b: Binder,
    m: Finti,
    ids: Vec<Rc<u32>>,
}

impl Mondo {
    /// Il processo 1 è il gestore del contesto; gli altri sono clienti.
    fn new(n: i32) -> Mondo {
        let mut w = Mondo { b: Binder::default(), m: Finti(BTreeMap::new(), 0), ids: Vec::new() };
        for pid in 1..=n {
            w.m.0.insert(pid, vec![0; 0x10000]);
            let id = w.b.open(0, pid);
            assert!(w.b.mapped(*id, pid, MAP, 0x8000));
            w.ids.push(id);
        }
        assert!(w.b.manage(*w.ids[0], 0));
        assert!(!w.b.manage(*w.ids[1], 0));
        w.cmd(1, BC_ENTER_LOOPER, &[]);
        w
    }

    fn id(&self, pid: i32) -> u32 {
        *self.ids[pid as usize - 1]
    }

    fn cmd(&mut self, pid: i32, c: u32, a: &[u8]) {
        let mut v = c.to_le_bytes().to_vec();
        v.extend(a);
        let id = self.id(pid);
        assert_eq!(self.b.write(&mut self.m, id, pid, &v), (v.len(), Ok(())));
    }

    /// Mette dati e oggetti nella memoria di chi manda e spedisce.
    fn send(&mut self, pid: i32, c: u32, handle: u32, flags: u32, data: &[u8], offsets: &[u64]) {
        let mem = self.m.0.get_mut(&pid).unwrap();
        mem[0..data.len()].copy_from_slice(data);
        let o: Vec<u8> = offsets.iter().flat_map(|o| o.to_le_bytes()).collect();
        mem[0x1000..0x1000 + o.len()].copy_from_slice(&o);
        let mut t = [0u8; 64];
        set(&mut t, 0, handle as u64, 4);
        set(&mut t, 16, 7, 4);
        set(&mut t, 20, flags as u64, 4);
        set(&mut t, 32, data.len() as u64, 8);
        set(&mut t, 40, o.len() as u64, 8);
        set(&mut t, 56, 0x1000, 8);
        let mut t = t.to_vec();
        // Le forme `_SG` dicono anche quanto spazio serve ai pezzi.
        t.resize((c >> 16 & 0x3FFF) as usize, 0);
        self.cmd(pid, c, &t);
    }

    /// I codici ricevuti, e per l'ultimo messaggio i suoi dati, gli oggetti e l'indirizzo.
    fn recv(&mut self, pid: i32) -> (Vec<u32>, Vec<u8>, u64) {
        let id = self.id(pid);
        let Some(v) = self.b.read(id, pid, 4096) else { return Default::default() };
        let (mut at, mut codes, mut data, mut buf) = (0, Vec::new(), Vec::new(), 0);
        while at < v.len() {
            let c = num(&v, at, 4) as u32;
            let len = (c >> 16 & 0x3FFF) as usize;
            if matches!(c, BR_TRANSACTION | BR_REPLY) {
                let t = &v[at + 4..at + 4 + len];
                (buf, data) = (num(t, 48, 8), self.m.read(pid, num(t, 48, 8), num(t, 32, 8)).unwrap());
            }
            if c != BR_NOOP {
                codes.push(c);
            }
            at += 4 + len;
        }
        (codes, data, buf)
    }
}

fn object(kind: u32, value: u64, cookie: u64) -> Vec<u8> {
    let mut o = vec![0; 24];
    set(&mut o, 0, kind as u64, 4);
    set(&mut o, 8, value, 8);
    set(&mut o, 16, cookie, 8);
    o
}

#[test]
fn chiamata_e_risposta() {
    let mut w = Mondo::new(2);
    w.send(2, BC_TRANSACTION, 0, 0, b"ciao", &[]);
    assert_eq!(w.recv(2).0, [BR_COMPLETE]);
    let (codes, data, buf) = w.recv(1);
    assert_eq!((codes, &data[..]), (vec![BR_TRANSACTION], &b"ciao"[..]));
    w.cmd(1, BC_FREE_BUFFER, &buf.to_le_bytes());
    w.send(1, BC_REPLY, 0, 0, b"eccomi", &[]);
    assert_eq!(w.recv(1).0, [BR_COMPLETE]);
    let (codes, data, _) = w.recv(2);
    assert_eq!((codes, &data[..]), (vec![BR_REPLY], &b"eccomi"[..]));
    // Una risposta senza domanda.
    w.send(1, BC_REPLY, 0, 0, b"", &[]);
    assert_eq!(w.recv(1).0, [BR_FAILED_REPLY]);
}

#[test]
fn oggetti_maniglie_e_morte() {
    let mut w = Mondo::new(3);
    // Il 2 registra un suo servizio presso il gestore.
    w.send(2, BC_TRANSACTION, 0, 0, &object(BINDER, 0x1234, 0x5678), &[0]);
    let (codes, data, buf) = w.recv(1);
    assert_eq!((codes, num(&data, 0, 4) as u32, num(&data, 8, 8)), (vec![BR_TRANSACTION], HANDLE, 1));
    // Chi lo possiede lo deve tenere vivo.
    assert_eq!(w.recv(2).0, [BR_INCREFS, BR_ACQUIRE, BR_COMPLETE]);
    w.cmd(1, BC_ACQUIRE, &1u32.to_le_bytes());
    w.cmd(1, BC_FREE_BUFFER, &buf.to_le_bytes());
    w.send(1, BC_REPLY, 0, 0, b"", &[]);
    w.recv(1);
    w.recv(2);
    // Il gestore lo passa al 3, che lo chiama.
    w.send(3, BC_TRANSACTION, 0, 0, b"chi?", &[]);
    w.recv(3);
    let (_, _, buf) = w.recv(1);
    w.cmd(1, BC_FREE_BUFFER, &buf.to_le_bytes());
    w.send(1, BC_REPLY, 0, 0, &object(HANDLE, 1, 0), &[0]);
    let (_, data, _) = w.recv(3);
    let h = num(&data, 8, 8) as u32;
    assert_eq!((num(&data, 0, 4) as u32, h), (HANDLE, 1));
    w.cmd(3, BC_ACQUIRE, &h.to_le_bytes());
    w.cmd(2, BC_ENTER_LOOPER, &[]);
    w.send(3, BC_TRANSACTION, h, 0, b"a te", &[]);
    let (codes, data, _) = w.recv(2);
    assert_eq!((codes, &data[..]), (vec![BR_TRANSACTION], &b"a te"[..]));
    // Chi torna a casa ritrova il suo puntatore.
    w.send(2, BC_REPLY, 0, 0, b"", &[]);
    w.recv(3);
    w.recv(2);
    w.recv(1);
    let mut death = h.to_le_bytes().to_vec();
    death.extend(77u64.to_le_bytes());
    w.cmd(3, BC_REQUEST_DEATH, &death);
    w.cmd(3, BC_ENTER_LOOPER, &[]);
    w.ids[1] = Rc::new(0);
    assert!(w.b.sweep());
    let v = w.b.read(w.id(3), 3, 4096).unwrap();
    assert_eq!((num(&v, 4, 4) as u32, num(&v, 8, 8)), (BR_DEAD_BINDER, 77));
    w.send(3, BC_TRANSACTION, h, 0, b"", &[]);
    assert_eq!(w.recv(3).0, [BR_DEAD_REPLY]);
}

#[test]
fn richiamata_annidata_e_a_senso_unico() {
    let mut w = Mondo::new(2);
    w.send(2, BC_TRANSACTION, 0, 0, &object(BINDER, 9, 9), &[0]);
    w.recv(2);
    let (_, data, _) = w.recv(1);
    let h = num(&data, 8, 8) as u32;
    // Prima di rispondere, il gestore richiama il 2: va al thread che aspetta, non in coda per tutti.
    w.send(1, BC_TRANSACTION, h, 0, b"e tu?", &[]);
    let (codes, data, _) = w.recv(2);
    assert_eq!((codes, &data[..]), (vec![BR_TRANSACTION], &b"e tu?"[..]));
    w.send(2, BC_REPLY, 0, 0, b"io", &[]);
    w.recv(2);
    assert_eq!(w.recv(1).0, [BR_COMPLETE, BR_REPLY]);
    w.send(1, BC_REPLY, 0, 0, b"fine", &[]);
    assert_eq!(w.recv(2).1, b"fine");
    w.recv(1);
    // A senso unico: il secondo aspetta che il primo sia liberato.
    w.cmd(2, BC_ENTER_LOOPER, &[]);
    w.send(1, BC_TRANSACTION, h, ONE_WAY, b"uno", &[]);
    w.send(1, BC_TRANSACTION, h, ONE_WAY, b"due", &[]);
    let (_, data, buf) = w.recv(2);
    assert_eq!(data, b"uno");
    assert_eq!(w.recv(2).0, []);
    w.cmd(2, BC_FREE_BUFFER, &buf.to_le_bytes());
    assert_eq!(w.recv(2).1, b"due");
}

#[test]
fn pezzi_descrittori_e_richieste_storte() {
    let mut w = Mondo::new(2);
    // Un pezzo fuori dal messaggio, a 0x2000, con dentro un descrittore.
    w.m.0.get_mut(&2).unwrap()[0x2000..0x2004].copy_from_slice(&5u32.to_le_bytes());
    let mut ptr = vec![0; 40];
    set(&mut ptr, 0, PTR as u64, 4);
    set(&mut ptr, 8, 0x2000, 8);
    set(&mut ptr, 16, 4, 8);
    let mut fda = vec![0; 32];
    set(&mut fda, 0, FDA as u64, 4);
    set(&mut fda, 8, 1, 8);
    let data = [ptr, fda].concat();
    w.send(2, BC_TRANSACTION_SG, 0, ACCEPT_FDS, &[&data[..], &[]].concat(), &[0, 40]);
    let (_, data, _) = w.recv(1);
    let at = num(&data, 8, 8);
    assert!(at >= MAP);
    assert_eq!(num(&w.m.read(1, at, 4).unwrap(), 0, 4), 101);
    w.recv(2);
    w.send(1, BC_REPLY, 0, 0, b"", &[]);
    w.recv(1);
    w.recv(2);
    // Oggetti fuori posto, maniglie che non ci sono, descrittori chiusi, messaggi più grandi della zona.
    for (data, offsets) in [(object(HANDLE, 42, 0), vec![0]), (object(BINDER, 1, 1), vec![8]), (object(FD, 99, 0), vec![0]), (vec![0; 24], vec![0]), (vec![0; 0x8100], vec![])] {
        w.send(2, BC_TRANSACTION, 0, 0, &data, &offsets);
        assert_eq!(w.recv(2).0, [BR_FAILED_REPLY]);
    }
    w.send(2, BC_TRANSACTION, 5, 0, b"", &[]);
    assert_eq!(w.recv(2).0, [BR_FAILED_REPLY]);
    assert!(w.b.procs[&w.id(1)].bufs.len() <= 1, "le zone dei messaggi falliti si liberano");
}
