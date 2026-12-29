//! Motore delle richieste, uguale per tutti i controller. Spezza un trasferimento in richieste
//! da `req_bytes`, ne tiene in volo fino a `depth` e libera i tag ai completamenti.
//!
//! Il controller fornisce solo due operazioni (trait [`Engine`]): mettere in coda una richiesta
//! e leggere quali tag sono finiti. Dopo un errore non si invia più nulla ma si aspettano
//! le richieste già in volo: quando `run` torna, il controller non scrive più nel buffer.

use crate::tags::Tags;
use crate::{Error, Tuning};

/// Una richiesta: `count` settori da `lba`, dati a `offset` byte dall'inizio del buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Req {
    pub tag: u8,
    pub write: bool,
    pub lba: u64,
    pub count: u32,
    pub offset: usize,
}

pub trait Engine {
    /// Mette in coda la richiesta (non aspetta il completamento).
    fn submit(&mut self, r: Req) -> Result<(), Error>;
    /// Tag completati dall'ultima chiamata (maschera). Non blocca. Un errore di un comando
    /// si segnala qui, dopo aver comunque restituito il suo tag in una chiamata successiva
    /// o nella stessa maschera tramite [`Done`].
    fn poll(&mut self) -> Result<Done, Error>;
}

/// Esito di un `poll`: tag finiti e primo errore visto tra questi (se c'è).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub mask: u64,
    pub error: Option<Error>,
}

/// Contatori di un trasferimento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub requests: u32,
    /// Massimo di richieste in volo insieme.
    pub peak: u32,
}

/// Esegue il trasferimento di `sectors` settori da `lba`. `max_idle`: chiamate a `poll` di
/// fila senza novità prima di dichiarare `Timeout`.
pub fn run(e: &mut impl Engine, write: bool, lba: u64, sectors: u64, sector_size: u32, t: Tuning, max_idle: u32) -> Result<Stats, Error> {
    run_many(e, write, core::iter::once((lba, sectors)), sector_size, t, max_idle)
}

