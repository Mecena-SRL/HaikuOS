//! Cuffie e casse Bluetooth (A2DP): una scheda come le altre, con una porta sola. Il passo lo dà l'orologio del
//! computer e la cuffia ci si adegua. Nel giro del motore i campioni diventano SBC e poi pacchetti già pronti per il
//! controller, in un tubo: chi li manda (`x86/kernel/src/btusb.rs`) non ne sa niente, e un ciclo principale fermo non
//! ferma il suono.
use alloc::{boxed::Box, string::String, sync::Arc, vec};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

use crate::fmt::Fmt;
use crate::hal::{rates, Card, Config, Error, Kind, Port};
use crate::pipe::Pipe;
use crate::sbc::{Conf, Sbc};

/// Blocchi SBC nell'anello: 170-190 ms coi blocchi interi.
const RING: usize = 64;
/// Un messaggio non più lungo di così sta in una trasmissione sola (2-DH5).
const AIR: usize = 675;
/// Davanti ai blocchi: L2CAP, RTP, e quanti sono.
const HEAD: usize = 4 + 12 + 1;
/// Quanto si aspetta che la cuffia si svegli, prima di andare avanti senza.
const WAKE_US: u64 = 3_000_000;

/// Ciò che la scheda e chi tiene il collegamento si dicono.
pub struct Air {
    /// Pacchetti ACL uno dietro l'altro: l'intestazione dice quanto è lungo ognuno.
    pub pipe: Arc<Pipe>,
    /// Qualcuno suona: la cuffia va svegliata.
    pub want: AtomicBool,
    /// La cuffia è sveglia e ascolta.
    pub live: AtomicBool,
    /// Se n'è andata.
    pub gone: AtomicBool,
    /// Il volume lo fa lei.
    pub loud: AtomicBool,
    /// Quanto passa fra un pacchetto e il suo suono, in µs: lo dice lei, o si suppone.
    pub late: AtomicU32,
}

impl Air {
    pub fn new() -> Arc<Air> {
        Arc::new(Air { pipe: Pipe::new(8192), want: AtomicBool::new(false), live: AtomicBool::new(false), gone: AtomicBool::new(false), loud: AtomicBool::new(false), late: AtomicU32::new(150_000) })
    }
}

/// Dove vanno i messaggi: collegamento, canale, il più lungo che la cuffia prende e il pacchetto più lungo del
/// controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Path {
    pub handle: u16,
    pub cid: u16,
    pub mtu: usize,
    pub acl: usize,
}

pub struct Blue {
    name: String,
    port: [Port; 1],
    air: Arc<Air>,
    path: Path,
    sbc: Sbc,
    /// L'orologio, in µs, e chi manda ciò che è nel tubo: si chiama a ogni giro, anche quando nessun altro può.
    now: Box<dyn Fn() -> u64 + Send>,
    kick: fn(),
    ring: Box<[u8]>,
    pcm: Box<[i32]>,
    msg: Box<[u8]>,
    /// Blocchi per messaggio, e quanti ce ne sono già.
    per: usize,
    k: usize,
    opened: u64,
    /// Da quando corre il tempo: dal risveglio della cuffia, così l'inizio del suono non si perde.
    start: Option<u64>,
    /// Fotogrammi già presi.
    done: u64,
    seq: u16,
}

impl Blue {
    pub fn new(name: String, conf: Conf, path: Path, air: Arc<Air>, now: Box<dyn Fn() -> u64 + Send>, kick: fn()) -> Blue {
        let sbc = Sbc::new(conf);
        let (conf, ch) = (sbc.conf(), conf.ch());
        let per = ((path.mtu.min(AIR) + 4).saturating_sub(HEAD) / conf.bytes()).clamp(1, 15);
        let port = Port { input: false, kind: Kind::Bluetooth, ch: 1 << (ch - 1), loose: false, rates: rates(&[conf.rate]), fmts: Fmt::S32.bit(), plugged: true, fifo: 0 };
        Blue {
            name,
            port: [port],
            air,
            path,
            sbc,
            now,
            kick,
            ring: vec![0; RING * conf.frames() * ch * 4].into(),
            pcm: vec![0; conf.frames() * ch].into(),
            msg: vec![0; HEAD + per * conf.bytes()].into(),
            per,
            k: 0,
            opened: 0,
            start: None,
            done: 0,
            seq: 0,
        }
    }

