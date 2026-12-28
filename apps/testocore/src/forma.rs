//! Com'è scritto un file di testo (come Kate): codifica e fine riga, riconosciuti all'apertura e rimessi
//! uguali al salvataggio. Un file che non è di testo, o troppo grande, non si apre: meglio che rovinarlo.
use alloc::string::String;
use alloc::vec::Vec;

/// Oltre questa misura l'app isolata non ha memoria per testo, storia e salvataggio.
pub const MAX_FILE: usize = 1 << 20;
/// Ogni riga costa memoria anche vuota.
const MAX_RIGHE: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Codifica {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Il vecchio occidentale di Windows, che comprende Latin-1: ogni byte è una lettera.
    Windows,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Forma {
    pub cod: Codifica,
    /// Fine riga di Windows (CR LF).
    pub crlf: bool,
}

/// I byte 0x80-0x9F di Windows-1252; i cinque senza lettera restano il loro numero, così tornano uguali.
const ALTI: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0x8D, 0x17D, 0x8F,
    0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
];

/// Il testo e la sua forma, o perché non si apre.
pub fn leggi(mut b: Vec<u8>) -> Result<(String, Forma), &'static str> {
    const NO: &str = "Questo non è un file di testo.";
    if b.len() > MAX_FILE || b.iter().filter(|&&c| c == b'\n').count() > MAX_RIGHE {
        return Err("Il file è troppo grande per Testo: oltre 1 MB o 100.000 righe.");
    }
    let mut cod = Codifica::Utf8;
    let t = if let [a @ (0xFF | 0xFE), c @ (0xFF | 0xFE), resto @ ..] = &b[..] {
        let le = (*a, *c) == (0xFF, 0xFE);
        cod = if le { Codifica::Utf16Le } else { Codifica::Utf16Be };
        let u = resto.chunks_exact(2).map(|p| if le { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) });
        char::decode_utf16(u).collect::<Result<String, _>>().ok().filter(|_| resto.len() % 2 == 0).ok_or(NO)?
    } else if b.contains(&0) {
        return Err(NO);
    } else {
        if b.starts_with(b"\xEF\xBB\xBF") {
            cod = Codifica::Utf8Bom;
            b.drain(..3);
        }
        String::from_utf8(b).unwrap_or_else(|e| {
            cod = Codifica::Windows;
            e.as_bytes().iter().map(|&x| match x {
                0x80..=0x9F => char::from_u32(ALTI[x as usize - 0x80] as u32).unwrap_or('?'),
                _ => x as char,
            }).collect()
        })
    };
    let (righe, crlf) = (t.matches('\n').count(), t.matches("\r\n").count());
    Ok((t, Forma { cod, crlf: crlf * 2 > righe }))
}

fn windows(c: char) -> Option<u8> {
    match c as u32 {
        n @ (0..=0x7F | 0xA0..=0xFF) => Some(n as u8),
        n => ALTI.iter().position(|&a| a as u32 == n).map(|i| 0x80 + i as u8),
    }
}

/// I byte da salvare per `t` (righe separate da `\n`). Se una lettera non sta in Windows-1252 la forma passa a
/// UTF-8: nessuna lettera si perde.
pub fn scrivi(mut t: String, f: &mut Forma) -> Vec<u8> {
    if f.crlf {
        t = t.replace('\n', "\r\n");
    }
    if f.cod == Codifica::Windows && t.chars().any(|c| windows(c).is_none()) {
        f.cod = Codifica::Utf8;
    }
    match f.cod {
        Codifica::Utf8 => t.into_bytes(),
        Codifica::Utf8Bom => [&b"\xEF\xBB\xBF"[..], t.as_bytes()].concat(),
        Codifica::Utf16Le => [0xFEFFu16].into_iter().chain(t.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
        Codifica::Utf16Be => [0xFEFFu16].into_iter().chain(t.encode_utf16()).flat_map(u16::to_be_bytes).collect(),
        Codifica::Windows => t.chars().filter_map(windows).collect(),
    }
}

impl Forma {
    /// Quel che la riga in fondo dice, se non è la forma di sempre.
    pub fn nome(&self) -> String {
        let c = match self.cod {
            Codifica::Utf8 => "",
            Codifica::Utf8Bom => " · UTF-8 con BOM",
            Codifica::Utf16Le | Codifica::Utf16Be => " · UTF-16",
            Codifica::Windows => " · Windows-1252",
        };
        alloc::format!("{c}{}", if self.crlf { " · CRLF" } else { "" })
    }
}
