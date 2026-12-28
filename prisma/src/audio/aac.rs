//! AAC Low Complexity (ISO/IEC 14496-3), quello di M4A, MP4 e delle radio: pacchetti senza ADTS, come
//! li danno i contenitori. Blocchi lunghi e corti, finestre seno e Kaiser-Bessel, M/S, intensità,
//! rumore percettivo (PNS), TNS, impulsi, fino a 7.1. Di HE-AAC suona la base, senza la banda alta
//! ricostruita: i brevetti americani di AAC-LC sono scaduti, quelli di SBR e PS non è verificato.
//! I numeri dei libri di Huffman e delle bande sono quelli dello standard.
pub mod enc;
use super::mp3::{tree, Bits, Tree};
use super::vorbis::Mdct;
use crate::image::ops::m;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};
use core::f32::consts::{FRAC_PI_2, PI};

pub(crate) const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

/// Dove va ogni canale del flusso nell'ordine di WAV, per configurazione (1..=7). La 7 nello standard ha
/// due coppie davanti, ma chi la scrive ci mette un 7.1 normale: lati e dietro.
const ORDER: [&[usize]; 8] = [&[], &[0], &[0, 1], &[1, 2, 0], &[1, 2, 0, 3], &[1, 2, 0, 3, 4], &[1, 2, 0, 5, 3, 4], &[1, 2, 0, 7, 5, 6, 3, 4]];

// Larghezze delle bande, blocchi lunghi e corti; per ogni frequenza, quali usa.
const LONG: [&[u8]; 7] = [
    &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 12, 12, 12, 12, 12, 16, 16, 24, 28, 36, 44, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64],
    &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 12, 12, 12, 16, 16, 16, 20, 24, 24, 28, 36, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40],
    &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 8, 8, 12, 12, 12, 12, 16, 16, 20, 20, 24, 24, 28, 28, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 96],
    &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 8, 8, 12, 12, 12, 12, 16, 16, 20, 20, 24, 24, 28, 28, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32],
    &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 12, 12, 12, 12, 16, 16, 16, 20, 20, 24, 24, 28, 28, 32, 36, 36, 40, 44, 48, 52, 52, 64, 64, 64, 64, 64],
    &[8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 12, 12, 12, 12, 12, 12, 12, 12, 12, 16, 16, 16, 16, 20, 20, 20, 24, 24, 28, 28, 32, 36, 40, 40, 44, 48, 52, 56, 60, 64, 64, 64],
    &[12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 16, 16, 16, 16, 16, 16, 16, 20, 20, 20, 20, 24, 24, 24, 28, 28, 32, 36, 36, 40, 44, 48, 52, 56, 60, 64, 80],
];
const SHORT: [&[u8]; 5] = [
    &[4, 4, 4, 4, 4, 4, 8, 8, 8, 16, 28, 36],
    &[4, 4, 4, 4, 4, 8, 8, 8, 12, 12, 12, 16, 16, 16],
    &[4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 12, 12, 16, 16, 20],
    &[4, 4, 4, 4, 4, 4, 4, 4, 8, 8, 12, 12, 16, 20, 20],
    &[4, 4, 4, 4, 4, 4, 4, 8, 8, 8, 8, 12, 16, 20, 20],
];
const BANDS: [(usize, usize); 13] = [(0, 0), (0, 0), (1, 0), (2, 1), (2, 1), (3, 1), (4, 2), (4, 2), (5, 3), (5, 3), (5, 3), (6, 4), (6, 4)];
/// Fino a che banda arriva TNS, blocchi lunghi e corti.
const TNS_TOP: [[u8; 2]; 13] = [[31, 9], [31, 9], [34, 10], [40, 14], [42, 14], [51, 14], [46, 14], [46, 14], [42, 14], [42, 14], [42, 14], [39, 14], [39, 14]];

