//! D-Bus per le app Linux. Chi si collega a `PATH` parla con gli altri programmi della stessa app, e solo con loro: i nomi,
//! le regole (`AddMatch`) e i servizi che partono quando qualcuno li chiama (`/usr/share/dbus-1/services`). Il sistema ne
//! mette uno suo, che apre e salva i file (`org.freedesktop.portal.FileChooser`): la scelta passa alla persona
//! (`screen::Pick`), e l'app vede solo quel file.
use super::sys::le;
use super::*;
use alloc::vec;
use screen::{Pick, Screen};

pub(crate) const PATH: &str = "/run/user/1000/bus";
const BUS: &str = "org.freedesktop.DBus";
const DESK: &str = "org.freedesktop.portal.Desktop";
const FILES: &str = "org.freedesktop.portal.FileChooser";
/// Dalla 3 si chiedono anche cartelle intere.
const VERSION: u32 = 3;
const LOOK: &str = "org.freedesktop.portal.Settings";
/// Un messaggio più lungo non è per noi.
const MESSAGE: usize = 4 << 20;
/// Quello che un programma può lasciar aspettare senza leggerlo.
const QUEUE: usize = 16 << 20;

#[derive(Default)]
pub(crate) struct Bus {
    clients: Vec<Client>,
    last: u32,
    serial: u32,
    /// Chi ha un nome, e chi lo aspetta dopo di lui.
    names: BTreeMap<String, Vec<String>>,
    /// I servizi che si possono far partire: nome e comando.
    services: Option<Vec<(String, String)>>,
    /// Messaggi per un servizio che sta partendo: il suo nome, il suo processo (0: da far partire).
    held: Vec<(String, i32, Msg)>,
}

/// Un messaggio intero. I campi di testo stanno al loro numero: 1 percorso, 2 interfaccia, 3 metodo, 4 errore, 6 a chi, 7 da
/// chi, 8 tipi.
#[derive(Clone, Default)]
struct Msg {
    kind: u8,
    flags: u8,
    serial: u32,
    reply: u32,
    f: [String; 9],
    body: Vec<u8>,
    fds: Vec<Rc<RefCell<Open>>>,
}

struct Client {
    pid: i32,
    me: String,
    read: End,
    write: End,
    buf: Vec<u8>,
    fds: VecDeque<Rc<RefCell<Open>>>,
    rules: Vec<Vec<(String, String)>>,
    serial: u32,
    dead: bool,
    /// Finita la presentazione, a righe di testo, si parla a messaggi.
    up: bool,
    /// Il file che ha chiesto: a chi rispondere, per quale finestra, i tipi come li ha scritti lui.
    asked: Option<(String, u32, Vec<V>)>,
}

/// Un valore: numero, testo (anche i nomi di file, che arrivano a byte), elenco. Un `variant` è quello che ha dentro.
#[derive(Clone)]
enum V {
    N(u64),
    S(String),
    L(Vec<V>),
}

static NONE: V = V::N(0);

impl V {
    fn s(&self) -> &str {
        if let V::S(s) = self { s } else { "" }
    }
    fn n(&self) -> u64 {
        if let V::N(n) = self { *n } else { 0 }
    }
    fn l(&self) -> &[V] {
        if let V::L(l) = self { l } else { &[] }
    }
    fn at(&self, i: usize) -> &V {
        self.l().get(i).unwrap_or(&NONE)
    }
    /// La voce `k` di un dizionario.
    fn get(&self, k: &str) -> &V {
        self.l().iter().find(|e| e.at(0).s() == k).map_or(&NONE, |e| e.at(1))
    }
}

