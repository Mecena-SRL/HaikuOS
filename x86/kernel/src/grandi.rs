//! I file troppo grandi per il pacco (`haiku_sistema::grandi`, docs/file-di-sistema.md): dal volume di
//! sistema, dalla chiavetta di avvio, o copiati a mano (col loro `.SHA`) nella cartella `HaikuOS` di una chiavetta. Si leggono solo quando servono, a pezzi da 4 MB verificati.
//! Solo dal core 0, come il resto di dischi e chiavette.
use alloc::{format, vec, vec::Vec};
use haiku_sistema::grandi::{self, Voce, PEZZO};

/// Quali file e con che impronte: viaggia nel kernel, quindi ogni slot vuole i suoi.
#[cfg(not(feature = "prova-grandi"))]
const LISTA: &str = include_str!("../../../sistema/grandi.txt");
#[cfg(feature = "prova-grandi")]
const LISTA: &str = include_str!("../../../sistema/grandi-prova.txt");

/// Sul volume di sistema. Sulla chiavetta stanno in `/sistema/`.
const CARTELLA: &str = "/sistema/grandi";

#[derive(Clone, Copy)]
enum Da {
    Volume(kintsugi::Ino),
    /// Posizione nel volume ISO9660 di una chiavetta USB (numero del disco) o di un disco.
    Usb(u32, u64),
    Disco(usize, u64),
    /// Un file di una chiavetta FAT o exFAT, aperto (`usbvol`).
    File(u64),
}

pub struct File {
    voce: Voce<'static>,
    sha: Vec<u8>,
    da: Da,
}

/// Byte dal disco `da` alla posizione `at`, qualunque sia la misura dei suoi settori.
fn grezzo(da: Da, mut at: u64, out: &mut [u8]) -> bool {
    let ss = match da {
        Da::Usb(id, _) => crate::usbhid::disks().iter().find(|d| d.0 == id).map_or(0, |d| d.1 as usize),
        _ => 4096,
    };
    if ss == 0 {
        return false;
    }
    let mut ponte = vec![0u8; 64 << 10];
    let mut fatti = 0;
    while fatti < out.len() {
        let salta = (at % ss as u64) as usize;
        let n = (ponte.len() - salta).min(out.len() - fatti);
        let tutto = (salta + n).next_multiple_of(ss);
        let lba = at / ss as u64;
        let ok = match da {
            Da::Usb(id, _) => crate::usbhid::with_disk(id, |hc, m| m.read(hc, lba, &mut ponte[..tutto]).is_ok()) == Some(true),
            Da::Disco(i, _) => crate::kfs::disks().get(i).is_some_and(|e| e.dev.borrow_mut().read(lba, &mut ponte[..tutto]).is_ok()),
            Da::Volume(_) | Da::File(_) => false,
        };
        if !ok {
            return false;
        }
        out[fatti..fatti + n].copy_from_slice(&ponte[salta..salta + n]);
        fatti += n;
        at += n as u64;
    }
    true
}

/// `nome` sul supporto di avvio: la prima chiavetta o il primo disco con un volume ISO9660 che lo ha.
fn sul_supporto(nome: &str) -> Option<(Da, u64)> {
    let usb = crate::usbhid::disks().into_iter().map(|d| Da::Usb(d.0, 0));
    let dischi = (0..crate::kfs::disks().len()).map(|i| Da::Disco(i, 0));
    usb.chain(dischi).find_map(|d| {
        let (at, len) = grandi::iso(&mut |at, out| grezzo(d, at, out), "sistema", nome)?;
        Some((match d {
            Da::Usb(id, _) => Da::Usb(id, at),
            Da::Disco(i, _) => Da::Disco(i, at),
            v => v,
        }, len))
    })
}

/// `out` dal file aperto `h` alla posizione `at` (`usbvol` dà al più 1 MB per volta).
fn dal_file(h: u64, at: u64, out: &mut [u8]) -> bool {
    let mut fatti = 0;
    while fatti < out.len() {
        match crate::usbvol::leggi(h, at + fatti as u64, &mut out[fatti..]) {
            Some(n) if n > 0 => fatti += n,
            _ => return false,
        }
    }
    true
}

/// `voce` copiata a mano su una chiavetta: nella cartella `HaikuOS`, o in `sistema` se chi ha scritto la chiavetta
/// ha estratto la ISO invece di copiarla com'è.
fn a_mano(voce: Voce<'static>) -> Option<File> {
    use haiku_desk::servizio::Modo;
    let apri = |path: &str, len: u64| {
        let h = crate::usbvol::apri(path, Modo::Leggi)?;
        let giusto = crate::usbvol::misura(h) == Some(len);
        if !giusto {
            crate::usbvol::chiudi(h, false);
        }
        giusto.then_some(h)
    };
    crate::usbvol::volumi().iter().find_map(|v| {
        ["HaikuOS", "sistema"].iter().find_map(|cartella| {
            let path = format!("{v}:/{cartella}/{}", voce.nome);
            let con = apri(&format!("{path}.SHA"), voce.pezzi() as u64 * 32)?;
            let mut sha = vec![0; voce.pezzi() * 32];
            let letto = dal_file(con, 0, &mut sha);
            crate::usbvol::chiudi(con, false);
            let h = apri(&path, voce.len).filter(|_| letto && voce.impronte_ok(&sha))?;
            Some(File { voce, sha, da: Da::File(h) })
        })
    })
}