/// I libri 1-11 e quello dei fattori di scala: quanti codici per lunghezza, e i simboli in ordine di codice.
#[rustfmt::skip]
const BOOKS: [(&[u8], &[u16]); 12] = [
// 1
    (&[1, 0, 0, 0, 8, 0, 24, 0, 24, 8, 16], &[
    40, 67, 13, 39, 49, 41, 37, 43, 31, 58, 22, 38, 46, 34, 42, 76, 36, 4, 28, 64, 48, 16, 44, 70, 32, 52, 50, 10, 68, 12, 66, 14, 30, 73, 19, 61, 51,
    47, 35, 33, 55, 65, 45, 25, 15, 7, 29, 59, 57, 21, 1, 27, 53, 69, 77, 23, 79, 5, 9, 75, 63, 11, 3, 17, 71, 60, 20, 24, 56, 80, 8, 72, 6, 0, 74,
    62, 26, 18, 2, 54, 78,
    ]),
// 2
    (&[0, 0, 1, 1, 7, 24, 15, 19, 14], &[
    40, 67, 13, 41, 37, 39, 31, 43, 49, 34, 22, 46, 42, 48, 38, 12, 58, 64, 4, 36, 70, 68, 32, 16, 50, 28, 14, 30, 10, 76, 52, 44, 66, 47, 65, 19, 33,
    61, 75, 71, 25, 29, 79, 15, 1, 11, 55, 73, 59, 21, 7, 17, 5, 3, 27, 69, 63, 45, 53, 23, 9, 51, 57, 35, 77, 60, 20, 56, 0, 24, 26, 80, 6, 62, 18,
    8, 72, 54, 2, 74, 78,
    ]),
// 3
    (&[1, 0, 0, 4, 2, 6, 3, 5, 15, 15, 8, 9, 3, 3, 5, 2], &[
    0, 27, 1, 9, 3, 36, 4, 12, 10, 30, 13, 28, 39, 40, 31, 37, 54, 2, 5, 63, 48, 7, 16, 45, 14, 66, 6, 21, 15, 18, 11, 57, 49, 22, 42, 43, 46, 33, 34,
    19, 67, 41, 64, 32, 8, 17, 75, 51, 29, 55, 25, 72, 52, 38, 58, 44, 76, 24, 23, 35, 73, 69, 78, 26, 79, 70, 50, 53, 20, 60, 47, 61, 68, 65, 80, 77,
    71, 59, 56, 74, 62,
    ]),
// 4
    (&[0, 0, 0, 10, 6, 0, 9, 21, 8, 14, 11, 2], &[
    40, 13, 37, 39, 31, 27, 36, 0, 4, 30, 28, 12, 1, 10, 3, 9, 67, 43, 49, 41, 66, 64, 48, 58, 16, 14, 42, 22, 32, 46, 38, 34, 63, 57, 45, 55, 11, 21,
    5, 15, 19, 29, 7, 33, 54, 2, 18, 6, 52, 76, 70, 44, 50, 68, 51, 75, 69, 25, 17, 73, 23, 61, 35, 79, 47, 59, 65, 53, 71, 77, 24, 72, 8, 60, 20, 56,
    80, 26, 78, 74, 62,
    ]),
// 5
    (&[1, 0, 0, 4, 4, 0, 4, 12, 12, 12, 18, 10, 4], &[
    40, 31, 49, 41, 39, 48, 32, 30, 50, 22, 42, 58, 38, 21, 59, 29, 51, 23, 57, 33, 47, 13, 67, 37, 43, 12, 52, 68, 28, 14, 66, 46, 34, 24, 60, 20,
    56, 11, 65, 25, 55, 69, 61, 15, 19, 36, 4, 77, 76, 3, 44, 75, 27, 53, 35, 5, 45, 64, 10, 16, 26, 2, 78, 54, 62, 70, 6, 18, 74, 63, 1, 7, 71, 17,
    79, 73, 9, 72, 8, 80, 0,
    ]),
// 6
    (&[0, 0, 0, 9, 0, 16, 13, 8, 23, 8, 4], &[
    40, 49, 39, 41, 31, 50, 32, 48, 30, 57, 59, 23, 21, 22, 33, 58, 47, 51, 38, 29, 42, 56, 24, 20, 60, 14, 68, 66, 34, 12, 52, 46, 28, 67, 13, 37,
    43, 69, 11, 25, 61, 65, 55, 19, 15, 70, 64, 10, 16, 45, 27, 77, 5, 3, 53, 75, 35, 36, 6, 2, 62, 18, 4, 78, 74, 26, 76, 54, 44, 9, 17, 63, 73, 71,
    79, 7, 1, 80, 8, 0, 72,
    ]),
// 7
    (&[1, 0, 2, 1, 0, 4, 5, 10, 14, 15, 8, 4], &[
    0, 8, 1, 9, 17, 10, 16, 2, 25, 11, 18, 24, 3, 19, 26, 12, 33, 13, 41, 27, 20, 4, 32, 34, 21, 42, 5, 49, 40, 14, 35, 29, 28, 43, 22, 50, 15, 30, 6,
    48, 36, 57, 37, 58, 44, 51, 23, 59, 52, 45, 38, 31, 56, 7, 53, 46, 60, 39, 47, 61, 62, 54, 55, 63,
    ]),
// 8
    (&[0, 0, 1, 5, 7, 10, 14, 15, 8, 4], &[
    9, 17, 8, 10, 1, 18, 0, 16, 2, 25, 11, 26, 19, 27, 33, 12, 34, 20, 24, 3, 35, 28, 42, 41, 21, 13, 43, 29, 36, 44, 4, 37, 32, 22, 50, 49, 14, 30,
    51, 45, 40, 52, 5, 38, 57, 58, 23, 53, 59, 15, 46, 31, 54, 60, 48, 39, 6, 61, 62, 55, 47, 56, 7, 63,
    ]),
// 9
    (&[1, 0, 2, 1, 0, 4, 3, 8, 11, 20, 31, 38, 32, 14, 4], &[
    0, 13, 1, 14, 27, 15, 26, 2, 40, 28, 16, 39, 3, 29, 41, 17, 53, 30, 18, 54, 42, 4, 52, 66, 31, 19, 43, 67, 79, 55, 5, 32, 65, 20, 44, 21, 105, 56,
    68, 80, 92, 6, 106, 34, 45, 33, 57, 118, 22, 93, 78, 69, 81, 107, 7, 119, 47, 58, 46, 8, 131, 82, 35, 70, 104, 91, 94, 132, 120, 108, 23, 95, 83,
    71, 60, 59, 48, 144, 73, 117, 109, 133, 36, 9, 145, 121, 84, 157, 61, 110, 24, 122, 134, 72, 96, 37, 25, 158, 146, 49, 74, 85, 111, 147, 10, 97,
    159, 130, 135, 62, 86, 38, 123, 124, 63, 143, 87, 50, 75, 112, 99, 161, 51, 148, 98, 160, 149, 136, 64, 100, 76, 11, 162, 88, 156, 137, 77, 101,
    125, 12, 150, 113, 126, 138, 102, 163, 89, 115, 151, 103, 90, 114, 139, 116, 127, 128, 129, 141, 165, 140, 152, 164, 153, 166, 167, 142, 154, 155,
    168,
    ]),
// 10
    (&[0, 0, 0, 3, 8, 14, 17, 25, 31, 41, 22, 8], &[
    14, 15, 27, 28, 13, 1, 16, 41, 40, 29, 42, 26, 2, 30, 54, 17, 53, 0, 55, 43, 39, 3, 56, 31, 67, 18, 66, 68, 44, 69, 57, 80, 32, 81, 52, 79, 4, 19,
    45, 70, 82, 58, 83, 93, 46, 33, 71, 106, 94, 65, 92, 5, 105, 20, 107, 95, 59, 34, 84, 96, 21, 47, 108, 60, 72, 109, 73, 97, 85, 119, 78, 86, 120,
    48, 118, 35, 6, 110, 121, 61, 132, 22, 98, 111, 122, 99, 133, 74, 134, 36, 131, 49, 123, 87, 104, 62, 91, 145, 100, 146, 136, 23, 144, 124, 7,
    112, 135, 50, 75, 113, 148, 8, 147, 37, 101, 88, 137, 63, 24, 158, 125, 159, 149, 76, 160, 150, 161, 51, 89, 117, 138, 130, 157, 9, 64, 126, 162,
    38, 114, 127, 25, 151, 163, 102, 77, 90, 139, 115, 164, 10, 103, 143, 140, 152, 153, 11, 154, 128, 141, 156, 116, 165, 142, 129, 155, 167, 12,
    166, 168,
    ]),
// 11
    (&[0, 0, 0, 2, 6, 7, 16, 59, 55, 95, 43, 6], &[
    0, 18, 288, 17, 1, 35, 19, 36, 20, 52, 53, 34, 37, 2, 54, 69, 21, 70, 38, 71, 55, 51, 3, 86, 87, 39, 72, 22, 88, 56, 89, 73, 104, 40, 103, 105,
    57, 23, 84, 67, 277, 275, 276, 106, 278, 68, 74, 4, 50, 90, 101, 279, 274, 280, 41, 121, 58, 107, 91, 118, 282, 122, 120, 281, 135, 33, 24, 75,
    283, 123, 284, 152, 273, 108, 169, 42, 92, 186, 285, 139, 138, 59, 85, 286, 203, 124, 76, 109, 125, 5, 140, 287, 220, 25, 137, 254, 93, 237, 60,
    141, 126, 43, 142, 155, 156, 271, 77, 110, 102, 157, 94, 143, 127, 26, 173, 6, 172, 154, 158, 78, 44, 159, 61, 111, 174, 144, 175, 160, 190, 27,
    119, 176, 128, 62, 95, 171, 79, 189, 223, 112, 224, 45, 272, 96, 192, 191, 161, 129, 145, 16, 81, 7, 64, 193, 222, 225, 207, 47, 226, 146, 113,
    178, 177, 240, 208, 28, 80, 188, 63, 30, 206, 130, 65, 97, 98, 242, 82, 194, 241, 209, 227, 210, 136, 195, 46, 162, 243, 115, 180, 257, 147, 163,
    244, 179, 99, 196, 239, 48, 114, 29, 229, 8, 228, 131, 211, 132, 258, 205, 116, 49, 260, 259, 31, 164, 83, 245, 149, 230, 148, 100, 66, 181, 197,
    212, 261, 262, 150, 256, 133, 153, 9, 166, 165, 213, 246, 183, 247, 214, 117, 134, 167, 263, 198, 201, 32, 182, 184, 232, 231, 200, 199, 151, 249,
    233, 217, 264, 248, 170, 215, 168, 10, 216, 187, 218, 185, 234, 13, 250, 265, 266, 202, 251, 221, 11, 235, 267, 268, 219, 238, 252, 236, 204, 253,
    14, 12, 269, 255, 15, 270,
    ]),
// 12
    (&[1, 0, 1, 3, 2, 4, 3, 5, 4, 6, 6, 6, 5, 8, 4, 7, 3, 7, 46], &[
    60, 59, 61, 58, 62, 57, 63, 56, 64, 55, 65, 66, 54, 67, 53, 68, 52, 69, 51, 70, 50, 49, 71, 72, 48, 73, 47, 74, 46, 76, 75, 77, 78, 45, 43, 44,
    79, 42, 41, 80, 40, 81, 39, 82, 38, 83, 37, 35, 85, 33, 36, 34, 84, 32, 87, 89, 30, 31, 86, 29, 26, 27, 28, 24, 88, 25, 22, 23, 90, 21, 19, 3, 1,
    2, 0, 98, 99, 100, 101, 102, 117, 97, 91, 92, 93, 94, 95, 96, 104, 111, 112, 113, 114, 115, 116, 110, 105, 106, 107, 108, 109, 118, 6, 8, 9, 10,
    5, 103, 120, 119, 4, 7, 15, 16, 18, 20, 17, 11, 12, 14, 13,
    ]),
];

