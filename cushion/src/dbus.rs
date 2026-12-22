//! D-Bus per le app Linux: chi si collega a `PATH` trova un servizio solo, quello che apre e salva i file
//! (`org.freedesktop.portal.FileChooser`). La scelta passa alla persona (`screen::Pick`), e l'app vede solo quel file.
//! Gli altri servizi non ci sono, e glielo si dice; due programmi non si parlano da qui.
use super::sys::le;
use super::*;
use alloc::vec;
use screen::{Pick, Screen};

pub(crate) const PATH: &str = "/run/user/1000/bus";
const BUS: &str = "org.freedesktop.DBus";
const DESK: &str = "org.freedesktop.portal.Desktop";
const FILES: &str = "org.freedesktop.portal.FileChooser";
/// Dalla 3 si chiedono anche cartelle intere, che non si possono ancora dare.
const VERSION: u32 = 2;
/// Un messaggio più lungo non è per noi.
const MESSAGE: usize = 128 << 10;

#[derive(Default)]
pub(crate) struct Bus {
    clients: Vec<Client>,
    last: u32,
}

struct Client {
    pid: i32,
    me: String,
    read: End,
    write: End,
    buf: Vec<u8>,
    serial: u32,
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

impl Bus {
    pub(crate) fn enter(&mut self, pid: i32, read: End, write: End) {
        self.last += 1;
        self.clients.push(Client { pid, me: format!(":1.{}", self.last), read, write, buf: Vec::new(), serial: 0, up: false, asked: None });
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
                c.send(4, &[(1, "o", &to), (2, "s", "org.freedesktop.portal.Request"), (3, "s", "Response"), (7, "s", ":1.0")], 0, "ua{sv}", body);
            }
        }
    }
}

impl Session {
    /// Risponde ai programmi sul bus. Vero se c'era qualcosa da fare.
    pub(crate) fn dbus(&mut self) -> bool {
        let mut v = core::mem::take(&mut self.bus.clients);
        let mut any = false;
        v.retain_mut(|c| {
            let gone = c.read.0.borrow().writers.strong_count() == 0;
            c.buf.extend(c.read.0.borrow_mut().buf.drain(..).inspect(|_| any = true));
            c.serve(&mut self.screen).is_some() && !gone && c.buf.len() < MESSAGE
        });
        self.bus.clients.extend(v);
        any
    }
}

impl Client {
    fn send(&mut self, kind: u8, fields: &[(u8, &str, &str)], reply: u32, sig: &str, body: Out) {
        self.serial += 1;
        let mut o = Out(vec![b'l', kind, 1, 1]).u(body.0.len() as u32).u(self.serial).a(8, |o| {
            let o = fields.iter().fold(o, |o, (n, t, v)| {
                let mut o = o.pad(8);
                o.0.push(*n);
                o.g(t).s(v)
            });
            let mut o = o.pad(8);
            o.0.push(8);
            let o = o.g("g").g(sig);
            if reply == 0 {
                return o;
            }
            let mut o = o.pad(8);
            o.0.push(5);
            o.g("u").u(reply)
        }).pad(8);
        o.0.extend(body.0);
        self.write.0.borrow_mut().buf.extend(o.0);
    }

    /// Quello che è arrivato intero. `None`: non si capisce, si chiude.
    fn serve(&mut self, sc: &mut Screen) -> Option<()> {
        while !self.up {
            let Some(n) = self.buf.iter().position(|&b| b == b'\n') else { return Some(()) };
            let l: Vec<u8> = self.buf.drain(..=n).filter(|b| !b"\0\r\n".contains(b)).collect();
            let r = match core::str::from_utf8(&l).ok()? {
                "BEGIN" => {
                    self.up = true;
                    break;
                }
                "AUTH EXTERNAL" => "DATA\r\n",
                s if s.starts_with("AUTH EXTERNAL ") || s.starts_with("DATA") => "OK 6861696b756f736861696b756f736861\r\n",
                s if s.starts_with("AUTH") => "REJECTED EXTERNAL\r\n",
                _ => "ERROR\r\n",
            };
            self.write.0.borrow_mut().buf.extend(r.as_bytes());
        }
        while self.buf.len() >= 16 {
            let (body, head) = (le(&self.buf, 4, 4) as usize, le(&self.buf, 12, 4) as usize);
            if self.buf[0] != b'l' || body > MESSAGE || head > MESSAGE {
                return None;
            }
            let from = (16 + head).next_multiple_of(8);
            if self.buf.len() < from + body {
                break;
            }
            let m: Vec<u8> = self.buf.drain(..from + body).collect();
            let fields = In(&m[..from], 12).v(&mut &b"a(yv)"[..], 0)?;
            let f = |n: u64| fields.l().iter().find(|f| f.at(0).n() == n).map_or("", |f| f.at(1).s());
            // Solo le chiamate vogliono una risposta.
            if m[1] != 1 {
                continue;
            }
            let args = In(&m[from..], 0).all(f(8).as_bytes())?;
            let r = self.call(sc, f(6), f(2), f(3), f(1), &args);
            if m[2] & 1 == 0 {
                let to = le(&m, 8, 4) as u32;
                let (me, from) = (self.me.clone(), if f(6) == BUS { BUS } else { ":1.0" });
                match r {
                    Ok((sig, body)) => self.send(2, &[(6, "s", &me), (7, "s", from)], to, sig, body),
                    Err(e) => self.send(3, &[(4, "s", &format!("{BUS}.Error.{e}")), (6, "s", &me), (7, "s", from)], to, "s", Out::default().s("non c'è")),
                }
            }
        }
        Some(())
    }

