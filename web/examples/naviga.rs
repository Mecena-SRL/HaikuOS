//! Il Browser intero senza finestra, sulla rete vera (solo http): `cargo run --release --example naviga -- URL passi.txt`.
//! Stampa la console. I passi, uno per riga: `apri URL`, `ricarica`, `indietro`, `avanti`, `giu` e `su` (la rete),
//! `scheda`, `davanti N`, `attesa MS`, `js CODICE`.
use std::cell::Cell;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::rc::Rc;
use web::browser::Browser;
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::ApproxMeasure;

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

fn main() {
    let mut a = std::env::args().skip(1);
    let url = a.next().expect("URL");
    let steps = a.next().map_or(String::new(), |f| std::fs::read_to_string(f).unwrap());
    let down = Rc::new(Cell::new(false));
    let mut c = Client::new(Net(down.clone())).with_policies();
    let mut b = Browser::new((1280.0, 800.0), &ApproxMeasure);
    b.now = 1_800_000_000_000.0;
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
