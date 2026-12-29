//! Trova in un'immagine ISO 9660 di Linux il kernel, l'initrd e la riga di comando, come li scrive il suo
//! `grub.cfg` o `isolinux.cfg`. Nomi Joliet se ci sono, senza badare alle maiuscole.
use crate::Disco;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pezzo {
    pub da: u64,
    pub lungo: u64,
}

/// Cosa avviare.
pub struct Avvio {
    pub kernel: Pezzo,
    pub initrd: Pezzo,
    riga: [u8; 512],
    n: usize,
}

impl Avvio {
    pub fn riga(&self) -> &[u8] {
        &self.riga[..self.n]
    }

    fn aggiungi(&mut self, t: &[u8]) {
        for &b in t.iter().chain(b" ") {
            if self.n < self.riga.len() {
                self.riga[self.n] = b;
                self.n += 1;
            }
        }
    }
}

const SETTORE: u64 = 2048;

fn le32(b: &[u8]) -> u64 {
    u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Il nome di una voce (UCS-2 con Joliet) è `n`?
fn uguale(voce: &[u8], joliet: bool, n: &[u8]) -> bool {
    let passo = if joliet { 2 } else { 1 };
    let mut lettere = voce.chunks_exact(passo).map(|c| c[passo - 1]).take_while(|&c| c != b';');
    n.iter().all(|&x| lettere.next().is_some_and(|c| c.eq_ignore_ascii_case(&x))) && matches!(lettere.next(), None | Some(b'.'))
}

/// Il file `percorso` dalla radice.
pub fn trova(d: &mut dyn Disco, percorso: &[u8]) -> Option<Pezzo> {
    let mut s = [0u8; 2048];
    let (mut radice, mut joliet) = (None, false);
    for lba in 16..32 {
        if !d.leggi(lba * SETTORE, &mut s) || &s[1..6] != b"CD001" || s[0] == 255 {
            break;
        }
        let j = s[0] == 2 && s[88..90] == *b"%/";
        if j || s[0] == 1 && radice.is_none() {
            (radice, joliet) = (Some(Pezzo { da: le32(&s[158..]) * SETTORE, lungo: le32(&s[166..]) }), j);
        }
    }
    let mut qui = radice?;
    for nome in percorso.split(|&c| c == b'/').filter(|n| !n.is_empty()) {
        let mut trovato = None;
        // Le cartelle stanno a settori interi: una voce non li scavalca.
        'cartella: for k in 0..qui.lungo.div_ceil(SETTORE).min(512) {
            if !d.leggi(qui.da + k * SETTORE, &mut s) {
                return None;
            }
            let mut a = 0;
            while a + 33 < s.len() && s[a] != 0 {
                let v = &s[a..(a + usize::from(s[a])).min(s.len())];
                let n = v.get(33..33 + usize::from(v.get(32).copied()?))?;
                if uguale(n, joliet, nome) {
                    trovato = Some(Pezzo { da: le32(&v[2..]) * SETTORE, lungo: le32(&v[10..]) });
                    break 'cartella;
                }
                a += v.len().max(1);
            }
        }
        qui = trovato?;
    }
    Some(qui)
}

/// La prima voce di avvio: `linux`/`initrd` di GRUB o `kernel`/`append` di isolinux.
pub fn avvio(d: &mut dyn Disco) -> Option<Avvio> {
    const DOVE: [&[u8]; 4] = [b"boot/grub/grub.cfg", b"boot/grub/loopback.cfg", b"isolinux/isolinux.cfg", b"boot/syslinux/syslinux.cfg"];
    let mut testo = [0u8; 8192];
    for dove in DOVE {
        let Some(f) = trova(d, dove) else { continue };
        let n = (f.lungo as usize).min(testo.len());
        if !d.leggi(f.da, &mut testo[..n]) {
            continue;
        }
        let mut a = Avvio { kernel: Pezzo::default(), initrd: Pezzo::default(), riga: [0; 512], n: 0 };
        for linea in testo[..n].split(|&c| c == b'\n') {
            let mut parole = linea.split(u8::is_ascii_whitespace).filter(|p| !p.is_empty());
            let Some(chiave) = parole.next() else { continue };
            let e = |k: &str| chiave.eq_ignore_ascii_case(k.as_bytes());
            // La seconda voce del menu comincia: basta la prima.
            if a.kernel.lungo != 0 && (e("linux") || e("linuxefi") || e("kernel") || e("label") || e("menuentry")) {
                break;
            }
            if e("linux") || e("linuxefi") || e("kernel") {
                if let Some(k) = parole.next().and_then(|p| trova(d, p)) {
                    a.kernel = k;
                }
            } else if e("initrd") || e("initrdefi") {
                a.initrd = parole.next().and_then(|p| trova(d, p)).unwrap_or_default();
                continue;
            } else if !e("append") {
                continue;
            }
            for p in parole {
                if let Some(p) = p.strip_prefix(b"initrd=") {
                    a.initrd = trova(d, p).unwrap_or_default();
                } else if p != b"quiet" && p != b"splash" && p != b"---" && !p.starts_with(b"$") {
                    a.aggiungi(p);
                }
            }
        }
        if a.kernel.lungo != 0 {
            return Some(a);
        }
    }
    None
}
