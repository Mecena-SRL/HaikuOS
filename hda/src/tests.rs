//! Modello software di controller HDA e di un codec: prova la sequenza (reset, CORB/RIRB, widget,
//! percorsi, flusso) e l'anello audio. Non è un chip vero: dice che seguiamo la specifica e Linux.

use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Node {
    params: HashMap<u32, u32>,
    conn: Vec<u8>,
    defcfg: u32,
    // stato scritto dal driver
    power: Option<u32>,
    connsel: Option<u32>,
    pinctl: Option<u32>,
    eapd: Option<u32>,
    stream_id: Option<u32>,
    format: Option<u32>,
    amp_out: Vec<u32>,
    amp_in: Vec<(u32, u32)>,
}

#[derive(Default)]
struct State {
    regs: Vec<u8>,
    codec_mask: u16,
    never_reset: bool,
    in_reset: bool,
    nodes: HashMap<u8, Node>,
    rirb_wp: u16,
    rirb_count: u16,
    violations: Vec<String>,
    virt: usize,
    phys: u64,
    clock: u64,
    lpib: u32,
    cmds: Vec<u32>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<State>>);

fn caps(wtype: u32, extra: u32) -> u32 {
    wtype << 20 | extra | 1 // stereo
}

fn root_nodes(s: &mut State, widgets: &[(u8, u32, Vec<u8>, u32, u32)]) {
    // root 0 -> AFG 1 -> widgets
    s.nodes.insert(0, Node { params: HashMap::from([(0x04, 1 << 16 | 1)]), ..Default::default() });
    let first = widgets[0].0 as u32;
    s.nodes.insert(
        1,
        Node {
            params: HashMap::from([(0x05, 1), (0x04, first << 16 | widgets.len() as u32), (0x0D, 0), (0x12, 0), (0x0A, 0)]),
            ..Default::default()
        },
    );
    for (nid, cap, conn, pincap, defcfg) in widgets {
        let mut n = Node { conn: conn.clone(), defcfg: *defcfg, ..Default::default() };
        n.params.insert(0x09, *cap);
        n.params.insert(0x0C, *pincap);
        n.params.insert(0x0E, conn.len() as u32);
        // amp: 0 dB a 8, 0x3f passi
        n.params.insert(0x12, 8 | 0x3F << 8);
        n.params.insert(0x0D, 8 | 0x3F << 8);
        // DAC: 48 kHz e 16 bit
        n.params.insert(0x0A, PCM_48K | PCM_16BIT);
        s.nodes.insert(*nid, n);
    }
}

const OUT_AMP: u32 = WCAP_OUT_AMP | WCAP_AMP_OVRD;
const IN_AMP: u32 = WCAP_IN_AMP | WCAP_AMP_OVRD;
const FMT_OVRD: u32 = WCAP_FORMAT_OVRD;
fn cfg(conn: u32, dev: u32) -> u32 {
    conn << 30 | dev << 20
}

/// Codec "da scrivania": 2 e 3 DAC, 0x0c mixer, 5 line out (->2), 6 speaker (->3, EAPD),
/// 7 cuffie (->mixer->2), 8 line out non collegato, 9 microfono, 0x1e SPDIF digitale.
fn desktop() -> Vec<(u8, u32, Vec<u8>, u32, u32)> {
    vec![
        (2, caps(0, OUT_AMP | FMT_OVRD), vec![], 0, 0),
        (3, caps(0, OUT_AMP | FMT_OVRD), vec![], 0, 0),
        (4, caps(2, IN_AMP | OUT_AMP | WCAP_CONN), vec![2, 3], 0, 0),
        (5, caps(4, OUT_AMP | WCAP_CONN), vec![2], PINCAP_OUT, cfg(0, 0)),
        (6, caps(4, OUT_AMP | WCAP_CONN), vec![3], PINCAP_OUT | PINCAP_EAPD, cfg(2, 1)),
        (7, caps(4, WCAP_CONN), vec![4], PINCAP_OUT, cfg(0, 2)),
        (8, caps(4, WCAP_CONN), vec![2], PINCAP_OUT, cfg(1, 0)),
        (9, caps(4, 0), vec![], 1 << 5, cfg(0, 0xA)),
        (10, caps(4, WCAP_DIGITAL | WCAP_CONN), vec![2], PINCAP_OUT, cfg(0, 4)),
    ]
}
const WCAP_CONN: u32 = 1 << 8;

