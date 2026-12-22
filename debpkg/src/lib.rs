//! Lettore di pacchetti `.deb`, `no_std`, senza allocazione. Non scrive su disco:
//! consegna le voci al chiamante, che decide dove scriverle (la sandbox).
//!
//! Fase 1: un `.deb` è un archivio `ar` con `debian-binary`, `control.tar.*`, `data.tar.*`.
//! Si legge solo `data.tar` **non compresso**. `gz`, `xz`, `zst` → `Error::Compressed`.
//! Ogni percorso è validato: assoluti, `..`, componenti vuote → `Error::UnsafePath` (il pacchetto è rifiutato).

#![no_std]

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// Archivio `ar` non valido o troncato.
    Ar,
    /// Archivio tar non valido o troncato.
    Tar,
    /// Membro `data.tar.*` compresso: non ancora supportato.
    Compressed,
    /// Nessun membro `data.tar*`.
    Missing,
    /// Percorso assoluto, con `..`, componenti vuote o con NUL.
    UnsafePath,
    /// Voce tar non gestita (tipo sconosciuto, prefisso ustar).
    Unsupported,
}

/// Una voce del pacchetto. I percorsi sono relativi, già validati, senza `./` iniziale.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Entry<'a> {
    /// Directory (la radice `""` non è emessa).
    Dir(&'a [u8]),
    /// File regolare: percorso e contenuto.
    File(&'a [u8], &'a [u8]),
    /// Collegamento simbolico: percorso e bersaglio, com'è scritto. Non viene seguito.
    Link(&'a [u8], &'a [u8]),
    /// Collegamento fisico: percorso e file già visto, validato come i percorsi.
    Hard(&'a [u8], &'a [u8]),
}

const AR_MAGIC: &[u8] = b"!<arch>\n";
const AR_HDR: usize = 60;
const BLK: usize = 512;

/// Numero in base `radix`, con spazi o NUL iniziali/finali ammessi.
fn num(f: &[u8], radix: u32) -> Option<usize> {
    let mut n = 0usize;
    let mut digits = false;
    for &c in f {
        match c {
            b' ' | 0 if !digits => {}
            b' ' | 0 => break,
            _ => {
                let d = (c as char).to_digit(radix)? as usize;
                digits = true;
                n = n.checked_mul(radix as usize)?.checked_add(d)?;
            }
        }
    }
    Some(n)
}

/// Stringa terminata da NUL (o dall'intero campo).
fn cstr(f: &[u8]) -> &[u8] {
    f.split(|&c| c == 0).next().unwrap_or(&[])
}

/// Valida un percorso tar e ne toglie `./` iniziale e `/` finale. `"."` diventa `""` (radice).
fn safe(name: &[u8]) -> Result<&[u8], Error> {
    let mut n = name;
    while let Some(r) = n.strip_prefix(b"./") {
        n = r;
    }
    if n == b"." {
        n = b"";
    }
    if let Some(r) = n.strip_suffix(b"/") {
        n = r;
    }
    if n.is_empty() {
        return Ok(n);
    }
    if n[0] == b'/' || n.contains(&0) {
        return Err(Error::UnsafePath);
    }
    for c in n.split(|&b| b == b'/') {
        if c.is_empty() || c == b"." || c == b".." {
            return Err(Error::UnsafePath);
        }
    }
    Ok(n)
}

/// Cerca il primo membro `ar` il cui nome (senza `/` finale e spazi) soddisfa `want`.
/// Restituisce `(nome, contenuto)`.
pub fn ar_find(buf: &[u8], want: impl Fn(&[u8]) -> bool) -> Result<(&[u8], &[u8]), Error> {
    if buf.get(..AR_MAGIC.len()) != Some(AR_MAGIC) {
        return Err(Error::Ar);
    }
    let mut pos = AR_MAGIC.len();
    while pos < buf.len() {
        let h = buf.get(pos..pos + AR_HDR).ok_or(Error::Ar)?;
        if &h[58..60] != b"`\n" {
            return Err(Error::Ar);
        }
        let name = h[..16].split(|&c| c == b' ').next().unwrap_or(&[]);
        let name = name.strip_suffix(b"/").unwrap_or(name);
        let size = num(&h[48..58], 10).ok_or(Error::Ar)?;
        let start = pos + AR_HDR;
        let end = start.checked_add(size).ok_or(Error::Ar)?;
        let body = buf.get(start..end).ok_or(Error::Ar)?;
        if want(name) {
            return Ok((name, body));
        }
        pos = end + (end & 1); // i membri sono allineati a 2 byte
    }
    Err(Error::Missing)
}

/// Scorre un tar non compresso (ustar o GNU) e chiama `f` per ogni voce.
/// Un errore interrompe tutto: un pacchetto malformato non viene estratto a metà.
pub fn tar_walk<'a>(buf: &'a [u8], mut f: impl FnMut(Entry<'a>)) -> Result<(), Error> {
    let mut pos = 0;
    let (mut long, mut to): (Option<&'a [u8]>, _) = (None, None); // nome e bersaglio lunghi (GNU `L` e `K`) per la voce successiva
    while pos < buf.len() {
        let h = buf.get(pos..pos + BLK).ok_or(Error::Tar)?;
        if h.iter().all(|&b| b == 0) {
            return Ok(()); // blocco di fine archivio
        }
        let size = num(&h[124..136], 8).ok_or(Error::Tar)?;
        let start = pos + BLK;
        let end = start.checked_add(size).ok_or(Error::Tar)?;
        let data = buf.get(start..end).ok_or(Error::Tar)?;
        pos = start + size.next_multiple_of(BLK);

        let kind = h[156];
        if kind == b'L' {
            long = Some(cstr(data));
            continue;
        }
        if kind == b'K' {
            to = Some(cstr(data));
            continue;
        }
        if &h[257..262] == b"ustar" && h[345] != 0 {
            return Err(Error::Unsupported); // prefisso ustar: non ricostruibile senza allocazione
        }
        let raw = long.take().unwrap_or_else(|| cstr(&h[..100]));
        let name = safe(raw)?;
        let target = to.take().unwrap_or_else(|| cstr(&h[157..257]));
        match kind {
            b'0' | 0 if !name.is_empty() => f(Entry::File(name, data)),
            b'5' if !name.is_empty() => f(Entry::Dir(name)),
            b'1' => f(Entry::Hard(name, safe(target)?)),
            b'2' => f(Entry::Link(name, target)),
            b'0' | b'5' | 0 => {}
            _ => return Err(Error::Unsupported),
        }
    }
    Ok(())
}

/// Scorre il `data.tar` di un `.deb` (non compresso).
pub fn unpack<'a>(deb: &'a [u8], f: impl FnMut(Entry<'a>)) -> Result<(), Error> {
    let (name, body) = ar_find(deb, |n| n.starts_with(b"data.tar"))?;
    if name != b"data.tar" {
        return Err(Error::Compressed);
    }
    tar_walk(body, f)
}
