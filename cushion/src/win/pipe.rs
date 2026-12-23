//! I canali con un nome (`\\.\pipe\…`), solo fra i programmi della stessa app, e chi vuole le risposte in una coda
//! (`CreateIoCompletionPort`). Un canale ha due capi, come una `socketpair`: uno di chi lo fa, l'altro del primo che lo apre.
use super::*;
use alloc::rc::Weak;

/// Bit di `Open::flags`: aperto per non aspettare (`FILE_FLAG_OVERLAPPED`).
pub(crate) const LATE: u64 = 0x4000_0000;
/// Capi in tutto: un programma non può riempire la memoria del sistema.
const LINKS: usize = 1024;

type Queue = Rc<RefCell<VecDeque<[u64; 3]>>>;
struct Link {
    name: String,
    server: Weak<RefCell<Open>>,
    /// L'altro capo, finché nessuno lo apre.
    client: Option<(End, End)>,
    packet: bool,
}
#[derive(Default)]
pub(crate) struct Pipes {
    links: Vec<Link>,
    /// Di chi sono le risposte: la coda, il suo numero, e se saltarla per quello che riesce subito.
    bound: Vec<(Weak<RefCell<Open>>, Option<(Queue, u64)>, bool)>,
}

/// Il nome di un canale, se `raw` lo è.
pub(crate) fn name(raw: &str) -> Option<String> {
    let n = raw.to_lowercase().replace('/', "\\");
    n.strip_prefix("\\\\.\\pipe\\").or_else(|| n.strip_prefix("\\??\\pipe\\")).filter(|n| !n.is_empty() && n.len() < 256).map(Into::into)
}

impl Session {
    /// Un canale nuovo. `first`: solo se nessuno ha già quel nome.
    pub(crate) fn pipe_make(&mut self, t: usize, name: String, flags: u64, packet: bool, first: bool) -> Result<u64, u64> {
        self.pipes.links.retain(|l| l.server.strong_count() > 0);
        if first && self.pipes.links.iter().any(|l| l.name == name) {
            return Err(5);
        }
        if self.pipes.links.len() >= LINKS {
            return Err(8);
        }
        let [(r, y), client] = crate::sys::socket(self.tasks[t].pid, packet);
        let h = self.add(t, Obj::Pipe(Some(r), Some(y)), flags).map_err(|_| 4u64)?;
        let server = Rc::downgrade(&self.open_of(t, h).map_err(code)?);
        self.pipes.links.push(Link { name, server, client: Some(client), packet });
        Ok(h)
    }

    /// Apre un canale: il primo libero con quel nome.
    pub(crate) fn pipe_join(&mut self, t: usize, name: &str, flags: u64) -> Result<u64, u64> {
        let mut v = self.pipes.links.iter_mut().filter(|l| l.name == name && l.server.strong_count() > 0).peekable();
        v.peek().ok_or(2u64)?;
        let (r, x) = v.find_map(|l| l.client.take()).ok_or(231u64)?;
        self.add(t, Obj::Pipe(Some(r), Some(x)), flags).map_err(|_| 4)
    }

    /// C'è un canale con quel nome (2), e uno libero (0)? Se no 231.
    pub(crate) fn pipe_free(&self, name: &str) -> u64 {
        let v = self.pipes.links.iter().filter(|l| l.name == name && l.server.strong_count() > 0);
        v.map(|l| if l.client.is_some() { 0 } else { 231 }).min().unwrap_or(2)
    }

    /// Qualcuno ha aperto l'altro capo? `None`: non è un canale con un nome, dalla parte di chi l'ha fatto.
    pub(crate) fn pipe_up(&self, open: &Rc<RefCell<Open>>) -> Option<bool> {
        self.pipes.links.iter().find(|l| l.server.as_ptr() == Rc::as_ptr(open)).map(|l| l.client.is_none())
    }

    /// Manda via chi l'aveva aperto: il canale aspetta un altro.
    pub(crate) fn pipe_drop(&mut self, open: &Rc<RefCell<Open>>, pid: i32) -> bool {
        let Some(l) = self.pipes.links.iter_mut().find(|l| l.server.as_ptr() == Rc::as_ptr(open)) else { return false };
        let [(r, y), client] = crate::sys::socket(pid, l.packet);
        (open.borrow_mut().obj, l.client) = (Obj::Pipe(Some(r), Some(y)), Some(client));
        true
    }

    /// Le risposte di `open` vanno in `port`; o, senza, quelle che riescono subito non ci vanno.
    pub(crate) fn bind(&mut self, open: &Rc<RefCell<Open>>, port: Option<(Queue, u64)>, skip: bool) {
        let v = &mut self.pipes.bound;
        v.retain(|b| b.0.strong_count() > 0);
        match v.iter_mut().find(|b| b.0.as_ptr() == Rc::as_ptr(open)) {
            Some(b) => (b.1, b.2) = (port.or(b.1.take()), b.2 || skip),
            None => v.push((Rc::downgrade(open), port, skip)),
        }
    }

    /// Un'operazione di `open` è finita (`now`: subito): lo dice nella sua coda.
    pub(crate) fn done(&self, open: &Rc<RefCell<Open>>, n: u64, over: u64, now: bool) {
        let b = self.pipes.bound.iter().find(|b| b.0.as_ptr() == Rc::as_ptr(open));
        if let Some((_, Some((q, key)), skip)) = b {
            if !(now && *skip) && q.borrow().len() < 4096 {
                q.borrow_mut().push_back([*key, over, n]);
            }
        }
    }
}