impl Fake {
    fn new(widgets: Vec<(u8, u32, Vec<u8>, u32, u32)>) -> Fake {
        let mut s = State { regs: vec![0; 0x400], codec_mask: 1, ..Default::default() };
        // GCAP: 4 flussi d'ingresso, 4 d'uscita, 64 bit.
        s.regs[0..2].copy_from_slice(&(0x4401u16).to_le_bytes());
        root_nodes(&mut s, &widgets);
        Fake(Arc::new(Mutex::new(s)))
    }
    fn attach(&self, mem: Mem) {
        let mut s = self.0.lock().unwrap();
        s.virt = mem.virt as usize;
        s.phys = mem.phys;
    }
    fn s(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
    fn le32(s: &State, o: usize) -> u32 {
        u32::from_le_bytes(s.regs[o..o + 4].try_into().unwrap())
    }
    fn v(s: &State, phys: u64) -> usize {
        s.virt + (phys - s.phys) as usize
    }
    fn sd_base() -> usize {
        reg::SD_BASE + 4 * reg::SD_STRIDE // primo flusso d'uscita (4 d'ingresso)
    }
    /// Il DMA suona `n` byte dall'anello e avanza LPIB; ritorna ciò che ha suonato.
    fn play(&self, n: usize) -> Vec<u8> {
        let mut s = self.s();
        let sd = Self::sd_base();
        assert!(Self::le32(&s, sd) & SD_RUN != 0, "il flusso deve girare");
        let ring = Self::v(&s, s.phys + RING_OFF as u64);
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(unsafe { *((ring + s.lpib as usize) as *const u8) });
            s.lpib = (s.lpib + 1) % RING as u32;
        }
        let l = s.lpib;
        s.regs[sd + reg::SD_LPIB..sd + reg::SD_LPIB + 4].copy_from_slice(&l.to_le_bytes());
        out
    }

    fn handle(s: &mut State, word: u32) -> u32 {
        s.cmds.push(word);
        let codec = (word >> 28) as u8;
        let nid = ((word >> 20) & 0xFF) as u8;
        let (verb, parm) = if (word >> 16) & 0xF == 2 || (word >> 16) & 0xF == 3 {
            ((word >> 16) & 0xF, word & 0xFFFF)
        } else {
            ((word >> 8) & 0xFFF, word & 0xFF)
        };
        assert_eq!(codec, 0);
        let n = match s.nodes.get_mut(&nid) {
            Some(n) => n,
            None => return 0,
        };
        match verb {
            0xF00 => *n.params.get(&parm).unwrap_or(&0),
            0xF02 => {
                // lista corta: 4 per risposta
                let mut r = 0;
                for k in 0..4 {
                    if let Some(c) = n.conn.get(parm as usize + k) {
                        r |= (*c as u32) << (8 * k);
                    }
                }
                r
            }
            0xF1C => n.defcfg,
            0x705 => { n.power = Some(parm); 0 }
            0x701 => { n.connsel = Some(parm); 0 }
            0x707 => { n.pinctl = Some(parm); 0 }
            0x70C => { n.eapd = Some(parm); 0 }
            0x706 => { n.stream_id = Some(parm); 0 }
            2 => { n.format = Some(parm); 0 }
            3 => {
                if parm & AMP_OUT != 0 {
                    n.amp_out.push(parm);
                } else {
                    n.amp_in.push(((parm >> 8) & 0xF, parm));
                }
                0
            }
            v => panic!("verbo non modellato {:#x} su {:#x}", v, nid),
        }
    }

    fn process_corb(s: &mut State, wp: u16) {
        let corb = u32::from_le_bytes(s.regs[reg::CORBLBASE..reg::CORBLBASE + 4].try_into().unwrap()) as u64
            | (Self::le32(s, reg::CORBUBASE) as u64) << 32;
        let rirb = Self::le32(s, reg::RIRBLBASE) as u64 | (Self::le32(s, reg::RIRBUBASE) as u64) << 32;
        let mut rp = u16::from_le_bytes([s.regs[reg::CORBRP], s.regs[reg::CORBRP + 1]]) & 0xFF;
        while rp != wp && s.rirb_count != s.regs[reg::RINTCNT] as u16 {
            if s.regs[reg::CORBCTL] & CORBCTL_RUN == 0 {
                s.violations.push("CORB senza RUN".into());
            }
            rp = (rp + 1) % 256;
            let word = unsafe { *((Self::v(s, corb) + rp as usize * 4) as *const u32) };
            let res = Self::handle(s, word);
            s.rirb_wp = (s.rirb_wp + 1) % 256;
            s.rirb_count += 1;
            let e = Self::v(s, rirb) + s.rirb_wp as usize * 8;
            unsafe {
                *(e as *mut u32) = res;
                *((e + 4) as *mut u32) = 0; // codec 0, risposta sollecitata
            }
        }
        s.regs[reg::CORBRP..reg::CORBRP + 2].copy_from_slice(&rp.to_le_bytes());
    }
}

