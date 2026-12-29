//! Socket Unix con un nome (un file, o un nome astratto) e descrittori che passano da un processo all'altro
//! (`SCM_RIGHTS`). Collegati, sono come una `socketpair`: due pipe. Un nome vale dentro la sessione.
//! Chi si collega a `wayland::PATH` o a `dbus::PATH` parla con noi. Chi manda si riconosce dal
//! numero (`SCM_CREDENTIALS`, `SO_PEERCRED`). Non ci sono: messaggi a un nome senza collegarsi.
use super::sys::{le, pack, socket, UID};
use super::*;

const EADDRINUSE: i64 = 98;
const ECONNREFUSED: i64 = 111;
const EISCONN: i64 = 106;
/// Descrittori che aspettano in un socket.
const FLYING: usize = 256;

/// Un socket non ancora collegato: il nome che ha preso, e chi l'ha chiamato se ascolta.
#[derive(Default)]
pub(crate) struct Name {
    calls: Option<VecDeque<(End, End)>>,
    /// Messaggi interi (`SOCK_SEQPACKET`), non una fila di byte.
    packet: bool,
    pass: bool,
    /// Ascolta su una porta di rete, che da fuori non si vede (`net.rs`): se è IPv6, e quale.
    port: Option<(bool, u16)>,
    /// Il nome dato con `bind`, per `getsockname`.
    path: Vec<u8>,
}

impl Name {
    pub(crate) fn ready(&self) -> u64 {
        self.calls.as_ref().map_or(4 | 16, |c| !c.is_empty() as u64)
    }
    pub(crate) fn port(&self) -> Option<(bool, u16)> {
        self.port
    }
    pub(crate) fn pass(&mut self, on: bool) {
        self.pass = on;
    }
}

impl Session {
    /// Apre il file `id`, se è una pipe con un nome (`mkfifo`). Non aspetta mai: chi legge aspetta poi, a leggere, che qualcuno
    /// scriva. Se la sessione finisce resta un file vuoto.
    pub(crate) fn fifo(&mut self, id: u64, flags: u64) -> Result<Option<Obj>, i64> {
        let Some(pipe) = self.fifos.get(&id) else { return Ok(None) };
        let p = &mut *pipe.borrow_mut();
        let [r, x] = &mut p.held;
        let read = flags & 3 != 1;
        if !read && flags & 0x800 != 0 && (r.is_some() || p.readers.strong_count() == 0) {
            return Err(ENXIO);
        }
        let empty = p.buf.is_empty();
        let end = |side: &mut alloc::rc::Weak<()>, held: &mut Option<Rc<()>>, want: bool| {
            let k = held.take().or_else(|| side.upgrade());
            if k.is_none() && !want && !empty {
                return None;
            }
            let k = k.unwrap_or_default();
            *side = Rc::downgrade(&k);
            if want {
                return Some(End(pipe.clone(), k));
            }
            // Un capo che ha già il suo programma non lo teniamo noi.
            if Rc::strong_count(&k) == 1 {
                *held = Some(k);
            }
            None
        };
        let r = end(&mut p.readers, r, read);
        Ok(Some(Obj::Pipe(r, end(&mut p.writers, x, flags & 3 != 0))))
    }

    /// Un socket già in ascolto su `path`, messo al descrittore `fd` del primo processo: i figli lo ereditano. Come fa `init`
    /// di Android per i suoi servizi, che lo trovano in `ANDROID_SOCKET_<nome>`.
    pub fn listen_at(&mut self, w: &mut World, path: &str, fd: u64) -> Result<(), i64> {
        let (dir, f) = path.rsplit_once('/').ok_or(EINVAL)?;
        let root = w.files.root();
        let d = dir.split('/').filter(|p| !p.is_empty()).try_fold(root, |d, p| match w.files.child(d, p) {
            Some(i) => Ok(i),
            None => w.files.create(d, p, What::Dir),
        })?;
        let id = match w.files.child(d, f) {
            Some(i) => i,
            None => w.files.create(d, f, What::File)?,
        };
        let n = Rc::new(RefCell::new(Name { calls: Some(VecDeque::new()), path: [path.as_bytes(), &[0]].concat(), ..Default::default() }));
        self.names.push((format!("{id}"), Rc::downgrade(&n)));
        let open = Rc::new(RefCell::new(Open { obj: Obj::Unix(n), pos: 0, flags: 2, list: Vec::new(), tries: 0 }));
        let fds = &mut self.p(0)?.fds;
        fds.resize_with(fds.len().max(fd as usize + 1), || None);
        fds[fd as usize] = Some(Fd { open, cloexec: false });
        Ok(())
    }

