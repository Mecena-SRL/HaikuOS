//! Chiavetta Wi-Fi Atheros AR9271 (driver Linux ath9k_htc) su xHCI: riconoscimento, endpoint,
//! firmware aperto `htc_9271-1.4.0.fw` dalla sandbox firmware (`fwbox`), avvio HTC e versione
//! del firmware via WMI, accensione del chip ed EEPROM (`haiku_wifi::ar9271`). Protocollo in
//! `haiku_wifi::htc` (sans-io, provato con vettori). Reset, sintonia, calibrazione e avvio
//! della ricezione da `haiku_wifi::ar9271`; interfaccia e nodo sul firmware, trasmissione;
//! all'avvio scansione attiva dei canali 1-13 (sonda e 100 ms ciascuno) e reti viste a schermo;
//! `connect` si collega a una rete aperta, WPA2 o WPA3 (`haiku_wifi::mac::Link`). Mai provato su una chiavetta vera.

use alloc::format;
use alloc::string::String;
use core::ptr::copy_nonoverlapping;

use haiku_wifi::ar9271 as ar;
use haiku_wifi::htc::{self, Htc, Wmi, WmiIn};
use haiku_wifi::mac::{parse_bss, probe_request, Bss, Fail, Link, Scan, Step};
use haiku_wifi::wpa::Gtk;

use crate::blkdev::Dma;
use crate::console::puts;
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
/// Pipe RX: anello 1, buffer proprio da 16 KB (`MAX_RX_BUF_SIZE` di ath9k_htc).
const RX: usize = 1;
const RX_LEN: usize = 16384;

pub struct Ar9271 {
    usb: Radio,
    rings: [Ring; 4],
    _ring_mem: Dma,
    bufs: Dma,
    rx_buf: Dma,
    /// Trasferimento RX in volo (TRB), se c'è.
    rx_trb: Option<u64>,
    pub htc: Htc,
    pub wmi: Wmi,
    /// Numero di sequenza 802.11 delle trame mandate.
    seq: u16,
    /// Chip ed EEPROM, dopo `ar::init`.
    info: Option<ar::Info>,
    /// Rete collegata e chiavi (coppia e gruppo; nessuna se aperta).
    pub joined: Option<(Link, Option<[u8; 16]>, Option<Gtk>)>,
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
        let end = crate::timer::now_us() + us as u64;
        while crate::timer::now_us() < end {
            core::hint::spin_loop();
        }
    }

    fn wmi(&mut self, cmd: u16, body: &[u8]) -> Option<()> {
        self.wmi_cmd(cmd, body)
    }
}

impl Ar9271 {
    /// Trasferimento su una pipe (`len` byte dal buffer d'uscita o nel buffer d'ingresso).
    fn xfer(&mut self, k: usize, len: usize, us: u64) -> Option<usize> {
        let at = self.bufs.phys + if PIPES[k] & 0x80 != 0 { IN_BUF as u64 } else { 0 };
        self.usb.xfer(&mut self.rings[k], PIPES[k], at, len, us)
    }

    fn send(&mut self, k: usize, m: &[u8]) -> Option<()> {
        // SAFETY: `bufs` è nostro, 8 KB; `m` sta nella metà d'uscita.
        unsafe { copy_nonoverlapping(m.as_ptr(), self.bufs.phys as *mut u8, m.len().min(IN_BUF)) };
        (self.xfer(k, m.len(), 500_000)? == m.len()).then_some(())
    }

