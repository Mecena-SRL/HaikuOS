//! La lingua («IPC3») del firmware SOF per i portatili Intel di prima dell'undicesima generazione: ogni messaggio è una lunghezza,
//! un comando e un corpo, e la risposta torna nella stessa casella. Qui ci sono i messaggi che servono ai microfoni: una catena sola
//! di tre pezzi, i microfoni, un serbatoio e il flusso verso il computer. Il firmware calcola da sé i filtri.
//!
//! Forma e ordine dei messaggi sono di Linux (`sound/soc/sof/ipc3-*.c`, `include/sound/sof`), i valori delle topologie di Intel
//! (`sof-hda-generic-2ch` e `-4ch`): GPL-2.0-only OR BSD-3-Clause, Copyright Intel Corporation, usati secondo la BSD-3-Clause
//! (`haudio/LICENSE-linux`).

use alloc::{vec, vec::Vec};

/// Il firmware si presenta.
pub const HELLO: u32 = 7 << 28;

// I pezzi della catena, coi numeri che diamo noi.
const PIPE: u32 = 1;
const MICS: u32 = 2;
const TANK: u32 = 3;
const HOST: u32 = 4;

/// Costruire e togliere pezzi, il flusso, il collegamento.
const PART: u32 = 3 << 28;
const STREAM: u32 = 6 << 28;
const LINK: u32 = 8 << 28 | 1 << 16;

/// I nomi dei due moduli del firmware.
pub const MICS_ID: [u32; 4] = [0xC2B0_0D27, 0x4150_FFBC, 0x5C24_1AA5, 0x4BE5_C579];
pub const HOST_ID: [u32; 4] = [0x8B9D_100C, 0x418F_6D78, 0xE8E0_A390, 0x2B85_D005];

fn msg(cmd: u32, body: &[u32]) -> Vec<u32> {
    [&[4 * body.len() as u32 + 8, cmd], body].concat()
}

/// Un pezzo: numero, genere, blocchi che dà e che prende, campioni, ciò che è solo suo, nome.
fn part(id: u32, kind: u32, [give, take]: [u32; 2], fmt: u32, own: &[u32], name: &[u32]) -> Vec<u32> {
    let conf = [36, 0, give, take, 0, fmt, 0, 0, 0];
    msg(PART | 1 << 16, &[&[id, kind, PIPE, 0, 16][..], &conf, own, name].concat())
}

/// Le regolazioni di `pairs` coppie di microfoni a 48 kHz e 32 bit. `when`: 1 prima di usarli, 2 dopo.
fn link(pairs: u32, when: u32) -> Vec<u32> {
    let mut b = vec![2, 0, 6 | when << 24];
    b.resize(11, 0);
    // Orologio dei microfoni fra 2,4 e 4,8 MHz, pieno dal 40 al 60%; il volume sale in 200 ms.
    b.extend([0, 1, 2_400_000, 4_800_000, 48_000, 0, 32, 60 << 16 | 40, pairs, 0, 0, 200, 0, 0, 0, 0, 0]);
    for i in 0..4 {
        b.extend(if i < pairs { [0, 1 << 16 | i, 1, 0, 0, 0] } else { [0; 6] });
    }
    msg(LINK, &b)
}

/// Costruisce la catena e la prepara: `pairs` coppie di microfoni, sul flusso `tag`, in un anello di `size` byte ad `at`.
pub fn open(pairs: u32, tag: u32, at: u32, size: u32) -> Vec<Vec<u32>> {
    let ch = 2 * pairs;
    // Un millisecondo per volta, a tempo; nel serbatoio ce ne stanno due.
    let tank = 2 * 48 * 4 * ch;
    let mut stream = vec![HOST, 0, 0, 0, 84, 0, at, size.div_ceil(4096), size, 0, 0, 0, 1, 2, 0, 48_000, ch << 16 | tag, 4 << 16 | 4, size / 2, 1];
    stream.resize(25, 0);
    vec![
        msg(PART | 0x10 << 16, &[PIPE, PIPE, MICS, 0, 1000, 0, 5000, 0, 0, 1]),
        part(MICS, 2, [2, 0], 2, &[1, 0, 2, 0], &MICS_ID),
        link(pairs, 1),
        msg(PART | 0x20 << 16, &[TANK, 12, PIPE, 0, 0, tank, 0x71, 0, 0]),
        part(HOST, 1, [0, 2], 0, &[1, 0, 0], &HOST_ID),
        msg(PART | 3 << 16, &[MICS, TANK]),
        msg(PART | 3 << 16, &[TANK, HOST]),
        msg(PART | 0x13 << 16, &[PIPE]),
        msg(STREAM | 1 << 16, &stream),
    ]
}

/// Parte, o si ferma.
pub fn run(on: bool) -> Vec<u32> {
    msg(STREAM | if on { 4 } else { 5 } << 16, &[HOST])
}

/// Toglie tutto, da fermo.
pub fn shut(pairs: u32) -> Vec<Vec<u32>> {
    let free = |what: u32, id| msg(PART | what << 16, &[id]);
    vec![msg(STREAM | 3 << 16, &[HOST]), link(pairs, 2), free(2, MICS), free(0x21, TANK), free(2, HOST), free(0x11, PIPE)]
}