    fn name(&mut self, t: usize, fd: u64) -> Result<Rc<RefCell<Name>>, i64> {
        match &self.open_of(t, fd)?.borrow().obj {
            Obj::Unix(n) => Ok(n.clone()),
            Obj::Pipe(Some(_), Some(_)) => Err(EISCONN),
            _ => Err(EINVAL),
        }
    }

    /// Il nome in `sockaddr_un`, senza lo zero in fondo; quelli astratti cominciano con uno zero.
    fn sun(&mut self, t: usize, a: u64, n: u64) -> Result<String, i64> {
        let b = self.m(t)?.get(a, n.min(110))?;
        if b.len() < 3 || le(&b, 0, 2) != 1 {
            return Err(EINVAL);
        }
        let b = &b[2..];
        let end = if b[0] == 0 { b.len() } else { b.iter().position(|&c| c == 0).unwrap_or(b.len()) };
        String::from_utf8(b[..end].to_vec()).map_err(|_| EINVAL)
    }

    /// Il file `id` è un socket.
    pub(crate) fn is_name(&self, id: u64) -> bool {
        self.names.iter().any(|n| n.0 == format!("{id}"))
    }

    /// Una porta su cui l'app ascolta, solo per sé.
    pub(crate) fn port(&self, port: u16) -> Option<Rc<RefCell<Name>>> {
        let key = format!("tcp {port}");
        self.names.iter().find(|n| n.0 == key).and_then(|n| n.1.upgrade())
    }

    pub(crate) fn listen_port(&mut self, v6: bool, port: u16) -> Obj {
        let n = Rc::new(RefCell::new(Name { port: Some((v6, port)), calls: Some(VecDeque::new()), ..Default::default() }));
        self.names.retain(|n| n.1.strong_count() > 0);
        self.names.push((format!("tcp {port}"), Rc::downgrade(&n)));
        Obj::Unix(n)
    }

    pub(crate) fn call_port(&mut self, pid: i32, v6: bool, from: u16, port: u16) -> Result<Obj, i64> {
        let n = self.port(port).ok_or(ECONNREFUSED)?;
        let [(r, y), (s, x)] = socket(pid, false);
        r.0.borrow_mut().ports = Some((v6, from, port));
        s.0.borrow_mut().ports = Some((n.borrow().port.is_some_and(|p| p.0), port, from));
        n.borrow_mut().calls.as_mut().ok_or(ECONNREFUSED)?.push_back((s, x));
        Ok(Obj::Pipe(Some(r), Some(y)))
    }

    /// L'indirizzo di un socket Unix (nessuno), o quello di rete di uno che parla con la sua stessa app.
    pub(crate) fn addr_of(o: &Obj, other: bool) -> Vec<u8> {
        match o {
            Obj::Pipe(Some(End(p, _)), _) if !other && !p.borrow().name.is_empty() => return [&[1, 0][..], &p.borrow().name].concat(),
            Obj::Pipe(Some(End(p, _)), _) => p.borrow().ports.map(|p| (p.0, if other { p.2 } else { p.1 })),
            Obj::Unix(n) if n.borrow().port.is_none() => return [&[1, 0][..], &n.borrow().path].concat(),
            Obj::Unix(n) => n.borrow().port,
            _ => None,
        }
        .map_or(vec![1, 0], |(v6, port)| net::here(v6, port))
    }