impl Hw for Fake {
    fn r8(&mut self, o: usize) -> u8 {
        self.r32(o & !3).to_le_bytes()[o & 3]
    }
    fn r16(&mut self, o: usize) -> u16 {
        let s = self.s();
        match o {
            reg::RIRBWP => s.rirb_wp,
            reg::STATESTS => if s.in_reset { 0 } else { s.codec_mask },
            reg::CORBRP => u16::from_le_bytes([s.regs[o], s.regs[o + 1]]),
            o if o == Fake::sd_base() + reg::SD_FIFOSIZE => 0x0BF,
            _ => u16::from_le_bytes([s.regs[o], s.regs[o + 1]]),
        }
    }
    fn r32(&mut self, o: usize) -> u32 {
        let s = self.s();
        if o == reg::GCTL {
            return if s.in_reset { 0 } else { Self::le32(&s, o) | 1 };
        }
        if o == Fake::sd_base() + reg::SD_CTL {
            // il reset del flusso segue il bit scritto
            return Self::le32(&s, o);
        }
        Self::le32(&s, o)
    }
    fn w8(&mut self, o: usize, v: u8) {
        let mut s = self.s();
        if o == reg::RIRBSTS {
            // Come QEMU: la conferma vale solo se il bit IRQ di RIRBCTL l'ha fatta scattare.
            if v & 1 != 0 && s.regs[reg::RIRBCTL] & 1 != 0 {
                s.rirb_count = 0;
                let wp = s.regs[reg::CORBWP] as u16;
                if wp != s.regs[reg::CORBRP] as u16 {
                    Self::process_corb(&mut s, wp);
                }
            }
            return;
        }
        s.regs[o] = v;
    }
    fn w16(&mut self, o: usize, v: u16) {
        let mut s = self.s();
        match o {
            reg::RIRBWP => {
                if v & RIRBWP_RST != 0 {
                    s.rirb_wp = 0;
                }
            }
            reg::CORBWP => {
                s.regs[o..o + 2].copy_from_slice(&v.to_le_bytes());
                Self::process_corb(&mut s, v & 0xFF);
            }
            reg::CORBRP => {
                // reset: il bit 15 si legge a 1 finché non lo si toglie
                if v & CORBRP_RST != 0 {
                    s.regs[o..o + 2].copy_from_slice(&CORBRP_RST.to_le_bytes());
                } else {
                    s.regs[o..o + 2].copy_from_slice(&0u16.to_le_bytes());
                }
            }
            _ => s.regs[o..o + 2].copy_from_slice(&v.to_le_bytes()),
        }
    }
    fn w32(&mut self, o: usize, v: u32) {
        let mut s = self.s();
        match o {
            reg::GCTL => {
                if v & GCTL_RESET == 0 {
                    s.in_reset = !s.never_reset || true;
                    s.in_reset = true;
                } else if s.in_reset {
                    s.in_reset = false;
                }
                s.regs[o..o + 4].copy_from_slice(&(v & !GCTL_RESET).to_le_bytes());
            }
            _ if o == Fake::sd_base() + reg::SD_CTL => {
                let mut v = v;
                // SRST scritto a 1 si legge a 1 (è il comportamento atteso dal driver)
                if v & SD_RESET == 0 {
                    v &= !SD_RESET;
                }
                s.regs[o..o + 4].copy_from_slice(&v.to_le_bytes());
            }
            _ => s.regs[o..o + 4].copy_from_slice(&v.to_le_bytes()),
        }
    }
    fn delay_us(&mut self, us: u32) {
        self.s().clock += us as u64;
    }
    fn now_us(&mut self) -> u64 {
        let mut s = self.s();
        s.clock += 10;
        s.clock
    }
}

fn region() -> (Vec<u8>, Mem) {
    let mut v = vec![0u8; REGION + 256];
    let off = (256 - (v.as_ptr() as usize % 256)) % 256;
    let virt = unsafe { v.as_mut_ptr().add(off) };
    (v, Mem { virt, phys: 0x2_0000_0000 })
}

fn start(widgets: Vec<(u8, u32, Vec<u8>, u32, u32)>) -> (Result<Hda<Fake>, Error>, Fake, Vec<u8>) {
    let (keep, mem) = region();
    let f = Fake::new(widgets);
    f.attach(mem);
    let r = Hda::init(f.clone(), mem);
    (r, f, keep)
}

