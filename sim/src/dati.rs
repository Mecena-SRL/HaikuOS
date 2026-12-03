//! Dati mobili: chiama l'APN sul modem (`Sim7600::dati`), poi passa la porta al client PPP
//! (`net::ppp`) e riporta lo stato in `Rete` (schermata Rete del telefono). Un solo thread,
//! senza attese: `pump` va chiamata a ogni giro con il tempo in ms.
use crate::radio::RadioError;
use crate::sim7600::{AtPort, Sim7600, Voce};
use haiku_net::ppp::{Phase, Ppp};
use haiku_strumenti::{Fase, Rete};

pub struct Dati<P: AtPort> {
    pub modem: Sim7600<P>,
    ppp: Ppp,
    /// La porta parla PPP (dopo `CONNECT`), non più AT.
    ppp_attivo: bool,
}

impl<P: AtPort> Dati<P> {
    pub fn new(modem: Sim7600<P>) -> Self {
        Dati { modem, ppp: Ppp::new(), ppp_attivo: false }
    }

    /// Chiede la connessione sull'APN; lo ricorda in `rete` solo se valido.
    pub fn avvia(&mut self, rete: &mut Rete, apn: &[u8]) -> Result<(), RadioError> {
        if !rete.imposta_apn(apn) {
            return Err(RadioError::Transition);
        }
        self.modem.dati(apn)?;
        rete.aggiorna(Fase::Connessione, None, None);
        Ok(())
    }

    /// Chiude il PPP e restituisce la porta ai comandi AT.
    pub fn chiudi(&mut self, rete: &mut Rete, ms: u64) {
        if self.ppp_attivo {
            let p = self.modem.port_mut();
            self.ppp.close(&mut |d: &[u8]| {
                let _ = p.write(d);
            });
            self.ppp_attivo = false;
            self.modem.fine_dati();
        }
        let _ = ms;
        rete.aggiorna(Fase::Spenta, None, None);
    }

    /// Fa avanzare AT o PPP e aggiorna `rete`. Gli altri eventi di voce restano a chi li legge.
    pub fn pump(&mut self, rete: &mut Rete, ms: u64) -> Option<Voce> {
        if !self.ppp_attivo {
            match self.modem.poll_voce()? {
                Voce::Dati => {
                    self.ppp_attivo = true;
                    let p = self.modem.port_mut();
                    self.ppp.start(ms, &mut |d: &[u8]| {
                        let _ = p.write(d);
                    });
                }
                Voce::DatiFallito => rete.aggiorna(Fase::Spenta, None, None),
                e => return Some(e),
            }
            return None;
        }
        let mut buf = [0u8; 256];
        loop {
            let p = self.modem.port_mut();
            let n = p.read(&mut buf);
            if n == 0 {
                break;
            }
            self.ppp.input(ms, &buf[..n], &mut |d: &[u8]| {
                let _ = p.write(d);
            });
        }
        let p = self.modem.port_mut();
        self.ppp.tick(ms, &mut |d: &[u8]| {
            let _ = p.write(d);
        });
        match self.ppp.phase() {
            Phase::Open => rete.aggiorna(Fase::Attiva, self.ppp.local_ip(), self.ppp.dns()),
            Phase::Dead | Phase::Terminated => {
                // Il modem ha chiuso o le prove sono finite: si torna ai comandi AT.
                self.ppp_attivo = false;
                self.modem.fine_dati();
                rete.aggiorna(Fase::Spenta, None, None);
            }
            _ => rete.aggiorna(Fase::Connessione, None, None),
        }
        None
    }
}