/// Come [`run`] per più tratti (settore, quanti), con i dati uno dopo l'altro nel buffer: le richieste di
/// tratti diversi stanno in volo insieme.
pub fn run_many(e: &mut impl Engine, write: bool, mut segs: impl Iterator<Item = (u64, u64)>, sector_size: u32, t: Tuning, max_idle: u32) -> Result<Stats, Error> {
    let per = (t.req_bytes / sector_size.max(1)).max(1) as u64;
    let mut tags = Tags::new(t.depth);
    // Ciò che resta del tratto in corso, e a che settore del buffer si è.
    let (mut lba, mut left, mut next) = (0u64, 0u64, 0u64);
    let mut st = Stats::default();
    let mut first_err: Option<Error> = None;
    let mut idle = 0u32;
    loop {
        while first_err.is_none() && !tags.is_full() {
            while left == 0 {
                match segs.next() {
                    Some(s) => (lba, left) = s,
                    None => break,
                }
            }
            if left == 0 {
                break;
            }
            let Some(tag) = tags.take() else { break };
            let count = per.min(left);
            let r = Req { tag, write, lba, count: count as u32, offset: (next * sector_size as u64) as usize };
            if let Err(err) = e.submit(r) {
                // Non partita: il tag torna libero subito.
                let _ = tags.release(1 << tag);
                first_err = Some(err);
                break;
            }
            (lba, left, next) = (lba + count, left - count, next + count);
            st.requests += 1;
            st.peak = st.peak.max(tags.in_flight());
        }
        // Fermi: o non c'è più niente (il ciclo qui sopra ha cercato), o un errore ha fermato gli invii.
        if tags.is_idle() {
            return match first_err {
                Some(err) => Err(err),
                None => Ok(st),
            };
        }
        let d = match e.poll() {
            Ok(d) => d,
            Err(err) => return Err(first_err.unwrap_or(err)),
        };
        if d.mask == 0 && d.error.is_none() {
            idle += 1;
            if idle >= max_idle {
                return Err(Error::Timeout);
            }
            continue;
        }
        idle = 0;
        if let Err(err) = tags.release(d.mask) {
            return Err(first_err.unwrap_or(err));
        }
        if first_err.is_none() {
            first_err = d.error;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nvme;
    use crate::ring::{Cq, Sq};

    /// Controller NVMe finto: una coppia SQ/CQ in memoria, completa in ordine inverso e
    /// copia i dati in un disco in RAM.
    struct FakeNvme {
        sq: Sq,
        sq_mem: [nvme::Sqe; 8],
        cq: Cq,
        cq_mem: [[u32; 4]; 8],
        dev_sq_head: u16,
        dev_cq_tail: u16,
        dev_phase: bool,
        disk: [u8; 64 * 512],
        buf: [u8; 32 * 512],
        fail_lba: Option<u64>,
        max_seen: u32,
        submitted: u32,
    }

    impl FakeNvme {
        fn new() -> Self {
            let mut disk = [0u8; 64 * 512];
            for (i, b) in disk.iter_mut().enumerate() {
                *b = (i / 512) as u8;
            }
            FakeNvme { sq: Sq::new(8), sq_mem: [[0; 16]; 8], cq: Cq::new(8), cq_mem: [[0; 4]; 8], dev_sq_head: 0, dev_cq_tail: 0, dev_phase: true, disk, buf: [0; 32 * 512], fail_lba: None, max_seen: 0, submitted: 0 }
        }

        /// Il "controller": esegue tutti i comandi in coda, li completa dall'ultimo al primo.
        fn device_step(&mut self) {
            let mut todo = [0u16; 8];
            let mut n = 0;
            while self.dev_sq_head != self.sq.tail() {
                todo[n] = self.dev_sq_head;
                n += 1;
                self.dev_sq_head = (self.dev_sq_head + 1) % 8;
            }
            self.max_seen = self.max_seen.max(n as u32);
            for &i in todo[..n].iter().rev() {
                let c = self.sq_mem[i as usize];
                let lba = c[10] as u64 | (c[11] as u64) << 32;
                let cnt = (c[12] & 0xFFFF) as usize + 1;
                let off = c[6] as usize; // nel finto, PRP1 = offset nel buffer
                let bad = self.fail_lba == Some(lba);
                if !bad {
                    let d = &mut self.disk[lba as usize * 512..(lba as usize + cnt) * 512];
                    let b = &mut self.buf[off..off + cnt * 512];
                    if c[0] & 0xFF == nvme::IO_WRITE as u32 { d.copy_from_slice(b) } else { b.copy_from_slice(d) }
                }
                let status: u32 = if bad { 0x81 } else { 0 };
                self.cq_mem[self.dev_cq_tail as usize] = [0, 0, self.dev_sq_head as u32 | 1 << 16, c[0] >> 16 | (self.dev_phase as u32) << 16 | status << 17];
                self.dev_cq_tail = (self.dev_cq_tail + 1) % 8;
                if self.dev_cq_tail == 0 {
                    self.dev_phase = !self.dev_phase;
                }
            }
        }
    }

    impl Engine for FakeNvme {
        fn submit(&mut self, r: Req) -> Result<(), Error> {
            let i = self.sq.push().ok_or(Error::Full)?;
            self.sq_mem[i as usize] = nvme::rw(r.write, r.tag as u16, 1, r.lba, r.count, r.offset as u64, 0);
            self.submitted += 1;
            Ok(())
        }

        fn poll(&mut self) -> Result<Done, Error> {
            self.device_step();
            let mut d = Done::default();
            loop {
                let e = self.cq_mem[self.cq.head() as usize];
                let c = nvme::cqe(e[2], e[3]);
                if !self.cq.is_new(c.phase) {
                    break;
                }
                self.sq.set_head(c.sq_head);
                self.cq.advance();
                d.mask |= 1 << c.cid;
                if let Err(err) = c.result() {
                    d.error.get_or_insert(err);
                }
            }
            Ok(d)
        }
    }

    #[test]
    fn lettura_con_coda_e_completamenti_fuori_ordine() {
        let mut f = FakeNvme::new();
        let s = run(&mut f, false, 4, 32, 512, Tuning { depth: 4, req_bytes: 2048 }, 100).unwrap();
        assert_eq!((s.requests, s.peak), (8, 4));
        assert_eq!(f.max_seen, 4);
        for (i, b) in f.buf.iter().enumerate() {
            assert_eq!(*b as usize, 4 + i / 512);
        }
    }

    #[test]
    fn scrittura_poi_rilettura() {
        let mut f = FakeNvme::new();
        for (i, b) in f.buf.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let want = f.buf;
        run(&mut f, true, 10, 32, 512, Tuning { depth: 3, req_bytes: 4096 }, 100).unwrap();
        f.buf = [0; 32 * 512];
        run(&mut f, false, 10, 32, 512, Tuning { depth: 7, req_bytes: 512 }, 100).unwrap();
        assert_eq!(f.buf, want);
    }

    #[test]
    fn coda_lunga_piu_giri_della_cq() {
        let mut f = FakeNvme::new();
        // 32 richieste da un settore con profondità 7: la CQ da 8 fa più giri (fase invertita).
        let s = run(&mut f, false, 0, 32, 512, Tuning { depth: 7, req_bytes: 512 }, 100).unwrap();
        assert_eq!((s.requests, s.peak), (32, 7));
    }

    #[test]
    fn errore_aspetta_le_richieste_in_volo() {
        let mut f = FakeNvme::new();
        f.fail_lba = Some(2);
        let r = run(&mut f, false, 0, 32, 512, Tuning { depth: 4, req_bytes: 1024 }, 100);
        assert_eq!(r, Err(Error::Device(0x81)));
        // Le 4 partite insieme sono tutte completate; nessuna nuova dopo l'errore.
        assert_eq!(f.submitted, 4);
        assert_eq!(f.sq.len(), 0);
    }

    #[test]
    fn tratti_sparsi_insieme() {
        let mut f = FakeNvme::new();
        let segs = [(40, 3), (2, 0), (7, 1), (20, 9)];
        let s = run_many(&mut f, false, segs.into_iter(), 512, Tuning { depth: 7, req_bytes: 2048 }, 100).unwrap();
        assert_eq!((s.requests, s.peak), (5, 5));
        let want: [u8; 13] = [40, 41, 42, 7, 20, 21, 22, 23, 24, 25, 26, 27, 28];
        for (i, b) in f.buf[..13 * 512].iter().enumerate() {
            assert_eq!(*b, want[i / 512]);
        }
        assert_eq!(run_many(&mut f, false, core::iter::empty(), 512, Tuning::BASE, 1), Ok(Stats::default()));
    }

    struct Mute;
    impl Engine for Mute {
        fn submit(&mut self, _: Req) -> Result<(), Error> {
            Ok(())
        }
        fn poll(&mut self) -> Result<Done, Error> {
            Ok(Done::default())
        }
    }

    #[test]
    fn dispositivo_muto_scade() {
        assert_eq!(run(&mut Mute, false, 0, 8, 512, Tuning::BASE, 50), Err(Error::Timeout));
    }

    struct Rude;
    impl Engine for Rude {
        fn submit(&mut self, _: Req) -> Result<(), Error> {
            Ok(())
        }
        fn poll(&mut self) -> Result<Done, Error> {
            Ok(Done { mask: 1 << 9, error: None })
        }
    }

    #[test]
    fn tag_sconosciuto() {
        assert_eq!(run(&mut Rude, false, 0, 8, 512, Tuning::BASE, 50), Err(Error::BadTag));
    }

    #[test]
    fn trasferimento_vuoto() {
        assert_eq!(run(&mut Mute, false, 0, 0, 512, Tuning::BASE, 1), Ok(Stats::default()));
    }
}