fn align(t: u8) -> usize {
    match t {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

/// Quello che resta di `sig` dopo il primo tipo.
fn after(mut sig: &[u8]) -> Option<&[u8]> {
    let mut deep = 0;
    loop {
        let (&c, b) = sig.split_first()?;
        sig = b;
        match c {
            b'(' | b'{' => deep += 1,
            b')' | b'}' => deep -= 1,
            b'a' => continue,
            _ => {}
        }
        if deep <= 0 {
            return Some(sig);
        }
    }
}

struct In<'a>(&'a [u8], usize);

impl In<'_> {
    fn n(&mut self, n: usize) -> Option<u64> {
        let at = self.1.next_multiple_of(n);
        self.1 = at + n;
        (self.1 <= self.0.len()).then(|| le(self.0, at, n))
    }
    fn text(&mut self, n: usize) -> Option<V> {
        let b = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(V::S(String::from_utf8_lossy(b).trim_end_matches('\0').into()))
    }
    /// Il valore del primo tipo di `sig`, che va avanti.
    fn v(&mut self, sig: &mut &[u8], deep: u8) -> Option<V> {
        let (&c, b) = sig.split_first().filter(|_| deep < 16)?;
        *sig = b;
        Some(match c {
            b's' | b'o' => {
                let n = self.n(4)? as usize;
                self.text(n.checked_add(1)?)?
            }
            b'g' => {
                let n = self.n(1)? as usize;
                self.text(n + 1)?
            }
            b'v' => {
                let s = self.v(&mut &b"g"[..], deep)?;
                self.v(&mut s.s().as_bytes(), deep + 1)?
            }
            b'(' | b'{' => {
                self.1 = self.1.next_multiple_of(8);
                let mut v = Vec::new();
                while !matches!(sig.first()?, b')' | b'}') {
                    v.push(self.v(sig, deep + 1)?);
                }
                *sig = &sig[1..];
                V::L(v)
            }
            b'a' => {
                let n = self.n(4)? as usize;
                let one = *sig;
                *sig = after(sig)?;
                if one[0] == b'y' {
                    return self.text(n);
                }
                self.1 = self.1.next_multiple_of(align(one[0]));
                let (end, mut v) = (self.1.checked_add(n)?, Vec::new());
                while self.1 < end {
                    let at = self.1;
                    v.push(self.v(&mut { one }, deep + 1)?);
                    if self.1 == at {
                        return None;
                    }
                }
                V::L(v)
            }
            b'y' | b'n' | b'q' | b'b' | b'i' | b'u' | b'h' | b'x' | b't' | b'd' => V::N(self.n(align(c))?),
            _ => return None,
        })
    }
    fn all(&mut self, mut sig: &[u8]) -> Option<Vec<V>> {
        let mut v = Vec::new();
        while !sig.is_empty() {
            v.push(self.v(&mut sig, 0)?);
        }
        Some(v)
    }
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn pad(mut self, n: usize) -> Out {
        self.0.resize(self.0.len().next_multiple_of(n), 0);
        self
    }
    fn u(self, v: u32) -> Out {
        let mut o = self.pad(4);
        o.0.extend(v.to_le_bytes());
        o
    }
    fn s(self, s: &str) -> Out {
        let mut o = self.u(s.len() as u32);
        o.0.extend(s.as_bytes());
        o.0.push(0);
        o
    }
    fn g(mut self, s: &str) -> Out {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
        self
    }
    /// Un elenco di cose allineate a `n`.
    fn a(self, n: usize, f: impl FnOnce(Out) -> Out) -> Out {
        let o = self.u(0);
        let at = o.0.len();
        let o = o.pad(n);
        let from = o.0.len();
        let mut o = f(o);
        let len = (o.0.len() - from) as u32;
        o.0[at - 4..at].copy_from_slice(&len.to_le_bytes());
        o
    }
}

/// L'indirizzo `file://` di un percorso.
fn uri(p: &str) -> String {
    p.bytes().fold("file://".into(), |mut s: String, b| {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
        s
    })
}

/// La finale di un modello, com'è scritta in un `Pick`: «*.[pP][nN][gG]» è «.png».
fn end(p: &str) -> Option<String> {
    let mut o = String::new();
    let mut c = p.strip_prefix('*').filter(|p| p.starts_with('.'))?.chars();
    while let Some(x) = c.next() {
        o.push(match x {
            '[' => {
                let x = c.next()?;
                c.find(|&c| c == ']')?;
                x
            }
            '*' | '?' => return None,
            x => x,
        });
    }
    Some(o.to_lowercase())
}

/// Che cosa si chiede alla persona: `title`, e le opzioni del portale.
fn pick(save: bool, title: &str, o: &V) -> Pick {
    let file = o.get("current_file").s();
    let (dir, name) = file.rsplit_once('/').unwrap_or((o.get("current_folder").s(), o.get("current_name").s()));
    let kinds = o.get("filters").l();
    let now = o.get("current_filter").at(0).s();
    Pick {
        save,
        many: o.get("multiple").n() != 0,
        folder: o.get("directory").n() != 0,
        any: false,
        title: Screen::title(title),
        dir: dir.into(),
        name: Screen::title(name),
        ext: String::new(),
        kind: kinds.iter().position(|k| k.at(0).s() == now).unwrap_or(0),
        // Di un tipo detto col suo nome (`image/png`) la finale non si sa: valgono tutti i file.
        kinds: kinds.iter().map(|k| (Screen::title(k.at(0).s()), k.at(1).l().iter().map(|p| end(p.at(1).s()).filter(|_| p.at(0).n() == 0)).collect::<Option<_>>().unwrap_or_default())).collect(),
    }
}

