//! La linea telefonica su internet: porta il SIP di `haiku-sip` sui flussi UDP del sistema (0 i messaggi,
//! 1 la voce), suona, ascolta il microfono e traduce fra il Telefono (modem a comandi) e il server.
use super::kit::{u32_at, Suono, CASSE, MICROFONO, S16};
use super::rete::{datagrammi, in_coda, Rete};
use alloc::string::String;
use alloc::vec::Vec;
use haiku_sip::{rtp, Conto, Evento, Media, Sip};
use haiku_telefono::{Act, Event, Telefono};

const PORTA: u16 = 5060;
const HZ: u32 = 8000;
/// Millisecondi di voce che il microfono tiene pronti, e le casse.
const MIC_MS: u16 = 200;
const CASSE_MS: u16 = 200;

pub struct Linea {
    sip: Sip,
    server: (String, u16),
    rtp: rtp::Rtp,
    voce: Option<Media>,
    toni: usize,
}

/// Casse, microfono e suoneria, per la chiamata che c'è (SIP o cifrata).
#[derive(Default)]
pub struct Audio {
    casse: Option<Suono>,
    mic: Option<Suono>,
    /// Campioni del microfono non ancora un pacchetto intero.
    presi: Vec<i16>,
    /// La suoneria mentre squilla, e a che campione è arrivata.
    suoneria: Option<(Suono, usize)>,
}

impl Audio {
    /// Apre casse e microfono; senza microfono si ascolta e basta.
    pub fn apri(&mut self) {
        if self.casse.is_none() {
            (self.casse, self.mic) = (Suono::apri(CASSE, HZ, 1, S16, CASSE_MS), Suono::apri(MICROFONO, HZ, 1, S16, MIC_MS));
        }
    }

    pub fn zitta(&mut self) {
        (self.casse, self.mic, self.presi) = (None, None, Vec::new());
    }

    /// Microfono → pacchetti di 20 ms; `muto` manda silenzio.
    pub fn parlato(&mut self, dati: *mut u8, muto: bool, mut pacchetto: impl FnMut(&[i16])) {
        let Some(mic) = &self.mic else { return };
        if let Some((n, ..)) = mic.dati(2 * HZ as usize / 5) {
            // SAFETY: il sistema ha appena scritto `n` byte all'inizio della pagina dati, nostra.
            let s = unsafe { core::slice::from_raw_parts(dati, n) };
            self.presi.extend(s.chunks_exact(2).map(|c| if muto { 0 } else { i16::from_le_bytes([c[0], c[1]]) }));
        }
        let intero = self.presi.len() / rtp::PASSO * rtp::PASSO;
        self.presi[..intero].chunks(rtp::PASSO).for_each(&mut pacchetto);
        self.presi.drain(..intero);
    }

    pub fn ascolta(&self, dati: *mut u8, voce: &[i16]) {
        let Some(casse) = &self.casse else { return };
        let s: Vec<u8> = voce.iter().flat_map(|x| x.to_le_bytes()).collect();
        // SAFETY: la pagina dati è nostra e lunga 16 KB; un pacchetto sta ben sotto.
        unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), dati, s.len().min(4096)) };
        casse.dati(s.len().min(4096));
    }

    /// Due squilli a 800 Hz ogni tre secondi, finché il Telefono squilla.
    pub fn squillo(&mut self, si: bool, dati: *mut u8) {
        if !si {
            self.suoneria = None;
            return;
        }
        if self.suoneria.is_none() {
            self.suoneria = Suono::apri(CASSE, HZ, 1, S16, CASSE_MS).map(|s| (s, 0));
        }
        let Some((casse, fatti)) = &mut self.suoneria else { return };
        // SAFETY: la pagina dati è nostra e lunga 16 KB.
        let b = unsafe { core::slice::from_raw_parts_mut(dati, 4096) };
        for (i, c) in b.chunks_exact_mut(2).enumerate() {
            c.copy_from_slice(&campione(*fatti + i).to_le_bytes());
        }
        *fatti += casse.dati(4096).map_or(0, |r| r.0) / 2;
    }
}

/// `server[:porta]`.
fn indirizzo(s: &str) -> (String, u16) {
    match s.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h.into(), p.parse().unwrap_or(PORTA)),
        _ => (s.into(), PORTA),
    }
}