    /// Un blocco dai fotogrammi da `done` in poi; col messaggio pieno, via.
    fn block(&mut self) {
        let (n, size) = (self.pcm.len(), self.sbc.conf().bytes());
        let at = self.done as usize * self.sbc.conf().ch() * 4 % self.ring.len();
        if self.k == 0 {
            let m = &mut self.msg;
            let len = (m.len() - 4) as u16;
            m[..2].copy_from_slice(&len.to_le_bytes());
            m[2..4].copy_from_slice(&self.path.cid.to_le_bytes());
            m[4..6].copy_from_slice(&[0x80, 96]);
            m[6..8].copy_from_slice(&self.seq.to_be_bytes());
            m[8..12].copy_from_slice(&(self.done as u32).to_be_bytes());
            m[12..16].copy_from_slice(&1u32.to_be_bytes());
            m[16] = self.per as u8;
            self.seq = self.seq.wrapping_add(1);
        }
        Fmt::S32.read(&self.ring[at..at + n * 4], &mut self.pcm);
        self.sbc.frame(&self.pcm, &mut self.msg[HEAD + self.k * size..]);
        self.k = (self.k + 1) % self.per;
        // Senza posto si butta: meglio un buco che un ritardo che cresce.
        let (m, p) = (&self.msg, &self.air.pipe);
        if self.k != 0 || p.room() < m.len() + 4 * m.len().div_ceil(self.path.acl) {
            return;
        }
        for (i, x) in m.chunks(self.path.acl).enumerate() {
            p.write(&(self.path.handle | if i == 0 { 2 } else { 1 } << 12).to_le_bytes());
            p.write(&(x.len() as u16).to_le_bytes());
            p.write(x);
        }
    }
}

impl Card for Blue {
    fn name(&self) -> &str {
        &self.name
    }
    fn ports(&self) -> &[Port] {
        &self.port
    }
    fn open(&mut self, _: usize, _: Config) -> Result<(), Error> {
        self.ring.fill(0);
        (self.opened, self.start, self.done, self.k) = ((self.now)(), None, 0, 0);
        self.air.want.store(true, Release);
        Ok(())
    }
    fn close(&mut self, _: usize) {
        self.air.want.store(false, Release);
    }
    fn ring(&mut self, _: usize) -> &mut [u8] {
        &mut self.ring
    }
    fn pos(&mut self, _: usize) -> Result<u64, Error> {
        let (now, live, conf) = ((self.now)(), self.air.live.load(Acquire), self.sbc.conf());
        if self.start.is_none() && (live || now - self.opened > WAKE_US) {
            self.start = Some(now);
        }
        let Some(start) = self.start else { return Ok(0) };
        let (at, n) = ((now - start) * conf.rate as u64 / 1_000_000, conf.frames() as u64);
        // Rimasto indietro di mezzo anello: quei fotogrammi non ci sono più.
        if at - self.done > RING as u64 / 2 * n {
            self.done = at / n * n;
        }
        while self.done + n <= at {
            if live {
                self.block();
            }
            self.done += n;
        }
        (self.kick)();
        Ok(at)
    }
    fn after(&self, _: usize) -> u32 {
        self.air.late.load(Relaxed) + (self.per * self.sbc.conf().frames()) as u32 * 1000 / (self.sbc.conf().rate / 1000)
    }
    fn own_volume(&self, _: usize) -> bool {
        self.air.loud.load(Relaxed)
    }
    fn alive(&self) -> bool {
        !self.air.gone.load(Acquire)
    }
}