    fn call(&mut self, sc: &mut Screen, to: &str, face: &str, name: &str, path: &str, a: &[V]) -> Answer {
        let o = Out::default();
        let s = |i: usize| a.get(i).map_or("", V::s);
        let who = |n: &str| [(DESK, ":1.0"), (BUS, BUS)].iter().find(|x| x.0 == n).map(|x| x.1);
        match (to, face, name) {
            (_, "org.freedesktop.DBus.Peer", "Ping") => Ok(("", o)),
            (BUS, _, "Hello") => Ok(("s", o.s(&self.me))),
            (BUS, _, "AddMatch" | "RemoveMatch") => Ok(("", o)),
            // Un'app che c'è una volta sola: qui è sempre la prima.
            (BUS, _, "RequestName" | "ReleaseName") => Ok(("u", o.u(1))),
            (BUS, _, "ListNames") => Ok(("as", o.a(4, |o| o.s(BUS).s(DESK).s(&self.me)))),
            (BUS, _, "NameHasOwner") => Ok(("b", o.u(who(s(0)).is_some() as u32))),
            (BUS, _, "GetNameOwner") => who(s(0)).map(|n| ("s", o.s(n))).ok_or("NameHasNoOwner"),
            (BUS, _, "StartServiceByName") => who(s(0)).map(|_| ("u", o.u(2))).ok_or("ServiceUnknown"),
            (BUS, _, _) => Err("UnknownMethod"),
            (DESK | ":1.0", "org.freedesktop.DBus.Properties", "Get") if s(0) == FILES && s(1) == "version" => Ok(("v", o.g("u").u(VERSION))),
            (DESK | ":1.0", "org.freedesktop.DBus.Properties", "GetAll") => Ok(("a{sv}", o.a(8, |o| if s(0) == FILES { o.s("version").g("u").u(VERSION) } else { o }))),
            (DESK | ":1.0", FILES, "OpenFile" | "SaveFile") => {
                let (Some(opt), save) = (a.get(2), name == "SaveFile") else { return Err("InvalidArgs") };
                let win = sc.windows.iter().rev().find(|w| w.pid == self.pid && !w.popup).map(|w| w.id);
                let Some(win) = win.filter(|_| opt.get("directory").n() == 0 && sc.pick.is_none()) else { return Err("Failed") };
                let token: String = opt.get("handle_token").s().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let path = format!("/org/freedesktop/portal/desktop/request/{}/{}", self.me[1..].replace('.', "_"), if token.is_empty() { "t" } else { &token });
                sc.pick = Some((win, pick(save, s(1), opt)));
                let r = ("o", o.s(&path));
                self.asked = Some((path, win, opt.get("filters").l().to_vec()));
                Ok(r)
            }
            (DESK | ":1.0", "org.freedesktop.portal.Request", "Close") => {
                self.asked.take_if(|a| a.0 == path);
                Ok(("", o))
            }
            (DESK | ":1.0", _, _) => Err("UnknownMethod"),
            _ => Err("ServiceUnknown"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(pid: i32) -> (Bus, End) {
        let (mut b, (r, _), (seen, x)) = (Bus::default(), sys::tube(), sys::tube());
        b.enter(pid, r, x);
        (b, seen)
    }
    fn all(e: &End) -> Vec<u8> {
        e.0.borrow_mut().buf.drain(..).collect()
    }

    /// Un'app si presenta, chiede un file e riceve l'indirizzo di quello scelto; un messaggio rovinato non fa danni.
    #[test]
    fn apri() {
        let ((mut b, seen), (mut app, out)) = (client(7), client(0));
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
        app.clients[0].send(1, &[(1, "o", "/x"), (2, "s", FILES), (3, "s", "OpenFile"), (6, "s", DESK)], 0, "ssa{sv}", body);
        let mut ask = all(&out);
        ask[2] = 0; // vuole una risposta
        let c = &mut b.clients[0];
        c.buf = [b"\0AUTH\r\nAUTH EXTERNAL 31\r\nNEGOTIATE_UNIX_FD\r\nBEGIN\r\n", &ask[..30]].concat();
        assert!(c.serve(&mut sc).is_some() && sc.pick.is_none());
        assert_eq!(String::from_utf8(all(&seen)).unwrap(), "REJECTED EXTERNAL\r\nOK 6861696b756f736861696b756f736861\r\nERROR\r\n");
        c.buf.extend(&ask[30..]);
        assert!(c.serve(&mut sc).is_some());
        let kinds = vec![("Testo".into(), vec![".txt".into()]), ("Immagini".into(), vec![])];
        assert_eq!(sc.pick.take(), Some((3, Pick { many: true, title: "Apri è".into(), dir: "/Documenti".into(), kinds, kind: 1, ..Default::default() })));
        let has = |v: Vec<u8>, s: &str| v.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(has(all(&seen), "/request/1_1/t1\0"));
        b.picked(3, 1, 0, &["/Documenti/è 1.txt".into()]);
        assert!(has(all(&seen), "file:///Documenti/%C3%A8%201.txt\0"));
        b.picked(3, 1, 0, &["/altro".into()]);
        assert!(all(&seen).is_empty());
        for i in 0..ask.len() {
            for v in [0, 1, 0x7F, 0xFF, b'a', b'(', b'v', b'g'] {
                let mut m = ask.clone();
                m[i] = v;
                b.clients[0].buf = m;
                let _ = b.clients[0].serve(&mut sc);
                sc.pick = None;
            }
        }
    }
}