const NOISE: u8 = 13;
/// 14 in opposizione di fase, 15 in fase.
const INTENSITY: u8 = 14;
const LEN: usize = 1024;
const SFB: usize = 51;

/// Com'è diviso un blocco.
#[derive(Clone, Default)]
struct Info {
    /// 0 lungo, 1 verso i corti, 2 otto corti, 3 dai corti.
    seq: u32,
    kbd: bool,
    max: usize,
    /// Quante finestre in ogni gruppo.
    groups: Vec<usize>,
}

/// Un filtro TNS: finestra, da che riga a che riga, verso, coefficienti.
struct Tns {
    from: usize,
    to: usize,
    down: bool,
    a: Vec<f32>,
}

/// Un canale letto, prima di tornare suono.
struct Chan {
    info: Info,
    book: [[u8; SFB]; 8],
    gain: [[f32; SFB]; 8],
    x: Vec<f32>,
    tns: Vec<Tns>,
}

pub struct AacDecoder {
    pub rate: u32,
    pub channels: u16,
    layout: usize,
    sfi: usize,
    books: Vec<Tree>,
    /// Inizio di ogni banda, blocchi lunghi e corti.
    bands: [Vec<usize>; 2],
    mdct: [Mdct; 2],
    /// Metà crescente delle finestre: [seno, KBD][lunga, corta].
    win: [[Vec<f32>; 2]; 2],
    /// n^(4/3).
    pow43: Vec<f32>,
    noise: u32,
    /// Coda del blocco di prima e forma della sua finestra, per canale.
    tail: Vec<(Vec<f32>, bool)>,
}