#[test]
fn codec_setup_enables_physical_outputs_only() {
    let (r, f, _k) = start(desktop());
    let h = r.unwrap();
    assert_eq!(h.outputs, 3, "line out, speaker, cuffie");
    let s = f.s();
    assert!(s.violations.is_empty(), "{:?}", s.violations);
    let n = |id: u8| s.nodes.get(&id).unwrap();
    // pin accesi in uscita; cuffie anche con HP_EN; EAPD sullo speaker
    assert_eq!(n(5).pinctl, Some(0x40));
    assert_eq!(n(6).pinctl, Some(0x40));
    assert_eq!(n(7).pinctl, Some(0xC0));
    assert_eq!(n(6).eapd, Some(2));
    assert_eq!(n(5).eapd, None);
    // pin non collegato, microfono e SPDIF digitale: intatti
    for id in [8u8, 9, 10] {
        assert_eq!(n(id).pinctl, None, "pin {id:#x}");
        assert_eq!(n(id).power, None);
    }
    // DAC: flusso 1, formato 48 kHz 16 bit stereo
    for id in [2u8, 3] {
        assert_eq!(n(id).stream_id, Some(1 << 4));
        assert_eq!(n(id).format, Some(0x0011));
        assert_eq!(n(id).power, Some(0));
    }
    // amp d'uscita a 0 dB (offset 8) senza muto; ingresso del mixer, indice 0 (verso il DAC 2)
    assert!(n(2).amp_out.contains(&(AMP_OUT | AMP_LEFT | AMP_RIGHT | 8)));
    assert!(n(4).amp_in.contains(&(0, AMP_IN | AMP_LEFT | AMP_RIGHT | 8)));
    // il mixer non ha selettore di connessione
    assert_eq!(n(4).connsel, None);
}

#[test]
fn stream_registers() {
    let (r, f, _k) = start(desktop());
    let _h = r.unwrap();
    let s = f.s();
    let sd = Fake::sd_base();
    let ctl = Fake::le32(&s, sd + reg::SD_CTL);
    assert_eq!(ctl >> 20 & 0xF, 1, "tag");
    assert_ne!(ctl & SD_RUN, 0);
    assert_eq!(Fake::le32(&s, sd + reg::SD_CBL), RING as u32);
    assert_eq!(u16::from_le_bytes([s.regs[sd + reg::SD_LVI], s.regs[sd + reg::SD_LVI + 1]]), (BDL_N - 1) as u16);
    assert_eq!(u16::from_le_bytes([s.regs[sd + reg::SD_FORMAT], s.regs[sd + reg::SD_FORMAT + 1]]), 0x0011);
    assert_eq!(Fake::le32(&s, sd + reg::SD_BDLPL), (s.phys + BDL_OFF as u64) as u32);
    assert_eq!(Fake::le32(&s, sd + reg::SD_BDLPU), 2);
    // BDL: pagine contigue da 4 KB nell'anello
    for i in 0..BDL_N {
        let e = s.virt + BDL_OFF + i * 16;
        let (lo, len) = unsafe { (*(e as *const u32), *((e + 8) as *const u32)) };
        assert_eq!(lo as u64, (s.phys + (RING_OFF + i * PERIOD) as u64) & 0xFFFF_FFFF);
        assert_eq!(len, PERIOD as u32);
    }
    // CORB/RIRB a 256 voci, DMA acceso
    assert_eq!(s.regs[reg::CORBSIZE], 2);
    assert_eq!(s.regs[reg::RIRBSIZE], 2);
    assert_ne!(s.regs[reg::RIRBCTL] & RIRB_DMA_EN, 0);
    assert_eq!(Fake::le32(&s, reg::INTCTL), 0, "polling");
}

#[test]
fn no_codec() {
    let (_k, mem) = region();
    let f = Fake::new(desktop());
    f.attach(mem);
    f.s().codec_mask = 0;
    assert_eq!(Hda::init(f, mem).err(), Some(Error::NoCodec));
}

#[test]
fn no_output_pins() {
    let (r, _f, _k) = start(vec![(2, caps(0, OUT_AMP | FMT_OVRD), vec![], 0, 0), (9, caps(4, 0), vec![], 1 << 5, cfg(0, 0xA))]);
    assert_eq!(r.err(), Some(Error::NoOutput));
}

