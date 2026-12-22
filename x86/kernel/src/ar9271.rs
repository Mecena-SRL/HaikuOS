//! Chiavetta Wi-Fi Atheros AR9271 (driver Linux ath9k_htc) su xHCI: riconoscimento, endpoint,
//! firmware aperto `htc_9271-1.4.0.fw` dalla sandbox firmware (`fwbox`), avvio HTC e versione
//! del firmware via WMI, accensione del chip ed EEPROM (`haiku_wifi::ar9271`). Protocollo in
//! `haiku_wifi::htc` (sans-io, provato con vettori). Reset, sintonia, calibrazione e avvio
//! della ricezione da `haiku_wifi::ar9271`; interfaccia e nodo sul firmware, trasmissione;
//! all'avvio scansione attiva dei canali 1-13 (sonda e 100 ms ciascuno) e reti viste a schermo;
//! `connect` si collega a una rete aperta, WPA2 o WPA3 (`haiku_wifi::mac::Link`). Collegata, la chiavetta è
//! una scheda della rete unica (`nic.rs`): i dati passano da `haiku_wifi::traffic`. Se la rete cade o la
//! chiavetta torna, ci si ricollega da soli. Mai provato su una chiavetta vera.
//!
//! Chi la usa: scansione e collegamento dal ciclo principale (core 0), i dati da qualunque core col lock
//! della rete. `own` la toglie alla rete finché il ciclo principale la tiene.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::{Range, RangeInclusive};
use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_wifi::ar9271 as ar;
use haiku_wifi::htc::{self, Htc, Wmi, WmiIn};
use haiku_wifi::mac::{parse_bss, probe_request, Bss, Fail, Link, Scan, Step};
use haiku_wifi::traffic::{Got, Traffic};

use crate::blkdev::Dma;
use crate::console::puts;
use crate::nic::{self, Port};
use crate::timer::now_us;
use crate::usbradio::Radio;
use crate::xhci::{Dev, Hc, Ring, RING};

pub const DRIVER: &str = "wifi-ar9271";
const FW: &str = "htc_9271-1.4.0.fw";
/// Pipe nell'ordine degli anelli: TX, RX, REG_IN, REG_OUT.
const PIPES: [u8; 4] = [htc::PIPE_TX, htc::PIPE_RX, htc::PIPE_REG_IN, htc::PIPE_REG_OUT];
const REG_IN: usize = 2;
const REG_OUT: usize = 3;
/// Buffer: uscita a 0, ingresso a 4 KB.
const IN_BUF: usize = 4096;
/// Pipe TX e RX: anelli 0 e 1, coi loro buffer (come ath9k_htc: 8 trasferimenti da 16 KB in ricezione).
const TX: usize = 0;
const RX: usize = 1;
const N_TX: usize = 8;
const TX_LEN: usize = 2048;
const N_RX: usize = 8;
const RX_LEN: usize = 16384;
/// Trama 802.11 più lunga (non aggregata), e spazio per una nostra.
const FRAME: usize = 2400;
const SCRATCH: usize = FRAME + 1696;

pub struct Ar9271 {
    usb: Radio,
    rings: [Ring; 4],
    _ring_mem: Dma,
    bufs: Dma,
    /// Lettura di REG_IN in volo (TRB), se c'è.
    in_trb: Option<u64>,
    tx_mem: Dma,
    /// Invii in volo, in ordine, e il prossimo buffer.
    flying: VecDeque<u64>,
    tx_next: usize,
    rx_mem: Dma,
    /// Ricezioni in volo (TRB per buffer) e la prossima a finire; `None` finché non si ascolta.
    rx_trb: [u64; N_RX],
    rx_at: Option<usize>,
    /// Flusso ricevuto e non ancora letto, da `at`: un pacchetto può stare a cavallo di due trasferimenti.
    acc: Vec<u8>,
    at: usize,
    /// Trama in lavorazione e risposta.
    tmp: Vec<u8>,
    pub htc: Htc,
    pub wmi: Wmi,
    /// Numero di sequenza 802.11 delle trame mandate.
    seq: u16,
    /// Chip ed EEPROM, dopo `ar::init`.
    info: Option<ar::Info>,
    /// Il firmware ha il nodo dell'AP.
    node: bool,
    /// Rete collegata.
    traffic: Option<Traffic>,
}

/// Endpoint delle quattro pipe dalla configurazione: (indirizzo, tipo xHCI, pacchetto, intervallo).
fn endpoints(cfg: &[u8]) -> Option<[(u8, u32, u32, u32); 4]> {
    let mut eps = [(0u8, 0u32, 0u32, 0u32); 4];
    let mut i = 0;
    while i + 2 <= cfg.len() {
        let len = cfg[i] as usize;
        if len < 2 || i + len > cfg.len() {
            break;
        }
        let x = &cfg[i..i + len];
        if x[1] == 5 && len >= 7 {
            if let Some(k) = PIPES.iter().position(|&p| p == x[2]) {
                let kind = (x[3] & 3) as u32 + if x[2] & 0x80 != 0 { 4 } else { 0 };
                let interval = if x[3] & 3 == 3 { crate::xhci::interval(true, x[6]) } else { 0 };
                eps[k] = (x[2], kind, (u16::from_le_bytes([x[4], x[5]]) & 0x7FF) as u32, interval);
            }
        }
        i += len;
    }
    eps.iter().all(|e| e.0 != 0).then_some(eps)
}