/// Ciò che dice l'AudioSpecificConfig.
pub(crate) struct Config {
    pub rate: u32,
    pub channels: usize,
    sfi: usize,
    layout: usize,
}

impl Config {
    pub fn read(config: &[u8]) -> Result<Config> {
        let mut b = Bits { b: config, pos: 0 };
        let aot = |b: &mut Bits| match b.get(5) {
            31 => 32 + b.get(6),
            t => t,
        };
        let freq = |b: &mut Bits| match b.get(4) as usize {
            15 => {
                let hz = b.get(24);
                (RATES.iter().position(|&r| r <= hz + hz / 20).unwrap_or(12), hz)
            }
            i => (i, *RATES.get(i).unwrap_or(&0)),
        };
        let mut kind = aot(&mut b);
        let (sfi, rate) = freq(&mut b);
        let layout = b.get(4) as usize;
        if kind == 5 || kind == 29 {
            // HE-AAC dichiarato: dopo la frequenza alta c'è il tipo della base.
            freq(&mut b);
            kind = aot(&mut b);
        }
        // Solo LC, a 1024 righe.
        if kind != 2 || rate == 0 || b.get(1) != 0 {
            return Err(Error::Unsupported);
        }
        if b.get(1) != 0 {
            b.get(14);
        }
        b.get(1);
        let channels = match layout {
            0 => pce(&mut b),
            1..=6 => layout,
            7 => 8,
            _ => 0,
        };
        if channels == 0 || channels > 8 || b.pos > b.b.len() * 8 {
            return Err(Error::Unsupported);
        }
        Ok(Config { rate, sfi, layout, channels })
    }
}

impl AacDecoder {
    /// `config` è l'AudioSpecificConfig del contenitore.
    pub fn new(config: &[u8]) -> Result<AacDecoder> {
        let Config { rate, sfi, layout, channels } = Config::read(config)?;
        let books = BOOKS.iter().map(|&(count, syms)| {
            let lens: Vec<u8> = (1..).zip(count).flat_map(|(l, &n)| core::iter::repeat_n(l, n as usize)).collect();
            tree(&lens, syms.iter().map(|&s| s as u32))
        });
        let starts = |w: &[u8]| w.iter().fold(vec![0], |mut v, &x| (v.push(v[v.len() - 1] + x as usize), v).1);
        let (l, s) = BANDS[sfi];
        Ok(AacDecoder {
            rate,
            channels: channels as u16,
            layout,
            sfi,
            books: books.collect(),
            bands: [starts(LONG[l]), starts(SHORT[s])],
            mdct: [Mdct::new(2 * LEN), Mdct::new(LEN / 4)],
            win: [[sine(LEN), sine(LEN / 8)], [kbd(LEN, 4.0), kbd(LEN / 8, 6.0)]],
            pow43: (0..8192).map(|n| n as f32 * cbrt(n as f64) as f32).collect(),
            noise: 1,
            tail: vec![(vec![0.0; LEN], false); channels],
        })
    }