impl Drop for File {
    fn drop(&mut self) {
        if let Da::File(h) = self.da {
            crate::usbvol::chiudi(h, false);
        }
    }
}

/// Il file `nome` della lista, se c'è (sul volume o sulla chiavetta) con le sue impronte giuste.
pub fn apri(nome: &str) -> Option<File> {
    let voce = grandi::voci(LISTA).find(|v| v.nome == nome)?;
    let con = format!("{nome}.SHA");
    if let Some((ino, len)) = crate::kfs::cerca(&format!("{CARTELLA}/{nome}")) {
        let sha = crate::kfs::read(&format!("{CARTELLA}/{con}")).unwrap_or_default();
        if len == voce.len && voce.impronte_ok(&sha) {
            return Some(File { voce, sha, da: Da::Volume(ino) });
        }
    }
    let (Some((da, len)), Some((s, n))) = (sul_supporto(nome), sul_supporto(&con)) else { return a_mano(voce) };
    if len != voce.len || n != voce.pezzi() as u64 * 32 {
        return a_mano(voce);
    }
    let mut sha = vec![0; n as usize];
    let at = match s {
        Da::Usb(_, at) | Da::Disco(_, at) => at,
        Da::Volume(_) | Da::File(_) => return None,
    };
    (grezzo(s, at, &mut sha) && voce.impronte_ok(&sha)).then_some(File { voce, sha, da })
}

impl File {
    pub fn len(&self) -> u64 {
        self.voce.len
    }

    pub fn pezzi(&self) -> usize {
        self.voce.pezzi()
    }

    #[cfg(feature = "prova-grandi")]
    pub fn dal_volume(&self) -> bool {
        matches!(self.da, Da::Volume(_))
    }

    /// Il pezzo `n` in `out` (almeno 4 MB, l'ultimo è più corto). `None` se non si legge o è rovinato.
    pub fn leggi(&self, n: usize, out: &mut [u8]) -> Option<usize> {
        let len = self.voce.lungo(n);
        let at = n as u64 * PEZZO as u64;
        let out = out.get_mut(..len).filter(|_| len > 0)?;
        let ok = match self.da {
            Da::Volume(ino) => crate::kfs::pezzo(ino, at, out),
            Da::Usb(_, da) | Da::Disco(_, da) => grezzo(self.da, da + at, out),
            Da::File(h) => dal_file(h, at, out),
        };
        (ok && self.voce.pezzo_ok(&self.sha, n, out)).then_some(len)
    }
}

/// Il file intero in memoria, per quelli piccoli.
pub fn tutto(nome: &str) -> Option<Vec<u8>> {
    let f = apri(nome)?;
    let mut v = vec![0; f.len() as usize];
    v.chunks_mut(PEZZO).enumerate().try_for_each(|(n, c)| f.leggi(n, c).map(drop))?;
    Some(v)
}

/// Dopo l'installazione: i file grandi della chiavetta vanno sul volume del disco `dev`, tranne `salta`. Uno che non
/// ci sta o non si legge si salta, e il sistema parte senza.
pub fn copia(dev: &haiku_disks::sector::Dev, password: Option<&str>, salta: Option<&str>) {
    let file: Vec<(&str, File)> = grandi::voci(LISTA).filter(|v| Some(v.nome) != salta).filter_map(|v| Some((v.nome, apri(v.nome)?))).collect();
    if file.is_empty() {
        return;
    }
    let mut buf = vec![0u8; PEZZO];
    let esito = haiku_disks::install::dati(dev, password).and_then(|mut pool| {
        let e = |e: kintsugi::Error| format!("{e:?}");
        let fs = pool.find("root").ok_or("pool senza volume root")?;
        pool.mkdir_all(fs, CARTELLA).map_err(e)?;
        for (nome, f) in &file {
            let path = format!("{CARTELLA}/{nome}");
            let ino = pool.create(fs, &path).map_err(e)?;
            for n in 0..f.pezzi() {
                let len = f.leggi(n, &mut buf).ok_or_else(|| format!("{nome}: chiavetta illeggibile o rovinata"))?;
                pool.write(fs, ino, n as u64 * PEZZO as u64, &buf[..len]).map_err(e)?;
                pool.sync().map_err(e)?;
            }
            pool.write_file(fs, &format!("{path}.SHA"), &f.sha).map_err(e)?;
            pool.sync().map_err(e)?;
            crate::console::puts(&format!("[ok] grandi: {nome} copiato sul disco\n"));
        }
        Ok(())
    });
    if let Err(e) = esito {
        crate::console::puts(&format!("[avviso] grandi: non copiati: {e}\n"));
    }
}

/// Prova in QEMU (scripts/test-grandi.sh): legge tutti i file della lista e dice da dove.
#[cfg(feature = "prova-grandi")]
pub fn prova() {
    let mut buf = vec![0u8; PEZZO];
    for v in grandi::voci(LISTA) {
        let esito = match apri(v.nome) {
            None => format!("[avviso] grandi: {} assente\n", v.nome),
            Some(f) => match (0..f.pezzi()).try_fold(0, |t, n| f.leggi(n, &mut buf).map(|l| t + l as u64)) {
                Some(t) if t == f.len() => format!("[ok] grandi: {} {t} byte {}\n", v.nome, if f.dal_volume() { "dal volume" } else { "dalla chiavetta" }),
                _ => format!("[ERRORE] grandi: {} rovinato\n", v.nome),
            },
        };
        crate::console::puts(&esito);
    }
}