/// Registri del chip via WMI (letture e scritture con risposta).
impl ar::Regs for Ar9271 {
    fn read(&mut self, reg: u32) -> Option<u32> {
        let mut out = [0u8; 64];
        let built = self.wmi.reg_read(&mut out, self.htc.ep[htc::SVC_WMI], &[reg]);
        let (msg, m) = self.call(&out, built)?;
        let Some(WmiIn::Reply { body, .. }) = htc::wmi_parse(&msg[..m]) else { return None };
        let v = htc::reg_values(body).next();
        v
    }

    fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        // Un comando porta 32 scritture: la tabella di potenza ne ha di più.
        for w in w.chunks(32) {
            let mut out = [0u8; 320];
            let built = self.wmi.reg_write(&mut out, self.htc.ep[htc::SVC_WMI], w);
            self.call(&out, built)?;
        }
        Some(())
    }

    fn delay_us(&mut self, us: u32) {
        let end = now_us() + us as u64;
        while now_us() < end {
            core::hint::spin_loop();
        }
    }

    fn wmi(&mut self, cmd: u16, body: &[u8]) -> Option<()> {
        self.wmi_cmd(cmd, body)
    }
}

impl Ar9271 {
    /// Messaggio al firmware su REG_OUT.
    fn send(&mut self, m: &[u8]) -> Option<()> {
        // SAFETY: `bufs` è nostro, 8 KB; `m` sta nella metà d'uscita.
        unsafe { copy_nonoverlapping(m.as_ptr(), self.bufs.phys as *mut u8, m.len().min(IN_BUF)) };
        (self.usb.xfer(&mut self.rings[REG_OUT], PIPES[REG_OUT], self.bufs.phys, m.len(), 500_000)? == m.len()).then_some(())
    }

    /// Un messaggio da REG_IN (al più 64 byte) entro l'istante `end`, copiato in `out`.
    fn recv(&mut self, out: &mut [u8; 64], end: u64) -> Option<usize> {
        let trb = match self.in_trb {
            Some(t) => t,
            None => {
                let t = self.usb.push(&mut self.rings[REG_IN], PIPES[REG_IN], self.bufs.phys + IN_BUF as u64, 64);
                *self.in_trb.insert(t)
            }
        };
        let n = self.usb.wait(trb, 64, end)?;
        self.in_trb = None;
        // SAFETY: il controller ha scritto `n` ≤ 64 byte nella metà d'ingresso.
        unsafe { copy_nonoverlapping((self.bufs.phys as usize + IN_BUF) as *const u8, out.as_mut_ptr(), n) };
        Some(n)
    }

