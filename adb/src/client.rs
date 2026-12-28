//! Un telefono dall'altra parte del cavo: si dà un lavoro (un comando, un file da prendere o da mandare), si
//! passano i byte che arrivano, si spediscono quelli da mandare. Nessuna attesa qui dentro.
//!
//! I file passano dal servizio `sync:` (AOSP, `SYNC.TXT`): record con quattro lettere e un numero.
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Error, Event, Header, Host, Signer, State, HEADER_LEN};

/// Dati massimi per messaggio che chiediamo e che mandiamo.
pub const MAX_DATA: usize = 64 * 1024;
/// Dati di un record DATA: il limite di `sync:` è 64 KB, qui il record intero sta in un messaggio.
const CHUNK: usize = MAX_DATA - 8;
/// Percorso remoto più lungo (`sync:` non ne accetta oltre 1024 byte).
const MAX_PATH: usize = 1024;

/// Che cosa fare.
pub enum Job {
    Shell(String),
    /// Prende un file dal telefono.
    Pull(String),
    /// Manda un file: percorso, contenuto, permessi, data in secondi dal 1970.
    Push(String, Vec<u8>, u32, u32),
}

/// Com'è andata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    /// Quello del comando; 0 se il telefono è troppo vecchio per dirlo.
    pub code: u8,
}

/// Perché non è andata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Il telefono dice di no: le sue parole.
    Phone(String),
    /// Più dati di quanti ne stanno.
    TooBig,
    /// Risposte senza senso o flusso chiuso a metà.
    Broken,
    /// Percorso o comando che non si può mandare.
    Name,
}

struct Running {
    job: Job,
    /// Flusso, quando è stato chiesto.
    stream: Option<u32>,
    /// Il telefono parla il protocollo nuovo della shell, con errori e codice d'uscita a parte.
    v2: bool,
    /// Byte non ancora capiti.
    rest: Vec<u8>,
    got: Output,
    /// Mandare: quanto è partito; `None` prima della richiesta. Oltre la fine: anche DONE è partito.
    sent: Option<usize>,
}

pub struct Client<S: Signer> {
    host: Host,
    signer: S,
    rx: Vec<u8>,
    tx: VecDeque<Vec<u8>>,
    buf: Vec<u8>,
    v2: bool,
    asked: bool,
    run: Option<Running>,
    limit: usize,
    end: Option<Result<Output, Fail>>,
}

fn record(id: &[u8; 4], n: usize, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + data.len());
    v.extend_from_slice(id);
    v.extend_from_slice(&(n as u32).to_le_bytes());
    v.extend_from_slice(data);
    v
}

impl<S: Signer> Client<S> {
    pub fn new(signer: S) -> Self {
        Client { host: Host::new(MAX_DATA as u32), signer, rx: Vec::new(), tx: VecDeque::new(), buf: alloc::vec![0; HEADER_LEN + MAX_DATA], v2: false, asked: false, run: None, limit: 0, end: None }
    }

    /// Comincia un lavoro; se serve prima si collega. `limit`: byte che si possono tenere. Falso se ce n'è già uno.
    pub fn start(&mut self, job: Job, limit: usize) -> bool {
        if self.run.is_some() {
            return false;
        }
        let name = match &job {
            Job::Shell(s) => (1..=MAX_DATA / 16).contains(&s.len()) && !s.contains('\0'),
            // La virgola separa i permessi: l'ultima del percorso li confonderebbe solo se non ci fossero.
            Job::Pull(p) | Job::Push(p, ..) => (1..MAX_PATH - 16).contains(&p.len()) && !p.contains('\0'),
        };
        if !name {
            self.end = Some(Err(Fail::Name));
            return true;
        }
        (self.limit, self.end) = (limit, None);
        self.run = Some(Running { job, stream: None, v2: false, rest: Vec::new(), got: Output::default(), sent: None });
        match self.host.state() {
            State::Online => self.open(),
            _ => {
                self.asked = false;
                if let Ok(n) = self.host.connect(&mut self.buf) {
                    self.send(n);
                }
            }
        }
        true
    }

    /// Cambia chi firma e dimentica il collegamento: il prossimo lavoro si presenta da capo. I byte a metà,
    /// in arrivo e in partenza, restano: il telefono conta su messaggi interi.
    pub fn reset(&mut self, signer: S) {
        self.stop();
        (self.host, self.signer) = (Host::new(MAX_DATA as u32), signer);
        (self.asked, self.end) = (false, None);
    }

    pub fn signer(&self) -> &S {
        &self.signer
    }

    /// Il telefono aspetta che la persona tocchi "Consenti".
    pub fn asked(&self) -> bool {
        self.asked && self.host.state() != State::Online
    }