impl Linea {
    /// Apre i due flussi e si presenta al server.
    pub fn apri(rete: &mut Rete, conto: Conto, seme: u64) -> Result<Linea, &'static str> {
        let server = indirizzo(conto.server.trim());
        // La voce: la porta si prenota subito, la destinazione si sa alla risposta.
        if !rete.udp(0, &server.0, server.1) || !rete.udp(1, &server.0, server.1) {
            return Err("Non trovo il server (controlla la rete e il nome)");
        }
        let (Some(a), Some(b)) = (rete.locale(0), rete.locale(1)) else { return Err("La rete non è pronta") };
        let conto = Conto { server: server.0.clone(), ..conto };
        let mut sip = Sip::new(conto, a, b.1, seme);
        sip.registra();
        Ok(Linea { sip, server, rtp: rtp::Rtp::new(seme as u32 ^ 0x5A5A_A5A5), voce: None, toni: 0 })
    }

    fn zitta(&mut self, rete: &mut Rete, audio: &mut Audio) {
        if self.voce.take().is_some() {
            rete.udp(1, &self.server.0, self.server.1);
            audio.zitta();
        }
        self.toni = 0;
    }

    /// La voce va dove dice l'altro.
    fn parla(&mut self, rete: &mut Rete, audio: &mut Audio, m: Media) {
        let [a, b, c, d] = m.ip;
        rete.udp(1, &alloc::format!("{a}.{b}.{c}.{d}"), m.porta);
        audio.apri();
        self.voce = Some(m);
    }

    /// Un giro: comandi del Telefono al server, messaggi e voce. `dati` è l'inizio della pagina dati
    /// (da lì passano i campioni). Vero se il Telefono è cambiato.
    pub fn giro(&mut self, t: &mut Telefono, rete: &mut Rete, audio: &mut Audio, dati: *mut u8, ora_ms: u64) -> bool {
        let mut cambiato = false;
        self.sip.tick(ora_ms);
        for a in core::mem::take(&mut t.ph.modem.acts) {
            match a {
                Act::Chiama(n) => {
                    if !self.sip.chiama(&n) {
                        t.ph.modem.push(Event::Ended);
                    }
                }
                Act::Rispondi => self.sip.rispondi(),
                Act::Chiudi => {
                    self.sip.chiudi();
                    self.zitta(rete, audio);
                }
            }
        }
        if let Some(c) = &t.cur {
            self.sip.attesa(c.attesa);
        }
        let mut b = alloc::vec![0u8; 8192]; // non sulla pila: un thread ne ha 4 KB a testa
        let n = rete.leggi(0, &mut b).unwrap_or(0);
        for m in datagrammi(&b[..n.min(b.len())]) {
            self.sip.ricevi(core::str::from_utf8(m).unwrap_or(""));
        }
        for e in core::mem::take(&mut self.sip.eventi) {
            cambiato = true;
            match e {
                Evento::Registrato => (t.ph.modem.online, t.stato_linea) = (true, "Linea attiva".into()),
                Evento::Fallito(perche) => (t.ph.modem.online, t.stato_linea) = (false, perche.into()),
                Evento::Squilla(n) => t.ph.modem.push(Event::Ringing(n)),
                Evento::Risposto(m) => {
                    self.parla(rete, audio, m);
                    t.ph.modem.push(Event::Connected);
                }
                Evento::Chiuso(perche) => {
                    self.zitta(rete, audio);
                    t.ph.modem.push(Event::Ended);
                    t.note = perche.into();
                }
            }
        }
        self.suona(t, rete, audio, dati, &mut b);
        let mut via = Vec::new();
        for m in core::mem::take(&mut self.sip.fuori) {
            in_coda(&mut via, m.as_bytes());
        }
        if !via.is_empty() {
            rete.scrivi(0, &via);
        }
        cambiato
    }

    fn suona(&mut self, t: &Telefono, rete: &mut Rete, audio: &mut Audio, dati: *mut u8, b: &mut [u8]) {
        let Some(m) = self.voce else { return };
        let (muto, attesa, toni) = t.cur.as_ref().map_or((true, true, ""), |c| (c.muto, c.attesa, c.toni.as_str()));
        let mut via = Vec::new();
        // I tasti premuti in chiamata.
        if let Some(tipo) = m.toni {
            for c in toni.chars().skip(self.toni) {
                self.rtp.tono(c, tipo).iter().for_each(|p| in_coda(&mut via, p));
            }
        }
        self.toni = toni.len();
        audio.parlato(dati, muto || attesa, |p| in_coda(&mut via, &self.rtp.voce(p, m.a)));
        if !via.is_empty() {
            rete.scrivi(1, &via);
        }
        let n = rete.leggi(1, b).unwrap_or(0);
        if !attesa {
            datagrammi(&b[..n.min(b.len())]).filter_map(rtp::ascolta).for_each(|s| audio.ascolta(dati, &s));
        }
    }
}

/// Il campione `i` della suoneria: un'onda a triangolo con dieci campioni a periodo (800 Hz).
fn campione(i: usize) -> i16 {
    let t = i % (3 * HZ as usize);
    let squilla = t < 3200 || (4800..8000).contains(&t);
    if squilla { (((i % 10) as i16 - 5).abs() * 2 - 5) * 1600 } else { 0 }
}

/// Millisecondi dall'avvio (`Call::Time`, i primi quattro byte della risposta dopo il codice).
pub fn millisecondi(r: &[u8; 16]) -> u64 {
    u32_at(r, 1) as u64
}