    /// Firmware nella RAM della chiavetta (richieste di controllo), poi avvio HTC fino a SETUP DONE.
    fn start(&mut self, fw: &[u8]) -> Result<(), &'static str> {
        for (req, value, part) in htc::firmware_steps(fw) {
            self.usb.control(0x40, req, value, part).ok_or("firmware rifiutato")?;
        }
        let (mut msg, mut out) = ([0u8; 64], [0u8; 64]);
        // Il firmware parte e manda READY; poi un CONNECT per servizio.
        while !self.htc.done() {
            let n = self.recv(&mut msg, now_us() + 2_000_000).ok_or("HTC: nessuna risposta")?;
            match self.htc.receive(&msg[..n], &mut out) {
                Ok(Some(m)) => self.send(&out[..m]).ok_or("HTC: invio fallito")?,
                Ok(None) => {}
                Err(_) => return Err("HTC: risposta inattesa"),
            }
        }
        Ok(())
    }

    /// Comando WMI già scritto in `out` (byte, numero) e risposta con lo stesso numero.
    fn call(&mut self, out: &[u8], built: Option<(usize, u16)>) -> Option<([u8; 64], usize)> {
        let (n, seq) = built?;
        self.send(&out[..n])?;
        let mut msg = [0u8; 64];
        // In mezzo arrivano gli esiti delle trame mandate.
        let end = now_us() + 500_000;
        while let Some(m) = self.recv(&mut msg, end) {
            if matches!(htc::wmi_parse(&msg[..m]), Some(WmiIn::Reply { seq: s, .. }) if s == seq) {
                return Some((msg, m));
            }
        }
        self.usb.fail();
        None
    }

    /// Versione del firmware (WMI GET_FW_VERSION): (maggiore, minore).
    fn fw_version(&mut self) -> Option<(u16, u16)> {
        let mut out = [0u8; 64];
        let built = self.wmi.command(&mut out, self.htc.ep[htc::SVC_WMI], htc::WMI_GET_FW_VERSION, &[]);
        let (msg, m) = self.call(&out, built)?;
        let Some(WmiIn::Reply { body, .. }) = htc::wmi_parse(&msg[..m]) else { return None };
        Some((u16::from_be_bytes([*body.first()?, *body.get(1)?]), u16::from_be_bytes([*body.get(2)?, *body.get(3)?])))
    }

    /// Comando WMI con risposta di cui basta l'arrivo.
    fn wmi_cmd(&mut self, cmd: u16, body: &[u8]) -> Option<()> {
        let mut out = [0u8; 128]; // la tabella delle velocità è di 72 byte
        let built = self.wmi.command(&mut out, self.htc.ep[htc::SVC_WMI], cmd, body);
        self.call(&out, built).map(|_| ())
    }

    /// Avvio della ricezione dopo il reset (`ath9k_htc_start`), filtro da scansione.
    fn start_rx(&mut self) -> Option<()> {
        self.wmi_cmd(ar::rx::WMI_SET_MODE, &ar::rx::MODE_11NG)?;
        self.wmi_cmd(ar::rx::WMI_ATH_INIT, &[])?;
        self.wmi_cmd(ar::rx::WMI_START_RECV, &[])?;
        ar::rx::start(self, ar::rx::FILTER_SCAN).ok()?;
        self.wmi_cmd(ar::rx::WMI_TARGET_IC_UPDATE, &ar::rx::CAP_TARGET)
    }

    /// Ascolta per `ms` millisecondi: trame buone e reti (beacon e risposte) in `nets`.
    fn listen(&mut self, ms: u64, nets: &mut Scan<8>) -> usize {
        let (mut good, end) = (0, now_us() + ms * 1000);
        let mut f = core::mem::take(&mut self.tmp);
        while now_us() < end {
            let Some((n, rssi)) = self.rx_frame(&mut f, end) else { break };
            good += (n > 0) as usize;
            if let Some(b) = parse_bss(&f[..n], rssi) {
                nets.add(b);
            }
        }
        self.tmp = f;
        good
    }

    /// Prossimo pacchetto della pipe RX entro l'istante `end`: dove sta in `acc`.
    fn rx_packet(&mut self, end: u64) -> Option<Range<usize>> {
        loop {
            if let Some(r) = htc::rx_next(&self.acc, &mut self.at) {
                return Some(r);
            }
            if self.rx_at.is_none() {
                (0..N_RX).for_each(|k| self.rx_give(k));
            }
            let k = *self.rx_at.get_or_insert(0);
            let n = self.usb.wait(self.rx_trb[k], RX_LEN, end)?;
            let read = self.at.min(self.acc.len());
            self.acc.drain(..read);
            self.at -= read;
            // SAFETY: buffer `k`, finito di scrivere dal controller e non ancora ridato.
            self.acc.extend_from_slice(unsafe { core::slice::from_raw_parts((self.rx_mem.phys as usize + k * RX_LEN) as *const u8, n) });
            self.rx_give(k);
            self.rx_at = Some((k + 1) % N_RX);
        }
    }

    /// Il buffer di ricezione `k` torna al controller.
    fn rx_give(&mut self, k: usize) {
        self.rx_trb[k] = self.usb.push(&mut self.rings[RX], htc::PIPE_RX, self.rx_mem.phys + (k * RX_LEN) as u64, RX_LEN);
    }

    /// Prossima trama entro l'istante `end`, copiata in `f`: lunghezza (0 se rovinata) e segnale.
    fn rx_frame(&mut self, f: &mut [u8], end: u64) -> Option<(usize, i8)> {
        let r = self.rx_packet(end)?;
        let x = ar::rx::frame(&self.acc[r]).filter(|x| x.good());
        Some(x.and_then(|x| Some((x.unpad(&mut f[..FRAME])?, x.rssi))).unwrap_or((0, 0)))
    }

    /// Collegamento alla rete `ssid` (aperta, WPA2 o WPA3) trovata sui canali `on`: nodo dell'AP,
    /// autenticazione, associazione e chiavi (`mac::Link`) in al più `us`, poi BSSID e filtro da stazione
    /// nel MAC. Lascia la rete di prima.
    fn connect(&mut self, ssid: &[u8], password: &[u8], on: RangeInclusive<u8>, us: u64) -> Result<Bss, &'static str> {
        self.leave();
        let r = self.join(ssid, password, on, us);
        if r.is_err() {
            self.leave();
        }
        r
    }

    fn join(&mut self, ssid: &[u8], password: &[u8], on: RangeInclusive<u8>, us: u64) -> Result<Bss, &'static str> {
        let info = self.info.ok_or("radio spenta")?;
        let (_, nets) = self.scan(&info, on);
        let bss = *nets.iter().find(|b| b.ssid() == ssid && ar::chan::CHANNELS.contains(&b.channel)).ok_or("rete non trovata")?;
        ar::chan::set(self, &info, ar::chan::chan(bss.channel), ar::rx::FILTER_SCAN, None).map_err(|_| "canale rifiutato")?;
        ar::tx::add_ap(self, bss.bssid).map_err(|_| "nodo dell'AP rifiutato")?;
        self.node = true;
        let mut rnd = [0u8; 96];
        for c in rnd.chunks_mut(32) {
            c.copy_from_slice(&crate::rng::bytes32());
        }
        let mut out = [0u8; 1024];
        let (mut link, first) = Link::start(bss, info.mac, password, rnd, &mut out).map_err(|_| "sicurezza non supportata")?;
        let mut f = alloc::vec![0u8; FRAME];
        let (mut step, end) = (first, now_us() + us);
        // Trama di gestione senza risposta (lunghezza) e quando ripeterla: la radio ne perde.
        let mut again = (0, 0);
        loop {
            match step {
                Step::Send(n) | Step::Group { send: n, .. } => {
                    self.tx(ar::tx::NODE_AP, &out[..n]);
                    again = (if out[0] & 0x0c == 0 { n } else { 0 }, now_us() + 300_000);
                }
                Step::Up { send, tk, gtk } => {
                    if send > 0 {
                        self.tx(ar::tx::NODE_AP, &out[..send]);
                    }
                    let (b, aid) = link.bss();
                    ar::chan::join(self, b.bssid, aid).map_err(|_| "registri rifiutati")?;
                    self.traffic = Some(Traffic::new(link, tk, gtk, now_us() / 1000));
                    return Ok(b);
                }
                Step::Down(Fail::Password) => return Err(PASSWORD),
                Step::Down(Fail::Refused(_)) => return Err("rifiutato dall'AP"),
                Step::Down(Fail::Unsupported) => return Err("sicurezza non supportata"),
                Step::Nothing => {}
            }
            if now_us() > end || self.usb.dead() {
                return Err(if link.keying() { "l'AP non dà le chiavi: forse la password è sbagliata" } else { "nessuna risposta dall'AP" });
            }
            if again.0 > 0 && now_us() > again.1 {
                self.tx(ar::tx::NODE_AP, &out[..again.0]);
                again.1 = now_us() + 300_000;
            }
            step = match self.rx_frame(&mut f, now_us() + 50_000) {
                Some((n, _)) => link.receive(&f[..n], &mut out),
                None => Step::Nothing,
            };
        }
    }

    /// Saluta l'AP, se c'è, e toglie il suo nodo dal firmware.
    fn leave(&mut self) {
        LOST.store(false, Ordering::Relaxed);
        if let Some(mut t) = self.traffic.take() {
            let mut out = [0u8; 64];
            if let Some(n) = t.bye(&mut out) {
                self.tx(ar::tx::NODE_AP, &out[..n]);
                self.sent();
            }
        }
        if core::mem::take(&mut self.node) {
            let _ = ar::tx::remove_ap(self);
        }
    }

    /// Aspetta che le trame mandate escano: un cambio di canale butta quelle in coda.
    fn sent(&mut self) {
        let end = now_us() + 20_000;
        while !self.landed() && !self.usb.dead() && now_us() < end {
            core::hint::spin_loop();
        }
        ar::Regs::delay_us(self, 5_000);
    }

    /// Toglie dagli invii in volo quelli finiti; vero se non ne resta.
    fn landed(&mut self) -> bool {
        while let Some(&t) = self.flying.front() {
            if self.usb.poll(t, 0).is_none() {
                return false;
            }
            self.flying.pop_front();
        }
        true
    }

    /// Trama 802.11 `f` verso il nodo `node` sulla pipe TX (intestazioni di `ar::tx::frame`).
    fn tx(&mut self, node: u8, f: &[u8]) -> Option<()> {
        let end = now_us() + 5_000;
        while !self.landed() && self.flying.len() == N_TX {
            if self.usb.dead() || now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
        let at = self.tx_mem.phys + (self.tx_next * TX_LEN) as u64;
        // SAFETY: buffer d'invio libero: il suo trasferimento è finito.
        let out = unsafe { &mut *(at as usize as *mut [u8; TX_LEN]) };
        let n = ar::tx::frame(out, self.htc.ep[htc::SVC_MGMT], self.htc.ep[htc::SVC_DATA_BE], node, f)?;
        self.tx_next = (self.tx_next + 1) % N_TX;
        let trb = self.usb.push(&mut self.rings[TX], htc::PIPE_TX, at, n);
        self.flying.push_back(trb);
        Some(())
    }

    /// Trama Ethernet dalla rete unica.
    fn send_eth(&mut self, eth: &[u8]) -> bool {
        let mut tmp = core::mem::take(&mut self.tmp);
        let n = self.traffic.as_mut().and_then(|t| t.send(eth, &mut tmp));
        let r = n.and_then(|n| self.tx(ar::tx::NODE_AP, &tmp[..n]));
        self.tmp = tmp;
        r.is_some()
    }

    /// Prossima trama Ethernet per la rete unica, senza aspettare. Qui si tiene vivo anche il collegamento.
    fn recv_eth(&mut self, eth: &mut [u8]) -> Option<usize> {
        let mut tmp = core::mem::take(&mut self.tmp);
        let r = self.recv_with(&mut tmp, eth);
        self.tmp = tmp;
        r
    }

    fn recv_with(&mut self, tmp: &mut [u8], eth: &mut [u8]) -> Option<usize> {
        let (f, out) = tmp.split_at_mut(FRAME);
        let now = now_us() / 1000;
        loop {
            let (got, more) = match self.rx_frame(f, 0) {
                Some((n, _)) => (self.traffic.as_mut()?.receive(&mut f[..n], eth, out, now), true),
                None => {
                    // Esiti delle trame mandate: il firmware vuole che si leggano.
                    let mut m = [0u8; 64];
                    while self.recv(&mut m, 0).is_some() {}
                    (if self.usb.dead() { Got::Down } else { self.traffic.as_mut()?.tick(now, out) }, false)
                }
            };
            match got {
                Got::Ethernet(n) => return Some(n),
                Got::Send(n) => {
                    self.tx(ar::tx::NODE_AP, &out[..n]);
                }
                Got::Down => {
                    self.traffic = None;
                    LOST.store(true, Ordering::Relaxed);
                    return None;
                }
                Got::Nothing => {}
            }
            if !more {
                return None;
            }
        }
    }

    fn next_seq(&mut self) -> u16 {
        self.seq = (self.seq + 1) & 0xfff;
        self.seq
    }

    /// Scansione attiva: su ogni canale di `on` una sonda a tutti e 100 ms di ascolto; le 8 reti più forti.
    /// Se si è collegati, l'AP tiene da parte le trame finché la radio non torna sul suo canale.
    fn scan(&mut self, info: &ar::Info, on: RangeInclusive<u8>) -> (usize, Scan<8>) {
        let (mut good, mut nets) = (0, Scan::default());
        self.away(true);
        for ch in on {
            if self.usb.dead() {
                break;
            }
            if ar::chan::set(self, info, ar::chan::chan(ch), ar::rx::FILTER_SCAN, None).is_err() {
                puts(&format!("[wifi] AR9271: canale {} rifiutato\n", ch));
                continue;
            }
            let mut p = [0u8; 64];
            let seq = self.next_seq();
            if let Some(n) = probe_request(&mut p, info.mac, b"", seq) {
                self.tx(ar::tx::NODE_OWN, &p[..n]);
            }
            good += self.listen(100, &mut nets);
        }
        if let Some((b, aid)) = self.traffic.as_ref().map(|t| t.link().bss()) {
            let _ = ar::chan::set(self, info, ar::chan::chan(b.channel), ar::rx::FILTER_STA, Some((b.bssid, aid)));
            self.away(false);
        }
        (good, nets)
    }

    /// Avvisa l'AP che la radio va via o è tornata.
    fn away(&mut self, away: bool) {
        let Some(t) = &mut self.traffic else { return };
        t.back(now_us() / 1000);
        let mut out = [0u8; 24];
        t.away(away, &mut out);
        self.tx(ar::tx::NODE_AP, &out);
        if away {
            self.sent();
        }
    }

    /// Endpoint configurati e memoria della chiavetta `d`.
    fn open(host: usize, d: Dev, cfg: &[u8]) -> Result<Ar9271, &'static str> {
        let parts = endpoints(cfg).and_then(|e| Some((e, Dma::new(2)?, Dma::new(1)?, Dma::new(2)?, Dma::new(5)?)));
        let Some((eps, ring_mem, bufs, tx_mem, rx_mem)) = parts else {
            crate::usbhid::hc(host, |hc| hc.disable(d));
            return Err("endpoint o memoria mancanti");
        };
        // Quattro anelli da 4 KB (`RING` TRB da 16 byte) nella stessa memoria.
        let at = |k: usize| ring_mem.phys + (k * RING * 16) as u64;
        let rings = core::array::from_fn(|k| Ring::new(at(k) as usize));
        let list: [_; 4] = core::array::from_fn(|k| (eps[k].0, eps[k].1, eps[k].2, eps[k].3, at(k)));
        let usb = Radio::open(host, d, cfg[5], &list)?;
        Ok(Ar9271 {
            usb,
            rings,
            _ring_mem: ring_mem,
            bufs,
            in_trb: None,
            tx_mem,
            flying: VecDeque::with_capacity(N_TX),
            tx_next: 0,
            rx_mem,
            rx_trb: [0; N_RX],
            rx_at: None,
            acc: Vec::with_capacity(2 * RX_LEN),
            at: 0,
            tmp: alloc::vec![0; SCRATCH],
            htc: Htc::default(),
            wmi: Wmi::default(),
            seq: 0,
            info: None,
            node: false,
            traffic: None,
        })
    }

    /// Firmware, chip, radio e ricezione; con `scan` anche la prima scansione, stampata.
    fn up(&mut self, scan: bool) -> Result<(), String> {
        let fw = crate::fwbox::get(DRIVER, FW).map_err(|e| format!("firmware {}", e))?;
        self.start(fw)?;
        let v = self.fw_version().map_or(String::from("?"), |(x, y)| format!("{}.{}", x, y));
        puts(&format!("[ok] wifi AR9271: firmware {} avviato, HTC pronto ({} crediti)\n", v, self.htc.credits));
        let i = ar::init(self).map_err(|e| format!("radio: {:?}", e))?;
        self.info = Some(i);
        let m = i.mac;
        puts(&format!(
            "[ok] wifi AR9271: chip {:x} rev {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, dominio {:#x}\n",
            i.version, i.revision, m[0], m[1], m[2], m[3], m[4], m[5], i.reg_domain
        ));
        // Canale 6 (2437 MHz, 20 MHz): il primo reset passa dal reset della radio.
        let ch = ar::reset::Chan { mhz: 2437, ht40: None };
        self.wmi_cmd(ar::rx::WMI_FLUSH_RECV, &[]);
        let r = ar::reset::start(self, &i, ch, true).and_then(|s| ar::reset::tune(self, &i, ch, s));
        r.map_err(|e| format!("reset: {:?}", e))?;
        puts("[ok] wifi AR9271: chip resettato, radio calibrata sul canale 6\n");
        self.start_rx().ok_or("avvio della ricezione rifiutato")?;
        ar::tx::attach(self, i.mac).map_err(|_| "interfaccia sul firmware rifiutata")?;
        if scan {
            let (good, nets) = self.scan(&i, ar::chan::CHANNELS);
            puts(&format!("[ok] wifi AR9271: scansione dei canali 1-13, {} trame, {} reti\n", good, nets.iter().count()));
            for b in nets.iter() {
                let name = core::str::from_utf8(b.ssid()).unwrap_or("?");
                puts(&format!("[wifi]   {} canale {} ({} dBm)\n", name, b.channel, b.rssi));
            }
        }
        Ok(())
    }

    /// Il firmware torna da caricare: al prossimo avvio la chiavetta lo aspetta (`ath9k_hif_usb_reboot`).
    fn reboot(&mut self) {
        self.send(&[0xFF; 4]);
    }
}