    pub(crate) fn unix(&mut self, w: &mut World, t: usize, nr: u64, a: [u64; 6]) -> Out {
        match nr {
            41 => match a[1] & 0xf {
                k @ (1 | 2 | 5) => self.add(t, Obj::Unix(Rc::new(RefCell::new(Name { packet: k != 1, ..Default::default() }))), a[1] & 0x80800 | 2),
                _ => Err(Halt::E(EAFNOSUPPORT)),
            },
            49 => {
                let (n, s) = (self.name(t, a[0])?, self.sun(t, a[1], a[2])?);
                self.names.retain(|n| n.1.strong_count() > 0);
                n.borrow_mut().path = if s.starts_with('\0') { s.clone().into_bytes() } else { [s.as_bytes(), &[0]].concat() };
                let key = if s.starts_with('\0') {
                    if self.names.iter().any(|n| n.0 == s) {
                        return Err(Halt::E(EADDRINUSE));
                    }
                    s
                } else {
                    let from = self.p(t)?.cwd;
                    let (d, f) = Self::place(w, from, &s)?;
                    if w.files.child(d, &f).is_some() {
                        return Err(Halt::E(EADDRINUSE));
                    }
                    format!("{}", w.files.create(d, &f, What::File)?)
                };
                self.names.push((key, Rc::downgrade(&n)));
                Ok(0)
            }
            50 => {
                let n = self.name(t, a[0])?;
                let first = n.borrow().calls.is_none();
                n.borrow_mut().calls.get_or_insert_with(VecDeque::new);
                if first && self.screen.size.0 > 0 && self.names.iter().any(|x| x.0 == xwm::SOCKET && x.1.ptr_eq(&Rc::downgrade(&n))) {
                    let pid = self.tasks[t].pid;
                    let [(r, y), (s, x)] = socket(pid, false);
                    n.borrow_mut().calls.get_or_insert_with(VecDeque::new).push_back((s, x));
                    self.xwm = xwm::Wm::start(pid, r, y, self.screen.size);
                }
                Ok(0)
            }
            42 => {
                let (me, s) = (self.name(t, a[0])?, self.sun(t, a[1], a[2])?);
                let [(r, y), (s2, x)] = socket(self.tasks[t].pid, me.borrow().packet);
                r.0.borrow_mut().pass = me.borrow().pass;
                if s == wayland::PATH && self.screen.size.0 > 0 {
                    let pid = self.tasks[t].pid;
                    self.way.enter(pid, s2, x);
                } else if s == dbus::PATH && self.screen.size.0 > 0 {
                    self.bus.enter(self.tasks[t].pid, s2, x);
                } else if s == "/dev/socket/logdw" {
                    self.open_of(t, a[0])?.borrow_mut().obj = Obj::Log;
                    return Ok(0);
                } else if s == "/dev/socket/property_service" {
                    self.open_of(t, a[0])?.borrow_mut().obj = Obj::Props(Default::default(), Default::default());
                    return Ok(0);
                } else if s == pulse::PATH {
                    self.pulse.enter(s2, x);
                } else {
                    let key = if s.starts_with('\0') { s } else { format!("{}", self.id(w, t, -100i64 as u64, &s, true)?) };
                    let n = match self.names.iter().find(|n| n.0 == key).and_then(|n| n.1.upgrade()) {
                        Some(n) => n,
                        None if key == xwm::SOCKET && self.wake_x11(w) => return Err(Halt::Wait),
                        None => return Err(Halt::E(ECONNREFUSED)),
                    };
                    s2.0.borrow_mut().pass = n.borrow().pass;
                    s2.0.borrow_mut().name = n.borrow().path.clone();
                    n.borrow_mut().calls.as_mut().ok_or(ECONNREFUSED)?.push_back((s2, x));
                }
                self.open_of(t, a[0])?.borrow_mut().obj = Obj::Pipe(Some(r), Some(y));
                Ok(0)
            }
            _ => {
                let n = self.name(t, a[0])?;
                let c = n.borrow_mut().calls.as_mut().ok_or(EINVAL)?.pop_front();
                let Some((r, x)) = c else { return Err(self.open_of(t, a[0])?.borrow_mut().dry()) };
                let o = Obj::Pipe(Some(r), Some(x));
                let from = Self::addr_of(&o, true);
                let fd = self.add(t, o, if nr == 288 { a[3] & 0x80800 } else { 0 } | 2)?;
                self.addr_out(t, &from, a[1], a[2])?;
                Ok(fd)
            }
        }
    }