    /// Come appena aperto: per ripartire da un altro punto.
    pub fn reset(&mut self) {
        self.tail.iter_mut().for_each(|t| t.0.fill(0.0));
    }

    /// Aggiunge a `out` i 1024 campioni per canale di un pacchetto, Q31, interlacciati nell'ordine di WAV.
    pub fn decode(&mut self, pk: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let mut b = Bits { b: pk, pos: 0 };
        let mut all: Vec<Chan> = Vec::new();
        while b.pos + 3 <= pk.len() * 8 {
            match b.get(3) {
                0 | 3 => {
                    b.get(4);
                    let mut c = self.channel(&mut b, None)?;
                    self.noise_bands(&mut c, None);
                    all.push(c);
                }
                1 => all.extend(self.pair(&mut b)?),
                4 => {
                    b.get(4);
                    let align = b.get(1);
                    let n = match b.get(8) {
                        255 => 255 + b.get(8),
                        n => n,
                    };
                    if align != 0 {
                        b.pos = b.pos.next_multiple_of(8);
                    }
                    b.pos += n as usize * 8;
                }
                5 => {
                    pce(&mut b);
                }
                6 => {
                    let n = match b.get(4) {
                        15 => 14 + b.get(8),
                        n => n,
                    };
                    b.pos += n as usize * 8;
                }
                7 => break,
                // Canale di accoppiamento: nessun codificatore noto lo usa.
                _ => return Err(Error::Unsupported),
            }
            if all.len() > self.channels as usize || b.pos > pk.len() * 8 {
                return Err(Error::Corrupt);
            }
        }
        let ch = self.channels as usize;
        let at = out.len();
        out.resize(at + LEN * ch, 0);
        let order = ORDER.get(self.layout).filter(|o| o.len() == ch);
        let mut y = vec![0f32; 2 * LEN];
        for (k, mut c) in all.into_iter().enumerate() {
            for t in &c.tns {
                t.apply(&mut c.x);
            }
            let to = order.map_or(k, |o| o.iter().position(|&x| x == k).unwrap_or(k));
            self.sound(k, &c, &mut y);
            for (o, v) in out[at + to..].iter_mut().step_by(ch).zip(&y) {
                *o = (*v * 65536.0) as i32; // la conversione satura
            }
        }
        Ok(())
    }

    fn info(&self, b: &mut Bits) -> Result<Info> {
        b.get(1);
        let (seq, kbd) = (b.get(2), b.get(1) != 0);
        let mut groups = vec![1];
        let max;
        if seq == 2 {
            max = b.get(4) as usize;
            let g = b.get(7);
            for i in (0..7).rev() {
                if g >> i & 1 != 0 {
                    *groups.last_mut().unwrap() += 1;
                } else {
                    groups.push(1);
                }
            }
        } else {
            max = b.get(6) as usize;
            // La predizione è di AAC Main.
            if b.get(1) != 0 {
                return Err(Error::Unsupported);
            }
        }
        if max >= self.bands[(seq == 2) as usize].len() {
            return Err(Error::Corrupt);
        }
        Ok(Info { seq, kbd, max, groups })
    }

    fn code(&self, b: &mut Bits, book: usize) -> Result<u32> {
        self.books[book].decode(|| b.get(1)).ok_or(Error::Corrupt)
    }