    /// Un messaggio da REG_IN (al più 64 byte), copiato in `out`.
    fn recv(&mut self, out: &mut [u8; 64], us: u64) -> Option<usize> {
        let n = self.xfer(REG_IN, 64, us)?;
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
            let n = self.recv(&mut msg, 2_000_000).ok_or("HTC: nessuna risposta")?;
            match self.htc.receive(&msg[..n], &mut out) {
                Ok(Some(m)) => self.send(REG_OUT, &out[..m]).ok_or("HTC: invio fallito")?,
                Ok(None) => {}
                Err(_) => return Err("HTC: risposta inattesa"),
            }
        }
        Ok(())
    }

    /// Comando WMI già scritto in `out` (byte, numero) e risposta con lo stesso numero.
    fn call(&mut self, out: &[u8], built: Option<(usize, u16)>) -> Option<([u8; 64], usize)> {
        let (n, seq) = built?;
        self.send(REG_OUT, &out[..n])?;
        let mut msg = [0u8; 64];
        for _ in 0..4 {
            let m = self.recv(&mut msg, 500_000)?;
            if matches!(htc::wmi_parse(&msg[..m]), Some(WmiIn::Reply { seq: s, .. }) if s == seq) {
                return Some((msg, m));
            }
        }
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

    /// Ascolta la pipe RX per `ms` millisecondi: trame buone e reti (beacon e risposte) in
    /// `nets`. Un trasferimento resta sempre in volo nel buffer RX, che nessun altro usa.
    fn listen(&mut self, ms: u64, nets: &mut Scan<8>) -> usize {
        let (mut good, end) = (0, crate::timer::now_us() + ms * 1000);
        while let Some(n) = self.rx_once(end) {
            for p in htc::rx_stream(&self.rx_buf.bytes()[..n]) {
                let Some(f) = ar::rx::frame(p).filter(|f| f.status == 0) else { continue };
                good += 1;
                if let Some(b) = parse_bss(f.data, f.rssi) {
                    nets.add(b);
                }
            }
        }
        good
    }

    /// Un trasferimento dalla pipe RX entro l'istante `end` (µs): byte nel buffer RX,
    /// `None` a tempo scaduto o a chiavetta ferma.
    fn rx_once(&mut self, end: u64) -> Option<usize> {
        let trb = match self.rx_trb {
            Some(t) => t,
            None => {
                let t = self.usb.push(&mut self.rings[RX], htc::PIPE_RX, self.rx_buf.phys, RX_LEN);
                *self.rx_trb.insert(t)
            }
        };
        let n = self.usb.wait(trb, RX_LEN, end)?;
        self.rx_trb = None;
        Some(n)
    }

    /// Collegamento alla rete `ssid` (aperta, WPA2 o WPA3) trovata con la scansione: nodo
    /// dell'AP, autenticazione, associazione e chiavi (`mac::Link`), poi BSSID e filtro da
    /// stazione nel MAC. Al massimo 5 s.
    fn connect(&mut self, ssid: &[u8], password: &[u8]) -> Result<Bss, &'static str> {
        let info = self.info.ok_or("radio spenta")?;
        let (_, nets) = self.scan(&info);
        let bss = *nets.iter().find(|b| b.ssid() == ssid && ar::chan::CHANNELS.contains(&b.channel)).ok_or("rete non trovata")?;
        ar::chan::set(self, &info, ar::chan::chan(bss.channel), ar::rx::FILTER_SCAN, None).map_err(|_| "canale rifiutato")?;
        ar::tx::add_ap(self, bss.bssid).map_err(|_| "nodo dell'AP rifiutato")?;
        let mut rnd = [0u8; 96];
        for c in rnd.chunks_mut(32) {
            c.copy_from_slice(&crate::rng::bytes32());
        }
        let mut out = [0u8; 1024];
        let (mut link, first) = Link::start(bss, info.mac, password, rnd, &mut out).map_err(|_| "sicurezza non supportata")?;
        let mut step = Some(first);
        let end = crate::timer::now_us() + 5_000_000;
        loop {
            match step.take() {
                Some(Step::Send(n)) => {
                    self.tx(ar::tx::NODE_AP, &out[..n]);
                }
                Some(Step::Up { send, tk, gtk }) => {
                    if send > 0 {
                        self.tx(ar::tx::NODE_AP, &out[..send]);
                    }
                    let (b, aid) = link.bss();
                    ar::chan::join(self, b.bssid, aid).map_err(|_| "registri rifiutati")?;
                    self.joined = Some((link, tk, gtk));
                    return Ok(b);
                }
                Some(Step::Down(Fail::Password)) => return Err("password sbagliata"),
                Some(Step::Down(Fail::Refused(_))) => return Err("rifiutato dall'AP"),
                Some(Step::Down(Fail::Unsupported)) => return Err("sicurezza non supportata"),
                Some(Step::Nothing) | None => {}
            }
            // Trame del trasferimento copiate: ognuna può chiedere una risposta subito.
            let n = self.rx_once(end).ok_or("nessuna risposta dall'AP")?;
            let batch = self.rx_buf.bytes()[..n].to_vec();
            for p in htc::rx_stream(&batch) {
                let Some(f) = ar::rx::frame(p).filter(|f| f.status == 0) else { continue };
                match link.receive(f.data, &mut out) {
                    Step::Nothing => {}
                    Step::Send(n) => {
                        self.tx(ar::tx::NODE_AP, &out[..n]);
                    }
                    s => {
                        step = Some(s);
                        break;
                    }
                }
            }
        }
    }

    /// Trama 802.11 `f` verso il nodo `node` sulla pipe TX (intestazioni di `ar::tx::frame`).
    fn tx(&mut self, node: u8, f: &[u8]) -> Option<()> {
        let mut out = [0u8; 2048];
        let (m, d) = (self.htc.ep[htc::SVC_MGMT], self.htc.ep[htc::SVC_DATA_BE]);
        let n = ar::tx::frame(&mut out, m, d, node, f)?;
        self.send(0, &out[..n])
    }

    fn next_seq(&mut self) -> u16 {
        self.seq = (self.seq + 1) & 0xfff;
        self.seq
    }

    /// Scansione attiva: su ogni canale europeo una sonda a tutti e 100 ms di ascolto; le 8
    /// reti più forti.
    fn scan(&mut self, info: &ar::Info) -> (usize, Scan<8>) {
        let (mut good, mut nets) = (0, Scan::default());
        for ch in ar::chan::CHANNELS {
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
        (good, nets)
    }

    /// Endpoint configurati e memoria della chiavetta `d`.
    fn open(host: usize, d: Dev, cfg: &[u8]) -> Result<Ar9271, &'static str> {
        let parts = endpoints(cfg).and_then(|e| Some((e, Dma::new(2)?, Dma::new(1)?, Dma::new(2)?)));
        let Some((eps, ring_mem, bufs, rx_buf)) = parts else {
            crate::usbhid::hc(host, |hc| hc.disable(d));
            return Err("endpoint o memoria mancanti");
        };
        // Quattro anelli da 4 KB (`RING` TRB da 16 byte) nella stessa memoria.
        let at = |k: usize| ring_mem.phys + (k * RING * 16) as u64;
        let rings = core::array::from_fn(|k| Ring::new(at(k) as usize));
        let list: [_; 4] = core::array::from_fn(|k| (eps[k].0, eps[k].1, eps[k].2, eps[k].3, at(k)));
        let usb = Radio::open(host, d, cfg[5], &list)?;
        Ok(Ar9271 { usb, rings, _ring_mem: ring_mem, bufs, rx_buf, rx_trb: None, htc: Htc::default(), wmi: Wmi::default(), seq: 0, info: None, joined: None })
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
            let (good, nets) = self.scan(&i);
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
        self.send(REG_OUT, &[0xFF; 4]);
    }
}

