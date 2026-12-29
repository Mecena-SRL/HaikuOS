//! La rete di un'app isolata col permesso `NET`, per i cuori che parlano con un server: `File` op 30-34 (due
//! flussi, TLS nel sistema) e op 40-41 (account nel cassetto cifrato). `T` sono i comandi dell'app (16 KB).
//! Si include con `#[path = "../../rete.rs"] mod rete;` insieme a `kit`.
use super::kit::Cmds;
use alloc::string::String;

pub struct Rete<'a>(pub &'a mut [u8; 16384], pub &'a mut [u8; 16]);

impl Rete<'_> {
    fn chiedi(&mut self, op: u8, k: usize, nome: &[u8], off: u32, dati: &[u8]) -> Option<usize> {
        let mut d = Cmds { b: self.0, n: 0 };
        d.req16(op, k as u16, nome, off, dati, self.1);
        d.file_wait(self.1)
    }
    /// Op 31 e 32: dove stanno i byte e quanti.
    fn passa(&mut self, op: u8, k: usize, va: u64, n: usize) -> Option<usize> {
        let mut a = [0u8; 12];
        a[..8].copy_from_slice(&va.to_le_bytes());
        a[8..].copy_from_slice(&(n as u32).to_le_bytes());
        self.chiedi(op, k, &[], 0, &a)
    }
    pub fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool {
        self.chiedi(30, k, host.as_bytes(), porta as u32 | (cifrato as u32) << 16, &[]).is_some()
    }
    /// Flusso UDP verso `host:porta` (op 30, bit 17): `scrivi` e `leggi` portano più datagrammi, ognuno dopo la sua
    /// misura (`in_coda`, `datagrammi`). Riaprirlo cambia destinazione e tiene la porta locale.
    pub fn udp(&mut self, k: usize, host: &str, porta: u16) -> bool {
        self.chiedi(30, k, host.as_bytes(), porta as u32 | 1 << 17, &[]).is_some()
    }
    /// Op 35: il nostro indirizzo sul flusso UDP `k`.
    pub fn locale(&mut self, k: usize) -> Option<([u8; 4], u16)> {
        self.chiedi(35, k, &[], 0, &[])?;
        Some(([self.0[0], self.0[1], self.0[2], self.0[3]], u16::from_le_bytes([self.0[4], self.0[5]])))
    }
    /// Op 63, solo Telefono: le chiamate cifrate chieste da Messaggi. Senza `dati` il prossimo ordine.
    pub fn chiamata(&mut self, dati: &str) -> String {
        let n = self.chiedi(63, 0, &[], !dati.is_empty() as u32, dati.as_bytes()).unwrap_or(0);
        core::str::from_utf8(&self.0[..n]).unwrap_or("").into()
    }
    pub fn scrivi(&mut self, k: usize, d: &[u8]) -> bool {
        self.passa(31, k, d.as_ptr() as u64, d.len()).is_some()
    }
    /// 0 = ancora niente, `None` = chiuso.
    pub fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize> {
        self.passa(32, k, b.as_mut_ptr() as u64, b.len())?;
        // La risposta sono i byte arrivati (u32). `black_box`: il kernel ha scritto in `b`.
        core::hint::black_box(b);
        Some(u32::from_le_bytes([self.0[0], self.0[1], self.0[2], self.0[3]]) as usize)
    }
    pub fn chiudi(&mut self, k: usize) {
        self.chiedi(34, k, &[], 0, &[]);
    }
    /// L'elenco può passare i 4 KB (i gettoni OAuth sono lunghi): si legge a pezzi.
    pub fn conti(&mut self) -> String {
        let mut v = alloc::vec::Vec::new();
        loop {
            let n = self.chiedi(41, 0, &[], v.len() as u32, &[]).unwrap_or(0);
            v.extend_from_slice(&self.0[..n]);
            if n < 4096 {
                return String::from_utf8(v).unwrap_or_default();
            }
        }
    }
    pub fn salva_conto(&mut self, indirizzo: &str, dati: &str) -> bool {
        self.chiedi(40, 0, indirizzo.as_bytes(), 0, dati.as_bytes()).is_some()
    }
}

/// Un datagramma in coda per `scrivi` su un flusso UDP.
pub fn in_coda(v: &mut alloc::vec::Vec<u8>, d: &[u8]) {
    v.extend_from_slice(&(d.len() as u16).to_le_bytes());
    v.extend_from_slice(d);
}

/// I datagrammi di quel che `leggi` ha dato da un flusso UDP.
pub fn datagrammi(mut b: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let (n, r) = b.split_first_chunk::<2>()?;
        let (uno, r) = r.split_at_checked(u16::from_le_bytes(*n) as usize)?;
        b = r;
        Some(uno)
    })
}
