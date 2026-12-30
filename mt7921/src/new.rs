//! Quello che l'MT7925 fa a modo suo: la preparazione dopo l'avvio del firmware, la descrizione delle
//! trame ricevute, gli avvisi, il collegamento. Il resto è in `lib.rs`, uguale per tutte.
use super::*;
use crate::cmds3::{self as c3, id as i3, Phase};

/// Velocità delle trame di servizio, per numero, dal posto 14 della tabella della scheda: 1, 2, 5.5 e
/// 11 Mbit/s, poi 6, 9, 12, 18, 24, 36, 48 e 54.
const FIXED: [u32; 12] = [0, 1, 2, 3, 0x4b, 0x4f, 0x4a, 0x4e, 0x49, 0x4d, 0x48, 0x4c];
/// Dove la memoria di fabbrica dice com'è montata la scheda: blocco e byte dentro.
const MOUNT: (u32, usize) = (0xa70, 1);

impl<H: Hw> Mt<'_, H> {
    /// Dal firmware partito alla porta pronta.
    pub(super) fn setup_new(&mut self) -> Result<(), Error> {
        let p = self.ask(i3::CONFIG, &c3::capability())?;
        let mut b = self.card.pkt[p.at..p.end].get(4..).unwrap_or(&[]);
        let mut kit = Kit::default();
        while let (Some(tag), Some(len)) = (le16(b, 0), le16(b, 2)) {
            let Some(v) = b.get(4..len as usize) else { break };
            kit.note(tag as u32, v);
            b = &b[len as usize..];
        }
        (self.mac, self.streams) = kit.take()?;

        let p = self.ask(i3::FACTORY_READ, &c3::factory_read(MOUNT.0))?;
        let variant = self.card.pkt[p.at..p.end].get(20 + MOUNT.1).map_or(0, |b| b & 3);
        self.ask(i3::FACTORY_MODE, &c3::factory_mode())?;
        self.controller_new();

        // Limiti di potenza: quelli di MediaTek per il mondo intero, poi i nostri.
        let image = self.image;
        let mut r = Ok(());
        image.limits3(*b"00", variant, |table, ver, kind, rule| {
            if rule.len() <= 1900 && r.is_ok() {
                r = self.ask(i3::POWER, &c3::country(table, ver, *b"00", kind, rule)).map(|_| ());
            }
        });
        r?;
        self.ask(i3::CHANNELS, &c3::channels())?;
        for i in 0..c3::POWERS {
            self.ask(i3::POWER, &c3::powers(i))?;
        }
        // Quando la scheda scalda: soglie e gradini di potenza per banda (°C, percento). Mai a riposo da sola.
        for t in ["ThermalProtGband 0 100 90 80 30 1 1 115 105 5", "ThermalProtAband 1 100 90 80 30 1 1 115 105 5", "KeepFullPwr 1"] {
            self.tell(i3::CONFIG, &c3::config(t))?;
        }
        self.ask(i3::BAND, &c3::protect())?;
        let mut on = cmds::device(true, self.mac);
        on.set(1, 0xff);
        self.ask(id::DEVICE, &on)?;
        self.ask(id::NETWORK, &c3::network_none(true))?;
        self.ask(id::NETWORK, &c3::slot(false))?;
        self.ask(i3::EDCA, &c3::edca(false))?;
        self.ask(i3::BAND, &c3::rx_filter(0, 0x8000_0000, 0, 0)).map(|_| ())
    }

    /// Come `controller`, coi registri di questa: in più la tabella delle velocità fisse.
    fn controller_new(&mut self) {
        let c = &mut self.card;
        let v = c.hw.r32(regs::DCR_7925 + 4);
        c.hw.w32(regs::DCR_7925 + 4, v & !0xfff8 | 1536 << 3);
        c.set(regs::DCR_7925, 1 << 15);
        for i in 0..20 {
            self.clear_row(i);
        }
        self.measures();
        let c = &mut self.card;
        for (i, v) in (14..).zip(FIXED) {
            c.hw.w32(regs::RATE_VALUE, v);
            c.hw.w32(regs::RATE_VALUE + 4, 0x40);
            c.hw.w32(regs::RATE_GO, 1 << 31 | 1 << 16 | i);
            c.hw.wait(5000, |h| h.r32(regs::RATE_GO) >> 31 == 0);
        }
    }

    pub(super) fn notice_new(&mut self, eid: u8, own: bool, p: Pkt) {
        if !own {
            return;
        }
        let b = &self.card.pkt[p.at..p.end];
        match eid {
            RESERVED => {
                // Radio concessa: numero della richiesta, e quale radio la serve.
                if le16(b, 4) == Some(0) && b.get(9) == Some(&self.token) && b.get(18).is_some() {
                    self.band = b[18];
                    self.session = Some(self.card.hw.now_us());
                }
            }
            LOST_NEW => {
                if let Some(j) = &mut self.join {
                    j.up = false;
                }
            }
            SCAN_DONE_NEW => {
                // Campi: 0 dice che è finita (gli altri raccontano i canali).
                let mut f = b.get(4..).unwrap_or(&[]);
                while let (Some(tag), Some(len)) = (le16(f, 0), le16(f, 2)) {
                    self.scan_done |= tag == 0;
                    f = f.get(len.max(4) as usize..).unwrap_or(&[]);
                }
            }
            CRASH_NEW => self.card.dead = true,
            _ => {}
        }
    }

    pub(super) fn head_new(&self, end: usize) -> Option<Head> {
        let p = &self.card.pkt[..end];
        let (d1, d2, d3, d4) = (le32(p, 4)?, le32(p, 8)?, le32(p, 12)?, le32(p, 16)?);
        let ether = d2 >> 7 & 1 != 0;
        // Firma o codice di controllo sbagliati; pacchetti riuniti rovinati, trama troppo lunga, traduzione
        // fallita, frammento; cifrario diverso da quello atteso.
        let odd = d1 & (1 << 23 | 1 << 24) != 0;
        if d1 & (0b11 << 25) != 0 || d3 & 1 << 24 != 0 || d2 & (0b111 << 23 | 1 << 27) != 0 || ether && odd {
            return None;
        }
        let cipher = d2 >> 16 & 0x1f;
        let secure = cipher != 0 && !odd;
        if secure && cipher != CCMP {
            return None;
        }
        // I gruppi di informazioni presenti, in fila dopo la descrizione.
        let mut at = 32;
        let mut group = |bit: u32, len: usize| {
            let here = d1 >> bit & 1 != 0;
            at += if here { len } else { 0 };
            here.then_some(at - len * here as usize)
        };
        let (head, number) = (group(19, 16), group(16, 16));
        group(17, 16);
        let signal = group(18, 16);
        if signal.is_some() {
            group(20, 96);
        }
        at += 2 * (d2 >> 13 & 7) as usize;
        let level = signal.and_then(|s| le32(p, s + 12));
        Some(Head { at, level, channel: (d3 >> 8) as u8, place: d4 as u8 & 3, slot: (d1 >> 21 & 3) as u8, head, number, ether, secure })
    }

    /// Dice al firmware tutto della rete in uso.
    pub(super) fn network_new(&mut self, phase: Phase) -> Result<(), Error> {
        let Some(j) = &self.join else { return Ok(()) };
        let m = c3::network(&Self::net(j, self.beat), self.mac, self.band, phase, self.streams);
        self.ask(id::NETWORK, &m).map(|_| ())
    }

    /// L'AP a cui ci si presenta.
    pub(super) fn meet_new(&mut self) -> Result<(), Error> {
        self.network_new(Phase::Meet)?;
        let Some(j) = &self.join else { return Ok(()) };
        let peer = c3::station(&Self::net(j, None));
        self.ask(id::STATION, &peer).map(|_| ())
    }

    /// Dopo la risposta di associazione: la rete e l'AP con tutto quello che sanno fare.
    pub(super) fn associate_new(&mut self) -> Result<(), Error> {
        let Some(j) = &self.join else { return Ok(()) };
        let n = Self::net(j, self.beat);
        let (channel, plan) = (j.bss.channel, j.plan);
        let (peer, watch) = (c3::station(&n), c3::watch(Some(&n)));
        let (center, width) = if plan.mode == Mode::Legacy { (channel, 20) } else { (plan.center, plan.width) };
        let place = c3::place(channel, center, width, self.streams);
        self.network_new(Phase::In { secure: false })?;
        self.ask(id::NETWORK, &place)?;
        self.clear_row(PEER);
        self.ask(id::STATION, &peer)?;
        self.ask(id::STATION, &c3::station_translate())?;
        self.ask(id::STATION, &c3::station_all())?;
        self.ask(id::NETWORK, &watch)?;
        // Dei beacon si occupa il firmware: gli altri non arrivano più fin qui.
        self.ask(i3::BAND, &c3::rx_filter(1, 0, 1 << 11, 1))?;
        self.ask(i3::EDCA, &c3::edca(true))?;
        self.free()
    }

    /// Riporta la scheda a stazione senza rete.
    pub(super) fn unlink_new(&mut self) -> Result<(), Error> {
        self.ask(id::STATION, &c3::station_gone())?;
        self.network_new(Phase::Out)?;
        self.ask(id::STATION, &c3::station_all())?;
        self.ask(id::NETWORK, &c3::watch(None))?;
        self.ask(i3::BAND, &c3::rx_filter(1, 0, 1 << 11, 2))?;
        self.ask(id::NETWORK, &c3::slot(false))?;
        self.ask(i3::EDCA, &c3::edca(false)).map(|_| ())
    }
}