static mut DEV: Option<Ar9271> = None;

/// La tiene il ciclo principale: per la rete è come se non ci fosse.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Collegamento caduto, visto da chi porta i dati.
static LOST: AtomicBool = AtomicBool::new(false);

const PASSWORD: &str = "password sbagliata";

fn dev() -> &'static mut Option<Ar9271> {
    // SAFETY: arriva, se ne va e si comanda solo dal core 0; la rete la usa col suo lock, e solo se `BUSY` è
    // falso (vedi `own`).
    unsafe { &mut *core::ptr::addr_of_mut!(DEV) }
}

/// Il ciclo principale prende la chiavetta: chi porta i dati ha finito (il lock) e non ricomincia.
fn own<R>(f: impl FnOnce(&mut Ar9271) -> R) -> Option<R> {
    nic::locked(|| BUSY.store(true, Ordering::SeqCst));
    let r = dev().as_mut().map(f);
    BUSY.store(false, Ordering::SeqCst);
    r
}

/// La chiavetta nel registro della rete.
struct WifiPort([u8; 6]);

impl WifiPort {
    fn dev(&self) -> Option<&'static mut Ar9271> {
        if BUSY.load(Ordering::SeqCst) {
            return None;
        }
        dev().as_mut().filter(|a| a.traffic.is_some())
    }
}

