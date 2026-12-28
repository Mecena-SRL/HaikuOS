//! IPv6 e IPv4 in gara (RFC 8305): IPv6 parte per primo, IPv4 poco dopo o appena l'altro cade. Vince il primo collegato.
use alloc::boxed::Box;
use core::net::IpAddr;
use web::http::{HttpError, Stream};

/// Vantaggio di IPv6 in millisecondi (l'RFC consiglia 250).
const HEAD_START: i64 = 300;

enum Leg {
    Out,
    Wait(IpAddr),
    Run(Box<dyn Stream>),
}

pub struct Race {
    legs: [Leg; 2],
    from: i64,
    /// Com'è andata a chi è caduto.
    why: HttpError,
}

impl Race {
    pub fn new(v6: Option<IpAddr>, v4: Option<IpAddr>, now: i64) -> Self {
        Self { legs: [v6, v4].map(|ip| ip.map_or(Leg::Out, Leg::Wait)), from: now, why: HttpError::UnexpectedEof }
    }

    /// Un passo: il collegamento che ha vinto, se c'è già. `open` comincia ad aprirne uno.
    pub fn step(&mut self, now: i64, open: &mut dyn FnMut(IpAddr) -> Result<Box<dyn Stream>, HttpError>) -> Result<Option<Box<dyn Stream>>, HttpError> {
        for i in 0..2 {
            if let Leg::Wait(ip) = self.legs[i] {
                if i == 0 || matches!(self.legs[0], Leg::Out) || now - self.from >= HEAD_START {
                    self.legs[i] = open(ip).map_or_else(|e| self.fall(e), Leg::Run);
                }
            }
            if let Leg::Run(s) = &mut self.legs[i] {
                match s.ready() {
                    Ok(false) => {}
                    Ok(true) => {
                        let won = core::mem::replace(&mut self.legs, [Leg::Out, Leg::Out]).into_iter().nth(i);
                        return Ok(won.and_then(|l| if let Leg::Run(s) = l { Some(s) } else { None }));
                    }
                    Err(e) => self.legs[i] = self.fall(e),
                }
            }
        }
        if self.legs.iter().all(|l| matches!(l, Leg::Out)) { Err(self.why.clone()) } else { Ok(None) }
    }
    fn fall(&mut self, e: HttpError) -> Leg {
        self.why = e;
        Leg::Out
    }
}