    pub fn online(&self) -> bool {
        self.host.state() == State::Online
    }

    /// Quanti byte sono passati finora.
    pub fn moved(&self) -> usize {
        self.run.as_ref().map_or(0, |r| r.sent.unwrap_or(0).max(r.got.out.len()))
    }

    /// Il lavoro è finito: una volta sola.
    pub fn end(&mut self) -> Option<Result<Output, Fail>> {
        self.end.take()
    }

    /// Lascia perdere il lavoro.
    pub fn stop(&mut self) {
        if let Some(r) = self.run.take() {
            if let Some(n) = r.stream.and_then(|s| self.host.close(s, &mut self.buf).ok()) {
                self.send(n);
            }
        }
    }

    /// Il prossimo trasferimento da fare: intestazione e dati vanno separati.
    pub fn next(&mut self) -> Option<Vec<u8>> {
        self.tx.pop_front()
    }

    /// Mette in fila il messaggio che sta nei primi `n` byte di `buf`.
    fn send(&mut self, n: usize) {
        if n >= HEADER_LEN {
            self.tx.push_back(self.buf[..HEADER_LEN].to_vec());
            if n > HEADER_LEN {
                self.tx.push_back(self.buf[HEADER_LEN..n].to_vec());
            }
        }
    }

    fn open(&mut self) {
        let Some(r) = &mut self.run else { return };
        r.v2 = self.v2;
        let service = match &r.job {
            Job::Shell(c) if self.v2 => format!("shell,v2,raw:{c}"),
            Job::Shell(c) => format!("shell:{c}"),
            _ => "sync:".into(),
        };
        match self.host.open(&service, &mut self.buf) {
            Ok((s, n)) => {
                r.stream = Some(s);
                self.send(n);
            }
            Err(_) => self.finish(Err(Fail::Broken)),
        }
    }

    fn finish(&mut self, r: Result<Output, Fail>) {
        self.stop();
        self.end = Some(r);
    }

    /// Scrive il prossimo record di `sync:`, se ce n'è.
    fn write(&mut self) {
        let max = (self.host.device_max_data() as usize - 8).min(CHUNK);
        let Some(Running { job, stream: Some(s), sent, .. }) = &mut self.run else { return };
        let rec = match (&*job, *sent) {
            (Job::Pull(p), None) => {
                *sent = Some(0);
                record(b"RECV", p.len(), p.as_bytes())
            }
            (Job::Push(p, _, mode, _), None) => {
                *sent = Some(0);
                let spec = format!("{p},{}", 0o100000 | mode & 0o777);
                record(b"SEND", spec.len(), spec.as_bytes())
            }
            (Job::Push(_, data, _, time), Some(at)) if at <= data.len() => {
                let n = max.min(data.len() - at);
                // Dopo l'ultimo dato DONE, con la data al posto della lunghezza.
                *sent = Some(if n == 0 { data.len() + 1 } else { at + n });
                if n == 0 { record(b"DONE", *time as usize, &[]) } else { record(b"DATA", n, &data[at..at + n]) }
            }
            _ => return,
        };
        let s = *s;
        match self.host.write(s, &rec, &mut self.buf) {
            Ok(n) => self.send(n),
            Err(_) => self.finish(Err(Fail::Broken)),
        }
    }

    /// Byte arrivati dal telefono, a pezzi qualunque. Errore: non si capisce più niente, il canale va riaperto.
    pub fn input(&mut self, b: &[u8]) -> Result<(), Error> {
        self.rx.extend_from_slice(b);
        while self.rx.len() >= HEADER_LEN {
            let h = Header::decode(&self.rx)?;
            if h.data_len as usize > MAX_DATA {
                return Err(Error::Malformed);
            }
            let n = HEADER_LEN + h.data_len as usize;
            if self.rx.len() < n {
                break;
            }
            let rest = self.rx.split_off(n);
            let msg = core::mem::replace(&mut self.rx, rest);
            self.message(&h, &msg[HEADER_LEN..])?;
        }
        Ok(())
    }