impl Port for WifiPort {
    fn name(&self) -> &'static str {
        "ar9271"
    }
    fn mac(&self) -> [u8; 6] {
        self.0
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.dev().is_some_and(|a| a.send_eth(frame))
    }
    fn rx(&mut self, out: &mut [u8; haiku_net::MTU], _: u64) -> Option<usize> {
        self.dev()?.recv_eth(out)
    }
}

/// La rete scelta, da ritrovare se cade o se la chiavetta torna. Solo dal core 0.
struct Home {
    ssid: Vec<u8>,
    password: Vec<u8>,
    channel: u8,
    linked: bool,
    /// Posto nel registro della rete (dal primo collegamento), e se ora lì c'è una scheda.
    iface: Option<usize>,
    up: bool,
    /// Tentativi di ricollegarsi e quando il prossimo.
    tries: u32,
    at: u64,
    /// Ritorni riusciti.
    back: u32,
}

static mut HOME: Home = Home { ssid: Vec::new(), password: Vec::new(), channel: 0, linked: false, iface: None, up: false, tries: 0, at: 0, back: 0 };

fn home() -> &'static mut Home {
    // SAFETY: solo dal core 0, dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(HOME) }
}

/// Dopo tanti tentativi (3-4 minuti) si smette: la rete si sceglie di nuovo a mano.
const TRIES: u32 = 12;