#[test]
fn dac_without_48k_is_unsupported() {
    let (_k, mem) = region();
    let f = Fake::new(desktop());
    f.attach(mem);
    for id in [2u8, 3] {
        f.s().nodes.get_mut(&id).unwrap().params.insert(0x0A, 1 << 5 | PCM_16BIT); // solo 44,1 kHz
    }
    assert_eq!(Hda::init(f, mem).err(), Some(Error::Unsupported));
}

#[test]
fn misaligned_region() {
    let (_k, mut mem) = region();
    mem.phys += 64;
    assert_eq!(Hda::init(Fake::new(desktop()), mem).err(), Some(Error::Misaligned));
}

fn ramp(from: u32, n: usize, out: &mut [i16]) {
    for (i, f) in out.chunks_exact_mut(2).enumerate().take(n) {
        let v = (from as usize + i) as i16;
        f[0] = v;
        f[1] = !v;
    }
}

fn frames(b: &[u8]) -> Vec<(i16, i16)> {
    b.chunks_exact(4).map(|c| (i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]]))).collect()
}

#[test]
fn audio_flows_without_gaps_across_wraps() {
    let (r, f, _k) = start(desktop());
    let mut h = r.unwrap();
    let mut next = 0u32;
    let mut played: Vec<(i16, i16)> = Vec::new();
    for _ in 0..200 {
        let before = next;
        let mut given = 0u32;
        h.pump(3000, |b| {
            let n = b.len() / 2;
            ramp(next, n, b);
            next += n as u32;
            given += n as u32;
        });
        assert_eq!(next - before, given);
        // il DMA suona 20 ms
        played.extend(frames(&f.play(960 * 4)));
    }
    // Dopo il silenzio iniziale (margine) i campioni sono la rampa continua, senza buchi né ripetizioni.
    let start_i = played.iter().position(|&(l, r)| (l, r) != (0, 0)).unwrap();
    // il primo campione vero è 1 (il campione 0 è (0,-1) quindi non nullo): cerchiamo la rampa da 0
    let ramp_at = played.iter().position(|&(l, r)| l == 0 && r == -1).unwrap();
    assert!(ramp_at <= start_i + 1);
    let tail = &played[ramp_at..];
    let good = tail.iter().take_while(|_| true).enumerate().take_while(|(i, &(l, r))| l == *i as i16 && r == !(*i as i16)).count();
    assert!(good > 100_000, "rampa continua per {good} fotogrammi su {}", tail.len());
    assert!(next > RING as u32 / 4 * 2, "ha fatto più giri dell'anello");
}

#[test]
fn underrun_plays_silence_not_stale_audio() {
    let (r, f, _k) = start(desktop());
    let mut h = r.unwrap();
    // 100 fotogrammi di rumore
    h.pump(100, |b| b.iter_mut().for_each(|x| *x = 0x1234));
    let first = frames(&f.play(RING / 2));
    assert_eq!(first.iter().filter(|&&p| p == (0x1234, 0x1234)).count(), 100);
    // il driver non è stato richiamato per un giro intero e mezzo: tutto ciò che segue è silenzio
    h.pump(0, |_| unreachable!());
    let second = frames(&f.play(RING));
    assert!(second.iter().all(|&p| p == (0, 0)), "nessun campione vecchio ripetuto");
    // e il suono nuovo parte dopo
    h.pump(50, |b| b.iter_mut().for_each(|x| *x = 7));
    let third = frames(&f.play(RING / 4));
    assert_eq!(third.iter().filter(|&&p| p == (7, 7)).count(), 50);
}

#[test]
fn pump_never_exceeds_avail_or_ring() {
    let (r, f, _k) = start(desktop());
    let mut h = r.unwrap();
    let mut given = 0u32;
    h.pump(10_000_000, |b| given += (b.len() / 2) as u32);
    assert!(given < (RING / 4) as u32 - 2048 + 1, "{given}");
    assert!(h.queued() <= (RING / 4) as u32);
    drop(f);
}

#[test]
fn commands_use_the_documented_encoding() {
    let (r, f, _k) = start(desktop());
    let _h = r.unwrap();
    let s = f.s();
    // primo comando: parametro NODE_COUNT del root (codec 0, nid 0, verbo 0xf00, param 4)
    assert_eq!(s.cmds[0], 0 << 28 | 0 << 20 | 0xF00 << 8 | 0x04);
    // stream id del DAC 2: verbo 0x706, parametro 0x10
    assert!(s.cmds.contains(&(2 << 20 | 0x706 << 8 | 0x10)));
    // formato del DAC 3: verbo a 4 bit (0x2) con 16 bit di payload
    assert!(s.cmds.contains(&(3 << 20 | 0x200 << 8 | 0x0011)));
}