    fn channel(&self, b: &mut Bits, info: Option<&Info>) -> Result<Chan> {
        let global = b.get(8) as i32;
        let info = match info {
            Some(i) => i.clone(),
            None => self.info(b)?,
        };
        let short = info.seq == 2;
        let bands = &self.bands[short as usize];
        let mut c = Chan { book: [[0; SFB]; 8], gain: [[0.0; SFB]; 8], x: vec![0.0; LEN], tns: Vec::new(), info };
        // Quale libro usa ogni banda.
        let bits = if short { 3 } else { 5 };
        for g in 0..c.info.groups.len() {
            let mut k = 0;
            while k < c.info.max {
                let book = b.get(4) as u8;
                let from = k;
                loop {
                    let n = b.get(bits);
                    k += n as usize;
                    if n + 1 != 1 << bits {
                        break;
                    }
                }
                if book == 12 || k > c.info.max || k == from && b.pos > b.b.len() * 8 {
                    return Err(Error::Corrupt);
                }
                c.book[g][from..k].fill(book);
            }
        }
        // Fattori di scala, posizioni dell'intensità, energie del rumore: ognuno per differenze.
        let (mut scale, mut place, mut hiss) = (global, 0, global - 90);
        let mut first = true;
        for g in 0..c.info.groups.len() {
            for k in 0..c.info.max {
                let book = c.book[g][k];
                if book == 0 {
                    continue;
                }
                let raw = book == NOISE && core::mem::take(&mut first);
                let d = if raw { b.get(9) as i32 - 256 } else { self.code(b, 11)? as i32 - 60 };
                let (v, e) = match book {
                    NOISE => (&mut hiss, 0),
                    14 | 15 => (&mut place, 0),
                    _ => (&mut scale, 100),
                };
                *v += d;
                if !(-300..=355).contains(v) || e == 100 && !(0..=255).contains(v) {
                    return Err(Error::Corrupt);
                }
                c.gain[g][k] = pow2(if book >= INTENSITY { -*v } else { *v - e });
            }
        }
        let mut pulses = Vec::new();
        if b.get(1) != 0 {
            let n = b.get(2);
            let mut at = *bands.get(b.get(6) as usize).filter(|_| !short).ok_or(Error::Corrupt)?;
            for _ in 0..=n {
                at += b.get(5) as usize;
                pulses.push((at, b.get(4) as i32));
            }
        }
        if b.get(1) != 0 {
            self.tns(b, &mut c);
        }
        // Il controllo di guadagno è di AAC SSR.
        if b.get(1) != 0 {
            return Err(Error::Unsupported);
        }
        self.lines(b, &mut c, &pulses)?;
        Ok(c)
    }

    fn tns(&self, b: &mut Bits, c: &mut Chan) {
        let short = c.info.seq == 2;
        let bands = &self.bands[short as usize];
        let top = c.info.max.min(TNS_TOP[self.sfi][short as usize] as usize);
        for w in 0..if short { 8 } else { 1 } {
            let n = b.get(2 - short as u32);
            let fine = if n > 0 { b.get(1) } else { 0 };
            let mut end = bands.len() - 1;
            for _ in 0..n {
                let to = end;
                end = end.saturating_sub(b.get(if short { 4 } else { 6 }) as usize);
                let order = b.get(if short { 3 } else { 5 });
                if order == 0 {
                    continue;
                }
                let down = b.get(1) != 0;
                let bits = fine + 3 - b.get(1);
                let half = (1 << (fine + 2)) as f32;
                let mut a: Vec<f32> = Vec::new();
                for _ in 0..order {
                    // Dai coefficienti di riflessione a quelli del filtro.
                    let v = (b.get(bits) << (32 - bits)) as i32 >> (32 - bits);
                    let r = m::sin(v as f32 * FRAC_PI_2 / if v >= 0 { half - 0.5 } else { half + 0.5 });
                    let back: Vec<f32> = a.iter().rev().map(|x| x * r).collect();
                    a.iter_mut().zip(back).for_each(|(x, y)| *x += y);
                    a.push(r);
                }
                a.truncate(if short { 7 } else { 12 });
                let (from, to) = (bands[end.min(top)] + w * 128, bands[to.min(top)] + w * 128);
                c.tns.push(Tns { from, to, down, a });
            }
        }
    }

    /// Le righe dello spettro: codici, segni, fughe, poi la potenza 4/3 e il guadagno della banda.
    fn lines(&self, b: &mut Bits, c: &mut Chan, pulses: &[(usize, i32)]) -> Result<()> {
        let bands = &self.bands[(c.info.seq == 2) as usize];
        let mut first = 0;
        for (g, &wins) in c.info.groups.iter().enumerate() {
            for k in 0..c.info.max {
                let book = c.book[g][k] as usize;
                if book == 0 || book >= NOISE as usize {
                    continue;
                }
                let gain = c.gain[g][k];
                let (dim, modulo, off) = match book {
                    1 | 2 => (4, 3, 1),
                    3 | 4 => (4, 3, 0),
                    5 | 6 => (2, 9, 4),
                    7 | 8 => (2, 8, 0),
                    9 | 10 => (2, 13, 0),
                    _ => (2, 17, 0),
                };
                for w in first..first + wins {
                    for at in (bands[k]..bands[k + 1]).step_by(dim) {
                        let mut s = self.code(b, book - 1)? as i32;
                        let mut q = [0i32; 4];
                        for v in q[..dim].iter_mut().rev() {
                            *v = s % modulo - off;
                            s /= modulo;
                        }
                        if off == 0 {
                            for v in q[..dim].iter_mut().filter(|v| **v != 0) {
                                *v *= 1 - 2 * b.get(1) as i32;
                            }
                        }
                        if book == 11 {
                            for v in q[..2].iter_mut().filter(|v| v.abs() == 16) {
                                let mut n = 4;
                                while b.get(1) != 0 {
                                    n += 1;
                                    if n > 12 {
                                        return Err(Error::Corrupt);
                                    }
                                }
                                *v = v.signum() * (b.get(n) as i32 + (1 << n));
                            }
                        }
                        for (i, v) in q[..dim].iter_mut().enumerate() {
                            for p in pulses.iter().filter(|p| p.0 == at + i) {
                                *v += if *v > 0 { p.1 } else { -p.1 };
                            }
                            let a = self.pow43[v.unsigned_abs().min(8191) as usize] * gain;
                            c.x[w * 128 + at + i] = if *v < 0 { -a } else { a };
                        }
                    }
                }
            }
            first += wins;
        }
        Ok(())
    }