impl Home {
    /// Collegati a `b`: la scheda entra nel registro. `same`: è la rete di prima, appena caduta: indirizzo e
    /// connessioni restano.
    fn enter(&mut self, b: &Bss, same: bool) {
        (self.channel, self.linked, self.tries) = (b.channel, true, 0);
        let Some(mac) = dev().as_ref().and_then(|a| a.info).map(|i| i.mac) else { return };
        match self.iface {
            Some(_) if self.up && same => {}
            Some(i) => nic::replace(i, Box::new(WifiPort(mac))),
            None => self.iface = Some(nic::add(Box::new(WifiPort(mac)))),
        }
        self.up = true;
    }

    /// Niente rete: la scheda resta nel registro senza indirizzo.
    fn out(&mut self) {
        self.linked = false;
        if let Some(i) = self.iface.filter(|_| core::mem::take(&mut self.up)) {
            nic::gone(i);
        }
    }

    fn retry(&mut self, us: u64) {
        (self.tries, self.at) = (0, now_us() + us);
    }
}

/// Dal ciclo principale: ritrova la rete scelta se il collegamento è caduto o la chiavetta è tornata. Cerca
/// sul canale di prima (circa 0,2 s), ogni quattro tentativi su tutti.
pub fn tick() {
    let h = home();
    if LOST.swap(false, Ordering::Relaxed) {
        puts("[wifi] AR9271: collegamento caduto\n");
        h.linked = false;
        h.retry(0);
    }
    if h.linked || h.ssid.is_empty() || h.tries >= TRIES || now_us() < h.at || dev().is_none() {
        return;
    }
    let on = if h.tries % 4 == 3 { ar::chan::CHANNELS } else { h.channel..=h.channel };
    match own(|a| a.connect(&h.ssid, &h.password, on, 1_500_000)) {
        Some(Ok(b)) => {
            h.enter(&b, true);
            h.back += 1;
            puts(&format!("[ok] wifi AR9271: di nuovo collegata a {}\n", core::str::from_utf8(b.ssid()).unwrap_or("?")));
        }
        Some(Err(e)) => {
            h.out();
            h.tries = if e == PASSWORD { TRIES } else { h.tries + 1 };
            h.at = now_us() + (1u64 << h.tries.min(5)).min(30) * 1_000_000;
            if h.tries >= TRIES {
                puts(&format!("[wifi] AR9271: la rete non torna ({e})\n"));
            }
        }
        None => {}
    }
}