    /// I descrittori allegati a un messaggio in partenza (`msg_control` ad `a`, lungo `n`).
    pub(crate) fn attached(&mut self, t: usize, a: u64, n: u64) -> Result<Vec<Rc<RefCell<Open>>>, i64> {
        let m = self.m(t)?;
        // Ogni allegato comincia con quanto è lungo (un `long`) e due numeri che dicono cos'è.
        let l = m.long() as usize;
        let b = if a == 0 { Vec::new() } else { m.get(a, n.min(4096))? };
        let (mut v, mut i) = (Vec::new(), 0);
        while i + l + 8 <= b.len() {
            let n = le(&b, i, l) as usize;
            if n < l + 8 || n > b.len() - i {
                return Err(EINVAL);
            }
            if le(&b, i + l, 8) == 1 << 32 | 1 {
                for fd in b[i + l + 8..i + n].chunks_exact(4) {
                    v.push(self.open_of(t, le(fd, 0, 4))?);
                }
            }
            i += n.next_multiple_of(l);
        }
        Ok(v)
    }

    pub(crate) fn attach(&mut self, t: usize, fd: u64, v: Vec<Rc<RefCell<Open>>>, n: u64) -> Result<(), i64> {
        if let Obj::Pipe(_, Some(End(p, _))) = &self.open_of(t, fd)?.borrow().obj {
            if v.iter().any(|o| matches!(o.borrow().obj, Obj::Pipe(Some(_), Some(_)) | Obj::Unix(_))) {
                self.flying.retain(|f| f.strong_count() > 0 && !f.ptr_eq(&Rc::downgrade(p)));
                self.flying.push(Rc::downgrade(p));
            }
            let mut p = p.borrow_mut();
            if p.fds.len() + v.len() > FLYING {
                return Err(109); // ETOOMANYREFS
            }
            p.attach(n as usize, v);
        }
        Ok(())
    }

    /// Quelli arrivati, dopo chi li manda, scritti in `msg_control`: quanto ne è pieno.
    pub(crate) fn detach(&mut self, t: usize, fd: u64, a: u64, n: u64, cloexec: bool) -> Result<u64, Halt> {
        let (mut b, mut v, l) = (Vec::new(), Vec::new(), self.m(t)?.long());
        let head = l + 8;
        if let Obj::Pipe(Some(End(p, _)), _) = &self.open_of(t, fd)?.borrow().obj {
            let mut p = p.borrow_mut();
            if p.pass && n >= (head + 12).next_multiple_of(l) {
                b = pack(&[(head + 12, l as usize), (1, 4), (2, 4), (p.who as u64, 4), (UID, 4), (UID, 4), (0, l as usize - 4)]);
            }
            let k = p.fds.iter().take_while(|f| f.0[0] < p.got).count().min(n.saturating_sub(head + b.len() as u64) as usize / 4);
            v.extend(p.fds.drain(..if a == 0 { 0 } else { k }).map(|f| f.1));
        }
        if !v.is_empty() {
            b.extend(pack(&[(head + 4 * v.len() as u64, l as usize), (1, 4), (1, 4)]));
        }
        for o in v {
            b.extend((self.put_fd(t, o, cloexec, 0)? as u32).to_le_bytes());
        }
        if a == 0 || b.is_empty() {
            return Ok(0);
        }
        self.m(t)?.write(a, &b)?;
        Ok(b.len() as u64)
    }

    /// Un file senza nome, in memoria (`memfd_create`).
    pub(crate) fn memfd(&mut self, w: &mut World) -> Result<Rc<RefCell<Open>>, i64> {
        let tmp = w.files.child(w.files.root(), "tmp").ok_or(ENOENT)?;
        let id = w.files.create(tmp, &format!(".memfd-{:x}", (w.random)()), What::File)?;
        w.files.remove(id)?;
        self.orphans.push(id);
        Ok(Rc::new(RefCell::new(Open { obj: Obj::File(id), pos: 0, flags: 2, list: Vec::new(), tries: 0 })))
    }
}