/// Una risposta: i tipi e i valori, o il nome dell'errore.
type Answer = Result<(&'static str, Out), &'static str>;

impl Msg {
    fn new(kind: u8, fields: &[(u8, &str)], reply: u32, sig: &str, body: Out) -> Msg {
        let mut m = Msg { kind, flags: 1, reply, body: body.0, ..Default::default() };
        fields.iter().chain(&[(8, sig)]).for_each(|f| m.f[f.0 as usize] = f.1.into());
        m
    }

    fn bytes(&self) -> Vec<u8> {
        fn field(o: Out, n: u8) -> Out {
            let mut o = o.pad(8);
            o.0.push(n);
            o
        }
        let mut o = Out(vec![b'l', self.kind, self.flags, 1]).u(self.body.len() as u32).u(self.serial.max(1)).a(8, |o| {
            let o = [1, 2, 3, 4, 6, 7].iter().filter(|&&n| !self.f[n].is_empty()).fold(o, |o, &n| field(o, n as u8).g(if n == 1 { "o" } else { "s" }).s(&self.f[n]));
            let o = field(o, 8).g("g").g(&self.f[8]);
            let o = if self.reply == 0 { o } else { field(o, 5).g("u").u(self.reply) };
            if self.fds.is_empty() { o } else { field(o, 9).g("u").u(self.fds.len() as u32) }
        }).pad(8);
        o.0.extend(&self.body);
        o.0
    }

    fn args(&self) -> Option<Vec<V>> {
        In(&self.body, 0).all(self.f[8].as_bytes())
    }
}

/// `type='signal',member='Changed'`: le condizioni, a coppie.
fn rule(mut s: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    while let Some((k, x)) = s.split_once("='") {
        let (x, rest) = x.split_once('\'').unwrap_or((x, ""));
        v.push((k.trim_matches([',', ' ']).into(), x.into()));
        s = rest;
    }
    v
}

impl Bus {
    pub(crate) fn enter(&mut self, pid: i32, read: End, write: End) {
        self.last += 1;
        self.clients.push(Client { pid, me: format!(":1.{}", self.last), read, write, buf: Vec::new(), fds: VecDeque::new(), rules: Vec::new(), serial: 0, dead: false, up: false, asked: None });
    }
    /// La persona ha risposto alla finestra `win`: i primi `n` di `files`, o nessuno.
    pub(crate) fn picked(&mut self, win: u32, n: u16, kind: u16, files: &[String]) {
        for c in &mut self.clients {
            if let Some((to, _, kinds)) = c.asked.take_if(|a| a.1 == win) {
                let body = Out::default().u((n == 0) as u32).a(8, |o| {
                    let o = o.pad(8).s("uris").g("as").a(4, |o| files.iter().take(n as usize).fold(o, |o, f| o.s(&uri(f))));
                    let Some([V::S(name), V::L(ends)]) = kinds.get(kind as usize).map(V::l) else { return o };
                    o.pad(8).s("current_filter").g("(sa(us))").pad(8).s(name).a(8, |o| ends.iter().fold(o, |o, e| o.pad(8).u(e.at(0).n() as u32).s(e.at(1).s())))
                });
                c.send(Msg::new(4, &[(1, &to), (2, "org.freedesktop.portal.Request"), (3, "Response"), (7, ":1.0")], 0, "ua{sv}", body));
            }
        }
    }

    /// Chi risponde a un nome.
    fn owner(&self, n: &str) -> Option<&str> {
        match n {
            BUS => Some(BUS),
            DESK | ":1.0" => Some(":1.0"),
            _ if n.starts_with(':') => self.clients.iter().find(|c| c.me == n).map(|c| &c.me[..]),
            _ => self.names.get(n)?.first().map(|s| &s[..]),
        }
    }

    fn to(&mut self, n: &str) -> Option<&mut Client> {
        let me: String = self.owner(n)?.into();
        self.clients.iter_mut().find(|c| c.me == me)
    }

    fn hit(&self, r: &[(String, String)], m: &Msg, args: &[V]) -> bool {
        r.iter().all(|(k, v)| {
            let under = |a: &str, c: char| a == v || a.strip_prefix(&v[..]).is_some_and(|x| x.starts_with(c) || v.ends_with(c));
            match &k[..] {
                "type" => ["", "method_call", "method_return", "error", "signal"].get(m.kind as usize) == Some(&&v[..]),
                "path" => m.f[1] == *v,
                "path_namespace" => under(&m.f[1], '/'),
                "interface" => m.f[2] == *v,
                "member" => m.f[3] == *v,
                "destination" => m.f[6] == *v,
                "sender" => m.f[7] == *v || self.owner(v) == Some(&m.f[7]),
                _ => {
                    let Some(k) = k.strip_prefix("arg") else { return true };
                    let end = k.find(|c: char| !c.is_ascii_digit()).unwrap_or(k.len());
                    let a = args.get(k[..end].parse().unwrap_or(99)).map_or("", V::s);
                    match &k[end..] {
                        "path" => under(a, '/') || a.ends_with('/') && v.starts_with(a),
                        "namespace" => under(a, '.'),
                        _ => a == v,
                    }
                }
            }
        })
    }

    /// Un segnale a tutti quelli che lo vogliono.
    fn cast(&mut self, m: &Msg) {
        let args = m.args().unwrap_or_default();
        let who: Vec<usize> = (0..self.clients.len()).filter(|&i| self.clients[i].rules.iter().any(|r| self.hit(r, m, &args))).collect();
        who.into_iter().for_each(|i| self.clients[i].put(m));
    }

    /// Il nome `n` passa da `old` a `new`: lo si dice a chi l'ha preso e a chi lo guarda.
    fn passed(&mut self, n: &str, old: &str, new: &str) {
        self.serial += 1;
        let from = [(1, "/org/freedesktop/DBus"), (2, BUS), (7, BUS)];
        for (to, what) in [(old, "NameLost"), (new, "NameAcquired")] {
            if let Some(c) = self.clients.iter_mut().find(|c| c.me == to) {
                c.send(Msg::new(4, &[from[0], from[1], from[2], (3, what), (6, to)], 0, "s", Out::default().s(n)));
            }
        }
        let mut m = Msg::new(4, &[from[0], from[1], from[2], (3, "NameOwnerChanged")], 0, "sss", Out::default().s(n).s(old).s(new));
        m.serial = self.serial;
        self.cast(&m);
    }

    fn release(&mut self, n: &str, me: &str) {
        let Some(q) = self.names.get_mut(n) else { return };
        let first = q.first().is_some_and(|x| x == me);
        q.retain(|x| x != me);
        let next = q.first().cloned();
        if next.is_none() {
            self.names.remove(n);
        }
        if first {
            self.passed(n, me, &next.unwrap_or_default());
        }
    }

    /// Legge quello che è arrivato e lo porta dove deve andare. Vero se c'era qualcosa.
    fn turn(&mut self, sc: &mut Screen) -> bool {
        let mut any = false;
        if let Some((win, n, kind)) = sc.lost() {
            self.picked(win, n, kind, &sc.picked);
        }
        for i in 0..self.clients.len() {
            let c = &mut self.clients[i];
            {
                let mut p = c.read.0.borrow_mut();
                any |= !p.buf.is_empty();
                c.buf.extend(p.buf.drain(..));
                c.fds.extend(p.fds.drain(..).map(|f| f.1));
                c.dead |= p.writers.strong_count() == 0;
            }
            loop {
                match self.clients[i].next() {
                    Some(Some(m)) => self.route(i, m, sc),
                    Some(None) => break,
                    None => {
                        self.clients[i].dead = true;
                        break;
                    }
                }
            }
        }
        while let Some(i) = self.clients.iter().position(|c| c.dead) {
            let me = self.clients.remove(i).me;
            let had: Vec<String> = self.names.iter().filter(|n| n.1.contains(&me)).map(|n| n.0.clone()).collect();
            had.iter().for_each(|n| self.release(n, &me));
            self.passed(&me.clone(), &me, "");
        }
        any
    }

    fn route(&mut self, i: usize, mut m: Msg, sc: &mut Screen) {
        m.f[7] = self.clients[i].me.clone();
        let to = m.f[6].clone();
        if m.kind == 4 && to.is_empty() {
            return self.cast(&m);
        }
        if !matches!(&to[..], "" | BUS | DESK | ":1.0") {
            if let Some(c) = self.to(&to) {
                return c.put(&m);
            }
            // Un servizio dell'app che ancora non gira: parte, e il messaggio lo aspetta.
            if m.kind == 1 && m.flags & 2 == 0 && self.starts(&to) {
                return self.held.push((to, 0, m));
            }
        }
        // Solo le chiamate vogliono una risposta.
        if m.kind != 1 {
            return;
        }
        let hello = m.f[6] == BUS && m.f[3] == "Hello";
        let r = m.args().ok_or("InvalidArgs").and_then(|a| self.call(i, sc, &m, &a));
        match r {
            Err("") => self.held.push((m.args().and_then(|a| Some(a.first()?.s().into())).unwrap_or_default(), 0, m)),
            r => self.answer(&m, r),
        }
        if hello {
            let me = self.clients[i].me.clone();
            self.passed(&me, "", &me);
        }
        // Chi aspettava questo nome adesso ha con chi parlare.
        while let Some(k) = self.held.iter().position(|h| self.names.contains_key(&h.0)) {
            let (n, _, m) = self.held.remove(k);
            match self.to(&n) {
                Some(c) if m.f[6] != BUS => c.put(&m),
                _ => self.answer(&m, Ok(("u", Out::default().u(1)))),
            }
        }
    }

    fn starts(&self, n: &str) -> bool {
        self.services.iter().flatten().any(|s| s.0 == n)
    }

    fn answer(&mut self, m: &Msg, r: Answer) {
        let Some(c) = self.clients.iter_mut().find(|c| c.me == m.f[7]).filter(|_| m.flags & 1 == 0) else { return };
        let (me, from) = (&m.f[7], if m.f[6] == DESK || m.f[6] == ":1.0" { ":1.0" } else { BUS });
        c.send(match r {
            Ok((sig, body)) => Msg::new(2, &[(6, me), (7, from)], m.serial, sig, body),
            Err(e) => Msg::new(3, &[(4, &format!("{BUS}.Error.{e}")), (6, me), (7, from)], m.serial, "s", Out::default().s("non c'è")),
        });
    }

    /// Risponde il sistema. Un errore vuoto: la risposta arriverà quando il servizio sarà partito.
    fn call(&mut self, i: usize, sc: &mut Screen, m: &Msg, a: &[V]) -> Answer {
        let (o, me) = (Out::default(), self.clients[i].me.clone());
        let s = |i: usize| a.get(i).map_or("", V::s);
        let pid = |b: &Bus| b.clients.iter().find(|c| Some(&c.me[..]) == b.owner(s(0))).map(|c| c.pid as u32).ok_or("NameHasNoOwner");
        match (&m.f[6][..], &m.f[2][..], &m.f[3][..]) {
            (_, "org.freedesktop.DBus.Peer", "Ping") => Ok(("", o)),
            (_, "org.freedesktop.DBus.Peer", "GetMachineId") => Ok(("s", o.s("6861696b756f736861696b756f736861"))),
            (BUS, _, "Hello") => Ok(("s", o.s(&me))),
            (BUS, _, "AddMatch") => {
                self.clients[i].rules.push(rule(s(0)));
                Ok(("", o))
            }
            (BUS, _, "RemoveMatch") => {
                let (r, v) = (rule(s(0)), &mut self.clients[i].rules);
                if let Some(k) = v.iter().position(|x| *x == r) {
                    v.remove(k);
                }
                Ok(("", o))
            }
            (BUS, _, "RequestName") => {
                let q = self.names.entry(s(0).into()).or_default();
                let r = match q.iter().position(|x| *x == me) {
                    Some(0) => 4,
                    Some(_) => 2,
                    None if q.is_empty() => 1,
                    None if a.get(1).map_or(0, V::n) & 4 != 0 => 3,
                    None => 2,
                };
                if r < 3 && !q.contains(&me) {
                    q.push(me.clone());
                }
                if r == 1 {
                    self.passed(s(0), "", &me);
                }
                Ok(("u", o.u(r)))
            }
            (BUS, _, "ReleaseName") => {
                let r = self.names.get(s(0)).map_or(2, |q| if q.contains(&me) { 1 } else { 3 });
                self.release(s(0), &me);
                Ok(("u", o.u(r)))
            }
            (BUS, _, "ListNames") => Ok(("as", o.a(4, |o| [BUS, DESK].into_iter().chain(self.clients.iter().map(|c| &c.me[..])).chain(self.names.keys().map(|k| &k[..])).fold(o, |o, n| o.s(n))))),
            (BUS, _, "ListActivatableNames") => Ok(("as", o.a(4, |o| self.services.iter().flatten().fold(o.s(BUS).s(DESK), |o, n| o.s(&n.0))))),
            (BUS, _, "NameHasOwner") => Ok(("b", o.u(self.owner(s(0)).is_some() as u32))),
            (BUS, _, "GetNameOwner") => self.owner(s(0)).map(|n| ("s", o.s(n))).ok_or("NameHasNoOwner"),
            (BUS, _, "StartServiceByName") => match self.owner(s(0)) {
                Some(_) => Ok(("u", o.u(2))),
                None => Err(if self.starts(s(0)) { "" } else { "ServiceUnknown" }),
            },
            (BUS, _, "GetConnectionUnixProcessID") => pid(self).map(|p| ("u", o.u(p))),
            (BUS, _, "GetConnectionUnixUser") => pid(self).map(|_| ("u", o.u(sys::UID as u32))),
            (BUS, _, "GetConnectionCredentials") => pid(self).map(|p| ("a{sv}", o.a(8, |o| o.s("ProcessID").g("u").u(p).pad(8).s("UnixUserID").g("u").u(sys::UID as u32)))),
            (BUS, _, "GetId") => Ok(("s", o.s("6861696b756f736861696b756f736861"))),
            (BUS, _, "UpdateActivationEnvironment") => Ok(("", o)),
            (BUS, _, _) => Err("UnknownMethod"),
            (DESK | ":1.0", "org.freedesktop.DBus.Properties", "Get") if s(1) == "version" && [FILES, LOOK].contains(&s(0)) => Ok(("v", o.g("u").u(if s(0) == FILES { VERSION } else { 2 }))),
            (DESK | ":1.0", "org.freedesktop.DBus.Properties", "GetAll") => Ok(("a{sv}", o.a(8, |o| if s(0) == FILES { o.s("version").g("u").u(VERSION) } else { o }))),
            // L'aspetto lo decide il tema che il sistema dà alle app: di qui passano il puntatore, le icone e la
            // misura delle scritte (1.0), che GTK chiede così: senza, mancano le icone di Adwaita, e Thunderbird e Firefox fanno
            // le scritte alte zero.
            (DESK | ":1.0", LOOK, "ReadAll") => Ok(("a{sa{sv}}", o.a(8, |o| o.s("org.gnome.desktop.interface").a(8, |o| {
                o.s("cursor-theme").g("s").s("haiku").pad(8).s("icon-theme").g("s").s("Adwaita").pad(8).s("text-scaling-factor").g("d").pad(8).u(0).u(0x3ff0_0000)
            })))),
            (DESK | ":1.0", LOOK, _) => Err("UnknownProperty"),
            (DESK | ":1.0", FILES, "OpenFile" | "SaveFile") => {
                let (Some(opt), save, c) = (a.get(2), m.f[3] == "SaveFile", &mut self.clients[i]) else { return Err("InvalidArgs") };
                if sc.pick.is_some() {
                    return Err("Failed");
                }
                // 0: non ha finestre, ma può chiedere lo stesso.
                let win = sc.windows.iter().rev().find(|w| w.pid == c.pid && !w.popup).map_or(0, |w| w.id);
                let token: String = opt.get("handle_token").s().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let path = format!("/org/freedesktop/portal/desktop/request/{}/{}", me[1..].replace('.', "_"), if token.is_empty() { "t" } else { &token });
                sc.pick = Some((win, pick(save, s(1), opt)));
                let r = ("o", o.s(&path));
                c.asked = Some((path, win, opt.get("filters").l().to_vec()));
                Ok(r)
            }
            (DESK | ":1.0", "org.freedesktop.portal.Request", "Close") => {
                self.clients[i].asked.take_if(|a| a.0 == m.f[1]);
                Ok(("", o))
            }
            (DESK | ":1.0", _, _) => Err("UnknownMethod"),
            _ => Err("ServiceUnknown"),
        }
    }
}

impl Session {
    /// Porta i messaggi fra i programmi sul bus, e fa partire i servizi che chiamano. Vero se c'era qualcosa da fare.
    pub(crate) fn dbus(&mut self, w: &mut World) -> bool {
        if self.bus.clients.is_empty() {
            return false;
        }
        let mut b = core::mem::take(&mut self.bus);
        if b.services.is_none() {
            b.services = Some(self.services(w));
        }
        let any = b.turn(&mut self.screen);
        while let Some(n) = b.held.iter().find(|h| h.1 == 0).map(|h| h.0.clone()) {
            let cmd = b.services.iter().flatten().find(|s| s.0 == n).map(|s| s.1.clone());
            let pid = cmd.and_then(|c| self.launch(w, &c, false).ok()).unwrap_or(-1);
            b.held.iter_mut().filter(|h| h.0 == n).for_each(|h| h.1 = pid);
        }
        // Un servizio finito senza prendere il suo nome non risponderà più.
        while let Some(k) = b.held.iter().position(|h| self.procs.get(&h.1).is_none_or(|p| p.zombie.is_some())) {
            let m = b.held.remove(k).2;
            b.answer(&m, Err("ServiceUnknown"));
        }
        self.bus = b;
        any
    }

    fn services(&self, w: &World) -> Vec<(String, String)> {
        let Ok(d) = Self::walk(w, 0, "/usr/share/dbus-1/services", true, 0) else { return Vec::new() };
        w.files.list(d).into_iter().filter_map(|(_, i)| {
            let mut b = vec![0; w.files.stat(i)?.size.min(4096) as usize];
            w.files.read(i, 0, &mut b);
            let t = String::from_utf8_lossy(&b).into_owned();
            let of = |k: &str| t.lines().find_map(|l| Some(String::from(l.strip_prefix(k)?.trim())));
            // L'accessibilità ha un bus tutto suo, che qui non c'è.
            Some((of("Name=")?, of("Exec=")?)).filter(|s| s.0 != "org.a11y.Bus")
        }).collect()
    }

    /// Un altro programma dell'app, per conto suo.
    pub(crate) fn launch(&mut self, w: &mut World, cmd: &str, quiet: bool) -> Result<i32, i64> {
        let args: Vec<Vec<u8>> = cmd.split_whitespace().map(|a| a.trim_matches('"').into()).collect();
        let path = String::from_utf8_lossy(args.first().ok_or(ENOENT)?).into_owned();
        self.spawn(w, 0, &path, args, quiet)
    }

    /// Riapre l'app mentre gira già, come su Linux: il programma nuovo passa i file a quello di prima, o apre una finestra sua.
    pub fn again(&mut self, w: &mut World, path: &str, args: Vec<Vec<u8>>) -> Result<(), i64> {
        let cwd = self.procs.get(&self.root).map_or(0, |p| p.cwd);
        let pid = self.spawn(w, cwd, path, args, false)?;
        self.tops.push(pid);
        Ok(())
    }

    fn spawn(&mut self, w: &mut World, cwd: u64, path: &str, args: Vec<Vec<u8>>, quiet: bool) -> Result<i32, i64> {
        let img = self.load(w, cwd, path, args, self.env.clone(), 0)?;
        let io = |obj| Some(Fd { open: Rc::new(RefCell::new(Open { obj, pos: 0, flags: 2, list: Vec::new(), tries: 0 })), cloexec: false });
        let out = || io(if quiet { Obj::Null } else { Obj::Tty(true) });
        Ok(self.born(img, Some(self.root), vec![io(Obj::Null), out(), out()], cwd, (w.mono)()))
    }
}

impl Client {
    fn put(&mut self, m: &Msg) {
        let (b, mut p) = (m.bytes(), self.write.0.borrow_mut());
        self.dead |= p.buf.len() > QUEUE;
        p.buf.extend(&b);
        p.attach(b.len(), m.fds.iter().cloned());
    }

    fn send(&mut self, mut m: Msg) {
        self.serial += 1;
        m.serial = self.serial;
        self.put(&m);
    }

    /// Il prossimo messaggio arrivato intero. `None`: non si capisce, si chiude.
    fn next(&mut self) -> Option<Option<Msg>> {
        while !self.up {
            let Some(n) = self.buf.iter().position(|&b| b == b'\n') else { return Some(None) };
            let l: Vec<u8> = self.buf.drain(..=n).filter(|b| !b"\0\r\n".contains(b)).collect();
            let r = match core::str::from_utf8(&l).ok()? {
                "BEGIN" => {
                    self.up = true;
                    break;
                }
                "AUTH EXTERNAL" => "DATA\r\n",
                "NEGOTIATE_UNIX_FD" => "AGREE_UNIX_FD\r\n",
                s if s.starts_with("AUTH EXTERNAL ") || s.starts_with("DATA") => "OK 6861696b756f736861696b756f736861\r\n",
                s if s.starts_with("AUTH") => "REJECTED EXTERNAL\r\n",
                _ => "ERROR\r\n",
            };
            self.write.0.borrow_mut().buf.extend(r.as_bytes());
        }
        if self.buf.len() < 16 {
            return Some(None);
        }
        let (body, head) = (le(&self.buf, 4, 4) as usize, le(&self.buf, 12, 4) as usize);
        if self.buf[0] != b'l' || body > MESSAGE || head > MESSAGE {
            return None;
        }
        let from = (16 + head).next_multiple_of(8);
        if self.buf.len() < from + body {
            return Some(None);
        }
        let mut b: Vec<u8> = self.buf.drain(..from + body).collect();
        let fields = In(&b[..from], 12).v(&mut &b"a(yv)"[..], 0)?;
        let mut m = Msg { kind: b[1], flags: b[2], serial: le(&b, 8, 4) as u32, body: b.split_off(from), ..Default::default() };
        for f in fields.l() {
            match (f.at(0).n(), f.at(1)) {
                (5, v) => m.reply = v.n() as u32,
                (9, v) => m.fds = self.fds.drain(..self.fds.len().min(v.n() as usize)).collect(),
                (n @ 1..=8, V::S(s)) => m.f[n as usize] = s.clone(),
                _ => {}
            }
        }
        Some(Some(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(pid: i32) -> (Bus, (End, End)) {
        let mut b = Bus::default();
        let app = join(&mut b, pid);
        (b, app)
    }
    /// Da dove scrive e da dove legge un programma nuovo.
    fn join(b: &mut Bus, pid: i32) -> (End, End) {
        let ((r, y), (seen, x)) = (sys::tube(), sys::tube());
        b.enter(pid, r, x);
        (y, seen)
    }
    fn all(e: &End) -> Vec<u8> {
        e.0.borrow_mut().buf.drain(..).collect()
    }

    /// Un'app si presenta, chiede un file e riceve l'indirizzo di quello scelto; un messaggio rovinato non fa danni.
    #[test]
    fn apri() {
        let ((mut b, (_say, seen)), (mut app, (_, out))) = (client(7), client(0));
        let mut sc = Screen::default();
        sc.windows.push(screen::Window { id: 3, pid: 7, ..Default::default() });
        let body = Out::default().s("").s("Apri è").a(8, |o| {
            let o = o.pad(8).s("handle_token").g("s").s("t-1").pad(8).s("multiple").g("b").u(1).pad(8).s("current_folder").g("ay").a(1, |mut o| {
                o.0.extend(b"/Documenti\0");
                o
            });
            let kinds = |o: Out| o.pad(8).s("Testo").a(8, |o| o.pad(8).u(0).s("*.[tT][xX]t")).pad(8).s("Immagini").a(8, |o| o.pad(8).u(1).s("image/png"));
            o.pad(8).s("filters").g("a(sa(us))").a(8, kinds).pad(8).s("current_filter").g("(sa(us))").pad(8).s("Immagini").a(8, |o| o)
        });
        app.clients[0].send(Msg::new(1, &[(1, "/x"), (2, FILES), (3, "OpenFile"), (6, DESK)], 0, "ssa{sv}", body));
        let mut ask = all(&out);
        ask[2] = 0; // vuole una risposta
        b.clients[0].buf = [b"\0AUTH\r\nAUTH EXTERNAL 31\r\nNEGOTIATE_UNIX_FD\r\nBEGIN\r\n", &ask[..30]].concat();
        b.turn(&mut sc);
        assert!(sc.pick.is_none());
        assert_eq!(String::from_utf8(all(&seen)).unwrap(), "REJECTED EXTERNAL\r\nOK 6861696b756f736861696b756f736861\r\nAGREE_UNIX_FD\r\n");
        b.clients[0].buf.extend(&ask[30..]);
        b.turn(&mut sc);
        let kinds = vec![("Testo".into(), vec![".txt".into()]), ("Immagini".into(), vec![])];
        assert_eq!(sc.pick.take(), Some((3, Pick { many: true, title: "Apri è".into(), dir: "/Documenti".into(), kinds, kind: 1, ..Default::default() })));
        let has = |v: Vec<u8>, s: &str| v.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(has(all(&seen), "/request/1_1/t1\0"));
        b.picked(3, 1, 0, &["/Documenti/è 1.txt".into()]);
        assert!(has(all(&seen), "file:///Documenti/%C3%A8%201.txt\0"));
        b.picked(3, 1, 0, &["/altro".into()]);
        assert!(all(&seen).is_empty());
        // Chi ha appena chiuso l'ultima finestra può chiedere ancora, e riceve la risposta.
        sc.windows.clear();
        b.clients[0].buf = ask.clone();
        b.turn(&mut sc);
        assert_eq!(sc.pick.take().unwrap().0, 0);
        all(&seen);
        sc.picked = vec!["/uno".into()];
        sc.send(0, screen::Event::Picked { n: 1, kind: 0 });
        b.turn(&mut sc);
        assert!(has(all(&seen), "file:///uno\0"));
        for i in 0..ask.len() {
            for v in [0, 1, 0x7F, 0xFF, b'a', b'(', b'v', b'g'] {
                let mut m = ask.clone();
                m[i] = v;
                let (mut b, _app) = client(7);
                (b.clients[0].up, b.clients[0].buf) = (true, m);
                b.turn(&mut sc);
                sc.pick = None;
            }
        }
    }

    /// Due programmi della stessa app: uno prende un nome, l'altro lo chiama, lui risponde e poi avvisa chi guarda. Chi
    /// chiama un servizio che non gira ancora aspetta che parta.
    #[test]
    fn fra_loro() {
        let (mut b, one) = client(1);
        let two = join(&mut b, 2);
        b.services = Some(vec![("a.Pigro".into(), "/bin/pigro".into())]);
        b.clients.iter_mut().for_each(|c| c.up = true);
        let mut sc = Screen::default();
        let mut ask = |b: &mut Bus, who: &End, mut m: Msg| {
            (m.serial, m.flags) = (9, 0);
            let mut p = who.0.borrow_mut();
            p.buf.extend(m.bytes());
            p.attach(1, m.fds);
            drop(p);
            b.turn(&mut sc);
        };
        // Tutti i messaggi arrivati, coi campi letti.
        let got = |e: &End| {
            let mut c = Client { read: e.clone(), write: sys::tube().1, buf: all(e), fds: e.0.borrow_mut().fds.drain(..).map(|f| f.1).collect(), up: true, pid: 0, me: String::new(), rules: Vec::new(), serial: 0, dead: false, asked: None };
            let mut v = Vec::new();
            while let Some(Some(m)) = c.next() {
                v.push(m);
            }
            v
        };
        let bus = |what, sig, body| Msg::new(1, &[(1, "/"), (2, BUS), (3, what), (6, BUS)], 0, sig, body);
        ask(&mut b, &one.0, bus("RequestName", "su", Out::default().s("a.Uno").u(4)));
        assert!(got(&one.1).iter().any(|m| m.kind == 2 && m.reply == 9 && m.args().unwrap()[0].n() == 1));
        ask(&mut b, &two.0, bus("AddMatch", "s", Out::default().s("type='signal',sender='a.Uno',path_namespace='/a',arg0='x'")));
        let mut m = Msg::new(1, &[(1, "/a/b"), (2, "a.F"), (3, "Fai"), (6, "a.Uno")], 0, "s", Out::default().s("ciao"));
        m.fds = vec![Rc::new(RefCell::new(Open { obj: Obj::Null, pos: 0, flags: 0, list: Vec::new(), tries: 0 }))];
        ask(&mut b, &two.0, m);
        let m = got(&one.1).pop().unwrap();
        assert_eq!((&m.f[3][..], &m.f[7][..], m.args().unwrap()[0].s(), m.fds.len()), ("Fai", ":1.2", "ciao", 1));
        ask(&mut b, &one.0, Msg::new(2, &[(6, ":1.2")], 9, "u", Out::default().u(5)));
        for x in ["x", "y"] {
            ask(&mut b, &one.0, Msg::new(4, &[(1, "/a/c"), (2, "a.F"), (3, "Fatto")], 0, "s", Out::default().s(x)));
        }
        let v = got(&two.1);
        assert_eq!(v[1..].iter().map(|m| (m.kind, m.args().unwrap()[0].n())).collect::<Vec<_>>(), [(2, 5), (4, 0)]);
        ask(&mut b, &two.0, Msg::new(1, &[(1, "/"), (3, "Su"), (6, "a.Pigro")], 0, "", Out::default()));
        assert!(b.held.len() == 1 && got(&two.1).is_empty() && got(&one.1).is_empty());
        ask(&mut b, &one.0, bus("RequestName", "su", Out::default().s("a.Pigro").u(0)));
        assert!(b.held.is_empty() && got(&one.1).iter().any(|m| m.f[3] == "Su"));
        ask(&mut b, &two.0, bus("AddMatch", "s", Out::default().s("member='NameOwnerChanged',arg0='a.Uno'")));
        got(&two.1);
        drop(one);
        b.turn(&mut sc);
        assert_eq!(got(&two.1)[0].args().unwrap().iter().map(|a| a.s().into()).collect::<Vec<String>>(), ["a.Uno", ":1.1", ""]);
    }
}