/// È una chiavetta AR9271?
pub fn is(vendor: u16, product: u16) -> bool {
    htc::USB_IDS.contains(&(vendor, product))
}

/// Avvia la chiavetta trovata da `usbhid.rs`. `boot`: con la scansione, a macchina accesa la fa chi la
/// chiede (1,5 s). Se ne usa una: le altre si spengono.
pub fn start(host: usize, d: Dev, cfg: &[u8], boot: bool) {
    if dev().is_some() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts("[wifi] un'altra chiavetta è già accesa\n");
    }
    puts(&format!("[wifi] AR9271 alla porta {}\n", d.path));
    let r = Ar9271::open(host, d, cfg).map_err(String::from).and_then(|mut a| match a.up(boot) {
        Ok(()) => Ok(a),
        Err(e) => {
            a.usb.shut();
            Err(e)
        }
    });
    match r {
        Ok(a) => {
            nic::locked(|| *dev() = Some(a));
            home().retry(0);
        }
        Err(e) => puts(&format!("[wifi] AR9271 ferma: {}\n", e)),
    }
}

/// Il dispositivo `id` (`Radio::id`) non c'è più; `asleep`: c'è ancora, ma il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize, asleep: bool) {
    if let Some(mut a) = nic::locked(|| dev().take_if(|a| a.usb.id() == id)) {
        LOST.store(false, Ordering::Relaxed);
        home().out();
        if asleep {
            a.reboot();
        }
        a.usb.close(hc);
    }
}

/// Prima di riavviare il computer: la chiavetta resta alimentata.
pub fn halt() {
    // Senza il lock della rete: si riavvia anche da un guasto, con chissà chi che lo tiene.
    BUSY.store(true, Ordering::SeqCst);
    if let Some(a) = dev() {
        a.reboot();
    }
}