    /// Rumore al posto delle righe, con l'energia chiesta. `same`: le bande in cui un canale prende il
    /// rumore dell'altro.
    fn noise_bands(&mut self, c: &mut Chan, same: Option<(&Chan, &[[bool; SFB]; 8])>) {
        let bands = &self.bands[(c.info.seq == 2) as usize];
        let mut first = 0;
        for (g, &wins) in c.info.groups.iter().enumerate() {
            for k in (0..c.info.max).filter(|&k| c.book[g][k] == NOISE) {
                for w in first..first + wins {
                    let r = w * 128 + bands[k]..w * 128 + bands[k + 1];
                    let x = &mut c.x[r.clone()];
                    match same {
                        Some((o, ms)) if ms[g][k] && o.book[g][k] == NOISE => x.copy_from_slice(&o.x[r]),
                        _ => x.iter_mut().for_each(|v| {
                            self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            *v = self.noise as i32 as f32 / 2_147_483_648.0;
                        }),
                    }
                    let e: f32 = x.iter().map(|v| v * v).sum();
                    let f = c.gain[g][k] / m::sqrt(e.max(1e-20));
                    x.iter_mut().for_each(|v| *v *= f);
                }
            }
            first += wins;
        }
    }

    fn pair(&mut self, b: &mut Bits) -> Result<[Chan; 2]> {
        b.get(4);
        let mut ms = [[false; SFB]; 8];
        let common = if b.get(1) != 0 { Some(self.info(b)?) } else { None };
        if let Some(i) = &common {
            let how = b.get(2);
            for m in ms[..i.groups.len()].iter_mut().flat_map(|m| &mut m[..i.max]) {
                *m = how == 2 || how == 1 && b.get(1) != 0;
            }
        }
        let mut l = self.channel(b, common.as_ref())?;
        let mut r = self.channel(b, common.as_ref())?;
        self.noise_bands(&mut l, None);
        self.noise_bands(&mut r, Some((&l, &ms)));
        let bands = &self.bands[(r.info.seq == 2) as usize];
        let mut first = 0;
        for (g, &wins) in r.info.groups.iter().enumerate() {
            for k in 0..r.info.max {
                let (a, b) = (l.book[g][k], r.book[g][k]);
                let intensity = b >= INTENSITY && common.is_some();
                let turn = (b == INTENSITY) != ms[g][k];
                for i in (first..first + wins).flat_map(|w| w * 128 + bands[k]..w * 128 + bands[k + 1]) {
                    if intensity {
                        r.x[i] = l.x[i] * if turn { -r.gain[g][k] } else { r.gain[g][k] };
                    } else if ms[g][k] && a < NOISE && b < NOISE {
                        (l.x[i], r.x[i]) = (l.x[i] + r.x[i], l.x[i] - r.x[i]);
                    }
                }
            }
            first += wins;
        }
        Ok([l, r])
    }

    /// Dallo spettro ai campioni: `y[..1024]` esce, il resto aspetta il blocco dopo.
    fn sound(&mut self, ch: usize, c: &Chan, y: &mut [f32]) {
        let (tail, before) = &mut self.tail[ch];
        // Forma della metà che sale (quella del blocco di prima) e della metà che scende.
        let (up, down) = (&self.win[*before as usize], &self.win[c.info.kbd as usize]);
        let q = LEN / 8;
        let flat = (LEN - q) / 2;
        if c.info.seq == 2 {
            y.fill(0.0);
            let mut z = [0f32; LEN / 4];
            for w in 0..8 {
                self.mdct[1].inverse(&c.x[w * q..(w + 1) * q], &mut z);
                let rise = if w == 0 { &up[1] } else { &down[1] };
                for i in 0..q {
                    y[flat + w * q + i] += z[i] * rise[i] / q as f32;
                    y[flat + (w + 1) * q + i] += z[q + i] * down[1][q - 1 - i] / q as f32;
                }
            }
        } else {
            self.mdct[0].inverse(&c.x, y);
            let edge = |win: &[Vec<f32>; 2], short: bool, i: usize| match short {
                false => win[0][i],
                true if i < flat => 0.0,
                true if i < flat + q => win[1][i - flat],
                true => 1.0,
            };
            for i in 0..LEN {
                y[i] *= edge(up, c.info.seq == 3, i) / LEN as f32;
                y[2 * LEN - 1 - i] *= edge(down, c.info.seq == 1, i) / LEN as f32;
            }
        }
        y.iter_mut().zip(tail.iter()).for_each(|(y, t)| *y += t);
        tail.copy_from_slice(&y[LEN..]);
        *before = c.info.kbd;
    }
}

