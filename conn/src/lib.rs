//! Quello che sta fra un socket TCP e una pagina: trovare l'indirizzo di un nome ([`names`]), provare IPv6 e IPv4 insieme,
//! cifrare ([`tls`]). Niente qui dentro aspetta: chi ha chiesto un collegamento domanda «è pronto?» a ogni giro, e intanto la
//! scrivania disegna. I socket, l'ora e la strada li mette il sistema.
#![no_std]
extern crate alloc;

pub mod names;
pub mod tls;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use core::net::IpAddr;
use rustls::ClientConfig;
use web::http::{HttpError, Stream};

/// Vantaggio di IPv6 su IPv4 in millisecondi (RFC 8305 consiglia 250).
const HEAD_START: i64 = 300;
/// Quanto un indirizzo IPv4 già trovato aspetta quello IPv6 (lo stesso RFC).
const PATIENCE: i64 = 50;
/// Oltre questo un collegamento che non si apre è perso.
const LONG: i64 = 15_000;

/// Da dove passa un collegamento.
pub trait Way {
    /// Millisecondi da un momento qualunque.
    fn now(&self) -> i64;
    /// Gli indirizzi di un nome, IPv6 e IPv4 (`None` = si cercano ancora).
    fn find(&mut self, host: &str) -> Result<[Option<Option<IpAddr>>; 2], HttpError>;
    /// Comincia ad aprire un flusso che non aspetta mai.
    fn tcp(&mut self, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError>;
    fn config(&self) -> Result<Arc<ClientConfig>, HttpError>;
}

/// Una delle due famiglie, in gara con l'altra.
enum Leg {
    /// L'indirizzo si cerca ancora.
    Ask,
    Wait(IpAddr),
    Run(Box<dyn Stream>),
    /// Non c'è, o è caduta.
    Out,
}

/// Un collegamento chiesto per nome, che si apre un passo alla volta. IPv6 parte per primo; IPv4 poco dopo, o appena l'altro
/// cade (RFC 8305). Vince il primo collegato.
pub struct Conn<W: Way> {
    way: W,
    host: String,
    port: u16,
    tls: bool,
    born: i64,
    legs: [Leg; 2],
    /// Da quando IPv4 aspetta il suo turno.
    from: i64,
    /// Com'è caduta l'ultima.
    why: Option<HttpError>,
    line: Option<Box<dyn Stream>>,
    open: bool,
}

impl<W: Way> Conn<W> {
    /// Fa subito il primo passo: quello che si sa già non aspetta un altro giro.
    pub fn new(way: W, host: &str, port: u16, tls: bool) -> Result<Self, HttpError> {
        let now = way.now();
        let mut c = Self { way, host: host.into(), port, tls, born: now, legs: [Leg::Ask, Leg::Ask], from: now, why: None, line: None, open: false };
        c.ready()?;
        Ok(c)
    }

    fn race(&mut self, now: i64) -> Result<(), HttpError> {
        if self.legs.iter().any(|l| matches!(l, Leg::Ask)) {
            let running = matches!(self.legs[0], Leg::Run(_));
            for (l, f) in self.legs.iter_mut().zip(self.way.find(&self.host)?) {
                if let (Leg::Ask, Some(ip)) = (&*l, f) {
                    *l = ip.map_or(Leg::Out, Leg::Wait);
                    self.from = if running { self.from } else { now };
                }
            }
        }
        for i in 0..2 {
            let wait = match (i, &self.legs[0]) {
                (0, _) | (_, Leg::Out) => 0,
                (_, Leg::Run(_)) => HEAD_START,
                _ => PATIENCE,
            };
            if let (Leg::Wait(ip), true) = (&self.legs[i], now - self.from >= wait) {
                self.legs[i] = match self.way.tcp(*ip, self.port) {
                    Ok(s) => Leg::Run(s),
                    Err(e) => self.fall(e),
                };
            }
            if let Leg::Run(s) = &mut self.legs[i] {
                match s.ready() {
                    Ok(false) => {}
                    Ok(true) => {
                        if let [Leg::Run(s), _] | [_, Leg::Run(s)] = self.win(i) {
                            self.line = Some(if self.tls { Box::new(tls::Tls::new(&self.host, s, self.way.config()?)?) } else { s });
                        }
                        return Ok(());
                    }
                    Err(e) => self.legs[i] = self.fall(e),
                }
            }
        }
        if self.legs.iter().all(|l| matches!(l, Leg::Out)) {
            return Err(self.why.take().unwrap_or_else(|| HttpError::Transport(format!("il sito «{}» non si trova", self.host))));
        }
        Ok(())
    }
    fn fall(&mut self, e: HttpError) -> Leg {
        self.why = Some(e);
        Leg::Out
    }
    /// Ha vinto `i`: l'altra si chiude.
    fn win(&mut self, i: usize) -> [Leg; 2] {
        self.legs[1 - i] = Leg::Out;
        core::mem::replace(&mut self.legs, [Leg::Out, Leg::Out])
    }

    /// Il flusso, se è aperto.
    fn live(&mut self) -> Result<Option<&mut Box<dyn Stream>>, HttpError> {
        Ok(if self.ready()? { self.line.as_mut() } else { None })
    }
}

impl<W: Way> Stream for Conn<W> {
    fn ready(&mut self) -> Result<bool, HttpError> {
        if self.open {
            return Ok(true);
        }
        let now = self.way.now();
        if self.line.is_none() {
            self.race(now)?;
        }
        if let Some(s) = &mut self.line {
            self.open = s.ready()?;
        }
        if !self.open && now - self.born > LONG {
            return Err(HttpError::Transport("tempo scaduto".into()));
        }
        Ok(self.open)
    }
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        self.live()?.map_or(Ok(0), |s| s.send(data))
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        self.live()?.map_or(Ok(None), |s| s.recv(buf))
    }
    fn quiet(&mut self) -> bool {
        self.line.as_mut().is_some_and(|s| s.quiet())
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.line.as_ref()?.alpn()
    }
}