/// Collega la chiavetta alla rete `ssid` con `password` (vuota se aperta), scelta dalle Impostazioni o dal
/// Terminale. All'avvio non ci si collega da soli.
pub fn collega(ssid: &str, password: &str) -> Result<(), &'static str> {
    let h = home();
    match own(|a| a.connect(ssid.as_bytes(), password.as_bytes(), ar::chan::CHANNELS, 5_000_000)).ok_or("nessuna chiavetta")? {
        Ok(b) => {
            let same = h.ssid == ssid.as_bytes();
            (h.ssid, h.password) = (ssid.as_bytes().to_vec(), password.as_bytes().to_vec());
            h.enter(&b, same);
            puts(&format!("[ok] wifi AR9271: collegata a {} sul canale {}\n", ssid, b.channel));
            Ok(())
        }
        Err(e) => {
            // Quella di prima si è lasciata: ci si torna.
            h.out();
            h.retry(1_000_000);
            Err(e)
        }
    }
}

/// Scansione per Impostazioni › Rete: reti viste, dalla più forte (circa 1,5 s).
pub fn reti() -> Vec<haiku_desk::net::Rete> {
    use haiku_wifi::mac::Security;
    let Some(nets) = own(|a| a.info.map(|i| a.scan(&i, ar::chan::CHANNELS).1)).flatten() else { return Vec::new() };
    let h = home();
    let mut v: Vec<_> = nets
        .iter()
        .filter(|b| !b.ssid().is_empty())
        .map(|b| haiku_desk::net::Rete {
            nome: core::str::from_utf8(b.ssid()).unwrap_or("?").into(),
            canale: b.channel,
            segnale: b.rssi,
            protetta: !matches!(b.security, Security::Open),
            ok: !matches!(b.security, Security::Other),
            collegata: h.linked && h.ssid == b.ssid(),
        })
        .collect();
    v.sort_by(|x, y| y.segnale.cmp(&x.segnale));
    v
}

/// Prova in QEMU (`radio-test`, scripts/test-usb-radio.sh): tre reti (aperta, WPA2, WPA3), da ognuna 2 MB; poi
/// una caduta decisa dall'AP, lo stacco durante una scansione e il ritorno. Un passo per giro della scrivania.
pub fn test() {
    const NETS: [(&str, &str); 3] = [("Casa", ""), ("Officina", "segreta99"), ("Studio", "segreta99")];
    /// Passo, ritorni già visti, in attesa dell'indirizzo.
    static mut AT: (usize, u32, bool) = (0, 0, false);
    // SAFETY: solo dal ciclo della scrivania.
    let at = unsafe { &mut *core::ptr::addr_of_mut!(AT) };
    let h = home();
    let fetch = |what: &str| {
        let t = now_us();
        let n = crate::netio::fetch_test(home().iface.unwrap_or(usize::MAX), [10, 0, 2, 2], 8098);
        puts(&format!("[ok] prova wifi {what}: {n} byte giusti in {} ms\n", (now_us() - t) / 1000));
    };
    let leased = h.linked && h.iface.is_some_and(|i| nic::with(i, |x| x.link.lease.is_some()).unwrap_or(false));
    match at.0 {
        k @ 0..=2 if !at.2 && dev().is_some() => {
            if k == 0 {
                for r in reti() {
                    puts(&format!("[ok] prova wifi: {} canale {}\n", r.nome, r.canale));
                }
                puts(&format!("[ok] prova wifi: password sbagliata {:?}\n", collega("Officina", "sbagliata")));
            }
            let t = now_us();
            let r = collega(NETS[k].0, NETS[k].1);
            puts(&format!("[ok] prova wifi: {} {:?} in {} ms\n", NETS[k].0, r, (now_us() - t) / 1000));
            at.2 = true;
        }
        k @ 0..=2 if leased => {
            fetch(NETS[k].0);
            let here = reti().iter().any(|r| r.collegata && r.nome == NETS[k].0);
            fetch(if here { "dopo una scansione" } else { "SBAGLIATO" });
            *at = (k + 1, h.back, false);
        }
        3 if leased && h.back > at.1 => {
            fetch("dopo una caduta");
            for v in nic::fusion().iter().filter(|v| v.name == "ar9271") {
                puts(&format!("[ok] prova wifi: nella rete unica {:?} sana {}\n", v.medium, v.healthy));
            }
            // Staccata durante una scansione: non deve fermare la scrivania.
            let t = now_us();
            while own(|a| !a.usb.dead()) == Some(true) && now_us() < t + 10_000_000 {
                reti();
            }
            let t = now_us();
            puts(&format!("[ok] prova wifi: chiavetta ferma, {} reti in {} ms\n", reti().len(), (now_us() - t) / 1000));
            *at = (4, h.back, false);
        }
        4 if leased && h.back > at.1 => {
            fetch("dopo lo stacco");
            at.0 = 5;
        }
        _ => {}
    }
}