    fn message(&mut self, h: &Header, data: &[u8]) -> Result<(), Error> {
        let r = match self.host.handle(h, data, &self.signer, &mut self.buf) {
            Ok(r) => r,
            // Coda di un lavoro lasciato a metà, o di chi usava il telefono prima.
            Err(Error::State | Error::Stream) => return Ok(()),
            Err(Error::Auth) => {
                self.finish(Err(Fail::Broken));
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        self.send(r.send);
        let mine = |s: u32| self.run.as_ref().is_some_and(|r| r.stream == Some(s));
        match r.event {
            Event::Connected { banner, .. } => {
                self.v2 = banner.windows(8).any(|w| w == b"shell_v2");
                self.asked = false;
                // Ricollegato durante un lavoro: il flusso di prima non c'è più.
                if self.run.as_ref().is_some_and(|r| r.stream.is_some()) {
                    self.run = None;
                    self.end = Some(Err(Fail::Broken));
                }
                self.open();
            }
            Event::NeedsUserApproval => self.asked = true,
            Event::Opened { local } | Event::WriteDone { local } if mine(local) => self.write(),
            Event::Data { local, data } if mine(local) => self.data(data),
            Event::Closed { local } if mine(local) => {
                let Some(r) = self.run.take() else { return Ok(()) };
                // Una shell vecchia finisce così; gli altri dicono prima com'è andata.
                self.end = Some(if matches!(r.job, Job::Shell(_)) && !r.v2 { Ok(r.got) } else { Err(Fail::Broken) });
            }
            _ => {}
        }
        Ok(())
    }

    fn data(&mut self, b: &[u8]) {
        let limit = self.limit;
        let Some(r) = &mut self.run else { return };
        if r.got.out.len() + r.got.err.len() + r.rest.len() + b.len() > limit {
            return self.finish(Err(Fail::TooBig));
        }
        if matches!(r.job, Job::Shell(_)) && !r.v2 {
            return r.got.out.extend_from_slice(b);
        }
        r.rest.extend_from_slice(b);
        let mut at = 0;
        let end = loop {
            let rest = &r.rest[at..];
            let le = |k: usize| rest.get(k..k + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
            if matches!(r.job, Job::Shell(_)) {
                // Shell v2: un byte che dice cos'è (1 uscita, 2 errori, 3 codice), la lunghezza, i dati.
                let Some(n) = le(1) else { break None };
                if n > MAX_DATA {
                    break Some(Err(Fail::Broken));
                }
                let Some(d) = rest.get(5..5 + n) else { break None };
                match rest[0] {
                    1 => r.got.out.extend_from_slice(d),
                    2 => r.got.err.extend_from_slice(d),
                    3 => {
                        r.got.code = d.first().copied().unwrap_or(0);
                        break Some(Ok(()));
                    }
                    _ => {}
                }
                at += 5 + n;
                continue;
            }
            let Some(n) = le(4) else { break None };
            let push = matches!(r.job, Job::Push(..));
            match &rest[..4] {
                b"DONE" if !push => break Some(Ok(())),
                b"OKAY" if push => break Some(Ok(())),
                b"DATA" if !push && n <= MAX_DATA => {
                    let Some(d) = rest.get(8..8 + n) else { break None };
                    r.got.out.extend_from_slice(d);
                    at += 8 + n;
                }
                b"FAIL" if n <= MAX_DATA => {
                    let Some(d) = rest.get(8..8 + n) else { break None };
                    break Some(Err(Fail::Phone(String::from_utf8_lossy(d).chars().map(|c| if c.is_control() { ' ' } else { c }).collect())));
                }
                _ => break Some(Err(Fail::Broken)),
            }
        };
        r.rest.drain(..at);
        if let Some(e) = end {
            let got = core::mem::take(&mut r.got);
            self.finish(e.map(|_| got));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{message, CNXN, OKAY, OPEN, WRTE};

    /// Quello che il computer ha mandato, messaggio per messaggio.
    fn sent(c: &mut Client<crate::NoKey>) -> Vec<(u32, u32, u32, Vec<u8>)> {
        let all: Vec<u8> = core::iter::from_fn(|| c.next()).flatten().collect();
        let (mut v, mut b) = (Vec::new(), &all[..]);
        while !b.is_empty() {
            let h = Header::decode(b).unwrap();
            let n = HEADER_LEN + h.data_len as usize;
            v.push((h.command, h.arg0, h.arg1, b[HEADER_LEN..n].to_vec()));
            b = &b[n..];
        }
        v
    }

    fn say(c: &mut Client<crate::NoKey>, cmd: u32, a: u32, b: u32, d: &[u8]) {
        let mut m = alloc::vec![0; HEADER_LEN + d.len()];
        message(&mut m, cmd, a, b, d).unwrap();
        // A pezzi storti, come dal cavo.
        m.chunks(7).for_each(|x| c.input(x).unwrap());
    }

    fn online(banner: &[u8], job: Job) -> Client<crate::NoKey> {
        let mut c = Client::new(crate::NoKey);
        assert!(c.start(job, 1 << 20));
        assert_eq!(sent(&mut c)[0].0, CNXN);
        say(&mut c, CNXN, crate::VERSION_NO_CHECKSUM, 1 << 20, banner);
        c
    }

    #[test]
    fn comando_con_errori_e_codice() {
        let mut c = online(b"device::features=shell_v2,cmd", Job::Shell("ls /x".into()));
        let o = sent(&mut c);
        assert_eq!((o[0].0, &o[0].3[..]), (OPEN, &b"shell,v2,raw:ls /x\0"[..]));
        say(&mut c, OKAY, 9, o[0].1, &[]);
        say(&mut c, WRTE, 9, o[0].1, b"\x01\x02\0\0\0ok\x02\x02\0\0");
        assert_eq!(c.end(), None);
        say(&mut c, WRTE, 9, o[0].1, b"\0no\x03\x01\0\0\0\x02");
        assert_eq!(c.end(), Some(Ok(Output { out: b"ok".to_vec(), err: b"no".to_vec(), code: 2 })));
        assert_eq!(c.end(), None);
        // Un altro lavoro non si ricollega.
        assert!(c.online() && c.start(Job::Shell("id".into()), 100));
        assert!(sent(&mut c).iter().any(|m| m.0 == OPEN));
    }

    #[test]
    fn telefono_vecchio() {
        let mut c = online(b"device::", Job::Shell("id".into()));
        let o = sent(&mut c);
        assert_eq!(&o[0].3[..], b"shell:id\0");
        say(&mut c, OKAY, 9, o[0].1, &[]);
        say(&mut c, WRTE, 9, o[0].1, b"uid=2000");
        say(&mut c, crate::CLSE, 9, o[0].1, &[]);
        assert_eq!(c.end().unwrap().unwrap().out, b"uid=2000");
    }

    #[test]
    fn prende_un_file_e_un_rifiuto() {
        let mut c = online(b"device::", Job::Pull("/sdcard/a".into()));
        let o = sent(&mut c)[0].1;
        say(&mut c, OKAY, 9, o, &[]);
        assert_eq!(&sent(&mut c)[0].3[..], b"RECV\x09\0\0\0/sdcard/a");
        say(&mut c, OKAY, 9, o, &[]);
        say(&mut c, WRTE, 9, o, b"DATA\x03\0\0\0abcDATA\x02\0");
        say(&mut c, WRTE, 9, o, b"\0\0deDONE\0\0\0\0");
        assert_eq!(c.end().unwrap().unwrap().out, b"abcde");
        assert!(c.start(Job::Pull("/x".into()), 4));
        let o = sent(&mut c).iter().find(|m| m.0 == OPEN).unwrap().1;
        say(&mut c, OKAY, 10, o, &[]);
        say(&mut c, WRTE, 10, o, b"FAIL\x03\0\0\0no\x07");
        // Undici byte: oltre il limite di quattro.
        assert_eq!(c.end(), Some(Err(Fail::TooBig)));
        c.start(Job::Pull("/x".into()), 100);
        let o = sent(&mut c).iter().find(|m| m.0 == OPEN).unwrap().1;
        say(&mut c, OKAY, 11, o, &[]);
        say(&mut c, WRTE, 11, o, b"FAIL\x03\0\0\0no\x07");
        assert_eq!(c.end(), Some(Err(Fail::Phone("no ".into()))));
    }

    #[test]
    fn manda_un_file_a_pezzi() {
        let data: Vec<u8> = (0..150_000u32).map(|x| x as u8).collect();
        let mut c = online(b"device::", Job::Push("/sdcard/b,c".into(), data.clone(), 0o644, 77));
        let o = sent(&mut c)[0].1;
        let (mut all, mut n) = (Vec::new(), 0);
        say(&mut c, OKAY, 9, o, &[]);
        loop {
            let m = sent(&mut c);
            if m.is_empty() {
                break;
            }
            // Un solo WRTE alla volta.
            assert_eq!((m.len(), m[0].0), (1, WRTE));
            all.extend_from_slice(&m[0].3);
            n += 1;
            say(&mut c, OKAY, 9, o, &[]);
        }
        assert_eq!(n, 5);
        assert!(all.starts_with(b"SEND\x11\0\0\0/sdcard/b,c,33188DATA") && all.ends_with(b"DONE\x4d\0\0\0"));
        say(&mut c, WRTE, 9, o, b"OKAY\0\0\0\0");
        assert_eq!(c.end(), Some(Ok(Output::default())));
        assert!(c.start(Job::Pull("a\0b".into()), 9) && c.end() == Some(Err(Fail::Name)));
    }

    #[test]
    fn spazzatura() {
        let mut c = online(b"device::", Job::Shell("id".into()));
        assert!(c.input(&[0xAA; 24]).is_err());
    }
}
