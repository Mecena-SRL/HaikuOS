//! Il Browser intero senza finestra, sulla rete vera (solo http): `cargo run --release --example naviga -- URL passi.txt`.
//! Stampa la console. I passi, uno per riga: `apri URL`, `ricarica`, `indietro`, `avanti`, `giu` e `su` (la rete),
//! `scheda`, `davanti N`, `attesa MS`, `js CODICE`, `riavvio` (il Browser si chiude e si riapre sullo stesso disco).
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::rc::Rc;
use web::browser::Browser;
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::ApproxMeasure;
use web::storage::Storage;
use web::vault::Disk;

struct Net(Rc<Cell<bool>>);
struct Tcp(TcpStream, Rc<Cell<bool>>);

fn bad(e: std::io::Error) -> HttpError {
    HttpError::Transport(e.to_string())
}
impl Stream for Tcp {
    fn write_all(&mut self, b: &[u8]) -> Result<(), HttpError> {
        if self.1.get() {
            return Err(HttpError::Transport("rete spenta".into()));
        }
        self.0.write_all(b).map_err(bad)
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        self.0.read(b).map_err(bad)
    }
}
impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, _tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        if self.0.get() {
            return Err(HttpError::Transport("rete spenta".into()));
        }
        Ok(Box::new(Tcp(TcpStream::connect((host, port)).map_err(bad)?, self.0.clone())))
    }
}

/// Il disco: resta fra un avvio e l'altro.
#[derive(Default)]
struct Ram(RefCell<BTreeMap<String, Vec<u8>>>);
impl Disk for Ram {
    fn list(&self, head: &str) -> Vec<(String, u64)> {
        self.0.borrow().iter().filter(|f| f.0.starts_with(head)).map(|f| (f.0.clone(), f.1.len() as u64)).collect()
    }
    fn read(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        self.0.borrow().get(name)?.get(at as usize..at as usize + n).map(|b| b.to_vec())
    }
    fn write(&self, name: &str, at: u64, b: &[u8]) -> bool {
        let mut all = self.0.borrow_mut();
        let f = all.entry(name.into()).or_default();
        f.truncate(at as usize);
        f.extend_from_slice(b);
        true
    }
    fn remove(&self, name: &str) {
        self.0.borrow_mut().remove(name);
    }
    fn sync(&self) -> bool {
        true
    }
    fn room(&self) -> u64 {
        1 << 40
    }
}

/// Un Browser acceso sul disco.
fn start(disk: &Rc<Ram>, c: &mut Client<Net>, now: f64) -> Browser {
    let mut b = Browser::new((1280.0, 800.0), &ApproxMeasure);
    b.now = now;
    b.storage = Storage::on(disk.clone());
    c.cookies = Some(b.storage.jar());
    b
}

fn main() {
    let mut a = std::env::args().skip(1);
    let url = a.next().expect("URL");
    let steps = a.next().map_or(String::new(), |f| std::fs::read_to_string(f).unwrap());
    let down = Rc::new(Cell::new(false));
    let mut c = Client::new(Net(down.clone())).with_policies();
    let disk = Rc::new(Ram::default());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
    let mut b = start(&disk, &mut c, now);
    let first = format!("apri {url}");
    for l in std::iter::once(first.as_str()).chain(steps.lines()).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (what, rest) = l.split_once(' ').unwrap_or((l, ""));
        let mut ms = 700.0;
        println!("» {l}");
        match what {
            "apri" => {
                let i = b.active;
                b.tabs[i].address = rest.into();
                b.submit_address(&mut c);
            }
            "ricarica" => b.reload(&mut c),
            "indietro" => drop(b.back(&mut c)),
            "avanti" => drop(b.forward(&mut c)),
            "giu" | "su" => {
                down.set(what == "giu");
                b.set_online(what == "su");
            }
            "scheda" => drop(b.new_tab()),
            "davanti" => b.select_tab(rest.parse().unwrap()),
            "riavvio" => {
                b.settle(&mut c, 1500.0);
                let now = b.now;
                drop(b);
                down.set(false);
                b = start(&disk, &mut c, now);
            }
            "attesa" => ms = rest.parse().unwrap(),
            "js" => {
                if let Some(Err(e)) = b.page_mut().map(|it| it.eval_source(rest)) {
                    println!("ERR {e}");
                }
            }
            _ => panic!("passo sconosciuto: {l}"),
        }
        b.settle(&mut c, ms);
        b.console.drain(..).for_each(|l| println!("{l}"));
    }
}