static mut DEV: Option<Ar9271> = None;

fn dev() -> &'static mut Option<Ar9271> {
    // SAFETY: solo dal core 0 (avvio e ciclo principale), un chiamante alla volta.
    unsafe { &mut *core::ptr::addr_of_mut!(DEV) }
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
        Ok(a) => *dev() = Some(a),
        Err(e) => puts(&format!("[wifi] AR9271 ferma: {}\n", e)),
    }
}

/// Il dispositivo `id` (`Radio::id`) non c'è più; `asleep`: c'è ancora, ma il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize, asleep: bool) {
    if let Some(mut a) = dev().take_if(|a| a.usb.id() == id) {
        if asleep {
            a.reboot();
        }
        a.usb.close(hc);
    }
}

/// Prima di riavviare il computer: la chiavetta resta alimentata.
pub fn halt() {
    if let Some(a) = dev() {
        a.reboot();
    }
}

/// Prova in QEMU (`radio-test`, scripts/test-usb-radio.sh): ogni volta che la chiavetta arriva, scansione e
/// collegamento alla rete «Casa».
pub fn test() {
    static UP: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    let up = dev().is_some();
    if up && !UP.swap(up, core::sync::atomic::Ordering::Relaxed) {
        for r in reti() {
            puts(&format!("[ok] prova wifi: {} canale {}\n", r.nome, r.canale));
        }
        let t = crate::timer::now_us();
        let r = collega("Casa", "");
        puts(&format!("[ok] prova wifi: collegamento {:?} in {} ms\n", r, (crate::timer::now_us() - t) / 1000));
        // Staccata durante una scansione: non deve fermare la scrivania.
        let t = crate::timer::now_us();
        while dev().as_ref().is_some_and(|a| !a.usb.dead()) && crate::timer::now_us() < t + 10_000_000 {
            reti();
        }
        let t = crate::timer::now_us();
        puts(&format!("[ok] prova wifi: chiavetta ferma, {} reti in {} ms\n", reti().len(), (crate::timer::now_us() - t) / 1000));
    }
    UP.store(up, core::sync::atomic::Ordering::Relaxed);
}

/// Collega la chiavetta alla rete `ssid` con `password` (vuota se aperta). Per la scelta della
/// rete dalla scrivania; all'avvio non ci si collega da soli a reti sconosciute.
#[allow(dead_code)]
pub fn connect(ssid: &[u8], password: &[u8]) -> Result<(), &'static str> {
    let a = dev().as_mut().ok_or("nessuna chiavetta")?;
    let b = a.connect(ssid, password)?;
    let s = core::str::from_utf8(b.ssid()).unwrap_or("?");
    puts(&format!("[ok] wifi AR9271: collegata a {} sul canale {}\n", s, b.channel));
    Ok(())
}

/// Scansione per Impostazioni › Rete: reti viste, dalla più forte (circa 1,5 s).
pub fn reti() -> alloc::vec::Vec<haiku_desk::net::Rete> {
    use haiku_wifi::mac::Security;
    let Some(a) = dev() else { return alloc::vec::Vec::new() };
    let Some(info) = a.info else { return alloc::vec::Vec::new() };
    let (_, nets) = a.scan(&info);
    let mut v: alloc::vec::Vec<_> = nets
        .iter()
        .filter(|b| !b.ssid().is_empty())
        .map(|b| haiku_desk::net::Rete {
            nome: core::str::from_utf8(b.ssid()).unwrap_or("?").into(),
            canale: b.channel,
            segnale: b.rssi,
            protetta: !matches!(b.security, Security::Open),
            ok: !matches!(b.security, Security::Other),
        })
        .collect();
    v.sort_by(|x, y| y.segnale.cmp(&x.segnale));
    v
}

/// Collegamento scelto dalle Impostazioni.
pub fn collega(ssid: &str, password: &str) -> Result<(), &'static str> {
    connect(ssid.as_bytes(), password.as_bytes())
}