impl crate::codec::AudioDecoder for AacDecoder {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn samples(&self, _: &[u8]) -> usize {
        LEN
    }
    /// Un pacchetto, per la sovrapposizione.
    fn warm(&self) -> (usize, usize) {
        (LEN, 0)
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        AacDecoder::decode(self, p, out)
    }
    fn reset(&mut self) {
        AacDecoder::reset(self);
    }
}

impl Tns {
    /// Filtro a soli poli sulle righe, in su o in giù.
    fn apply(&self, x: &mut [f32]) {
        for n in 0..self.to.saturating_sub(self.from) {
            let at = |k: usize| if self.down { self.to - 1 - k } else { self.from + k };
            let past: f32 = self.a.iter().take(n).enumerate().map(|(j, a)| a * x[at(n - 1 - j)]).sum();
            x[at(n)] -= past;
        }
    }
}

/// Descrizione del programma: serve solo sapere quanti canali ha.
fn pce(b: &mut Bits) -> usize {
    b.get(4 + 2 + 4);
    let [front, side, back] = [4; 3].map(|n| b.get(n));
    let (lfe, data, cc) = (b.get(2), b.get(3), b.get(4));
    for n in [4, 4, 3] {
        if b.get(1) != 0 {
            b.get(n);
        }
    }
    let pairs: u32 = (0..front + side + back).map(|_| b.get(5) >> 4).sum();
    b.pos += (4 * (lfe + data) + 5 * cc) as usize;
    b.pos = b.pos.next_multiple_of(8);
    let text = b.get(8) as usize;
    b.pos += text * 8;
    (front + side + back + lfe + pairs) as usize
}

/// 2^(v/4).
fn pow2(v: i32) -> f32 {
    const Q: [f32; 4] = [1.0, 1.189_207_1, core::f32::consts::SQRT_2, 1.681_792_8];
    Q[v.rem_euclid(4) as usize] * f32::from_bits(((v.div_euclid(4) + 127).clamp(1, 254) as u32) << 23)
}

fn cbrt(x: f64) -> f64 {
    let mut y = if x > 512.0 { 14.0 } else { 4.0 };
    for _ in 0..12 {
        y -= (y * y * y - x) / (3.0 * y * y);
    }
    if x == 0.0 { 0.0 } else { y }
}

fn sine(n: usize) -> Vec<f32> {
    (0..n).map(|i| m::sin(PI * (2 * i + 1) as f32 / (4 * n) as f32)).collect()
}

/// Finestra Kaiser-Bessel derivata: radice della somma progressiva di un Kaiser.
pub(super) fn kbd(n: usize, alpha: f64) -> Vec<f32> {
    let k: Vec<f64> = (0..=n)
        .map(|i| {
            // I0(πα √(1−t²)): la serie vuole solo il quadrato.
            let t = 2.0 * i as f64 / n as f64 - 1.0;
            let q = core::f64::consts::PI * alpha / 2.0;
            let q = q * q * (1.0 - t * t);
            (1..50).fold((1.0, 1.0), |(s, p), j| {
                let p = p * q / (j * j) as f64;
                (s + p, p)
            }).0
        })
        .collect();
    let all: f64 = k.iter().sum();
    let mut sum = 0.0;
    k[..n].iter().map(|v| (sum += v, m::sqrt((sum / all) as f32)).1).collect()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::format;

    /// Flussi di ffmpeg con blocchi lunghi e corti, M/S, PNS, TNS, mono, 32 kHz e 5.1: la differenza dalla
    /// sua decodifica (`.s16`, senza il pacchetto d'avvio) è al massimo di un'unità a 16 bit. In `full`
    /// i due canali hanno lo stesso rumore, come vuole lo standard, e ffmpeg ne tira due: lì si
    /// confronta l'energia.
    #[test]
    fn come_ffmpeg() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/aac_");
        for n in ["lc", "hi", "tnsonly", "pnsonly", "full", "mono", "51"] {
            let d = crate::container::demux(&std::fs::read(format!("{dir}{n}.m4a")).unwrap()).unwrap();
            let mut dec = AacDecoder::new(&d.tracks[0].codec_private).unwrap();
            dec.noise = 0x1f2e_3d4c; // il rumore è a sorte: lo stesso inizio di ffmpeg
            let mut got = Vec::new();
            d.packets.iter().for_each(|p| dec.decode(&p.data, &mut got).unwrap());
            let want = std::fs::read(format!("{dir}{n}.s16")).unwrap();
            let want: Vec<i32> = want.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32).collect();
            let got: Vec<i32> = got[LEN * dec.channels as usize..].iter().map(|x| x.saturating_add(1 << 15) >> 16).collect();
            assert!(got.len() >= want.len(), "{n}");
            let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).max().unwrap();
            let energy = |v: &[i32], c: usize| v[..want.len()].iter().skip(c).step_by(2).map(|&x| (x as f64).powi(2)).sum::<f64>();
            let near = (0..2).all(|c| (energy(&got, c) / energy(&want, c) - 1.0).abs() < 0.01);
            assert!(if n == "full" { near } else { worst <= 1 }, "{n}: {worst}");
        }
    }
}
