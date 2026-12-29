//! Dalla voce al testo con Whisper base (MIT, OpenAI) a 8 bit sul nostro esecutore ONNX. Il suono entra a 16 kHz, a
//! finestre di 30 secondi; la lingua la riconosce il modello. Un pezzo di parola a passo: chi chiama resta vivo.
use crate::onnx::{Net, Tensor};
use crate::Team;
use alloc::{string::String, vec, vec::Vec};
use core::f32::consts::PI;

pub const HZ: usize = 16000;
/// Campioni di una finestra.
pub const FINESTRA: usize = 30 * HZ;
const N: usize = 400;
const SALTO: usize = 160;
const QUADRI: usize = 3000;
const BANDE: usize = 80;
const BINS: usize = N / 2 + 1;

const INIZIO: u32 = 50258;
const FINE: u32 = 50257;
const LINGUE: core::ops::Range<usize> = 50259..50358;
const TRASCRIVI: u32 = 50359;
const SENZA_TEMPI: u32 = 50363;
/// Pezzi al massimo per finestra (il modello ne regge 448).
const PEZZI: usize = 224;

pub struct Ascolto<'a> {
    codifica: Net<'a>,
    decodifica: Net<'a>,
    /// I byte di ogni pezzo di parola.
    pezzi: Vec<Vec<u8>>,
}

/// Una finestra in ascolto.
pub struct Finestra {
    suono: Tensor,
    memo: Vec<Option<Tensor>>,
    ids: Vec<u32>,
    /// Byte di una lettera non ancora intera.
    resto: Vec<u8>,
}

impl<'a> Ascolto<'a> {
    pub fn new(encoder: &'a [u8], decoder: &'a [u8], vocab: &str) -> Option<Ascolto<'a>> {
        Some(Ascolto { codifica: Net::new(encoder)?, decodifica: Net::new(decoder)?, pezzi: vocabolario(vocab)? })
    }

    /// Codifica al massimo [`FINESTRA`] campioni (il resto è silenzio).
    pub fn finestra(&self, campioni: &[f32], team: &dyn Team) -> Option<Finestra> {
        let suono = self.codifica.run(spettro(campioni), team)?;
        Some(Finestra { suono, memo: Vec::new(), ids: vec![INIZIO], resto: Vec::new() })
    }

    /// Il prossimo pezzo di testo in `out`; `false` quando la finestra è finita.
    pub fn passo(&self, f: &mut Finestra, out: &mut String, team: &dyn Team) -> Option<bool> {
        let ids = Tensor::new(&[1, f.ids.len()], f.ids.iter().map(|&i| i as f32).collect());
        let y = self.decodifica.next(("input_ids", ids), ("encoder_hidden_states", &f.suono), &mut f.memo, team)?;
        // All'inizio si sceglie la lingua, poi il testo (senza tempi né altri segni speciali).
        let from = if f.ids.len() == 1 { LINGUE } else { 0..FINE as usize + 1 };
        let best = from.clone().zip(y.v.get(from)?).fold((FINE as usize, f32::MIN), |m, (i, &v)| if v > m.1 { (i, v) } else { m }).0 as u32;
        if f.ids.len() == 1 {
            f.ids.extend([best, TRASCRIVI, SENZA_TEMPI]);
            return Some(true);
        }
        // Un pezzo ripetuto senza fine è il modello che si è incantato.
        if best == FINE || f.ids.len() >= PEZZI || f.ids.ends_with(&[best; 8]) {
            return Some(false);
        }
        f.ids.push(best);
        f.resto.extend_from_slice(self.pezzi.get(best as usize)?);
        let ok = match core::str::from_utf8(&f.resto) {
            Ok(_) => f.resto.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => f.resto.len(),
        };
        let testo = String::from_utf8_lossy(&f.resto[..ok]);
        // Il primo pezzo di testo (dopo i quattro segni d'avvio) porta uno spazio davanti.
        out.push_str(if f.ids.len() == 5 { testo.trim_start() } else { &testo });
        f.resto.drain(..ok);
        Some(true)
    }
}

/// Il suono registrato a `hz` campioni al secondo, portato a [`HZ`] (interpolazione fra vicini).
pub fn a_16k(s: &[f32], hz: usize) -> Vec<f32> {
    (0..s.len() * HZ / hz.max(1))
        .map(|i| {
            let at = i as u64 * hz as u64;
            let (k, f) = ((at / HZ as u64) as usize, (at % HZ as u64) as f32 / HZ as f32);
            s[k] + (s.get(k + 1).copied().unwrap_or(s[k]) - s[k]) * f
        })
        .collect()
}

/// `vocab.json`: `{"pezzo": numero, …}`, coi byte scritti come caratteri (come in GPT-2).
fn vocabolario(json: &str) -> Option<Vec<Vec<u8>>> {
    // Il carattere di ogni byte: se stesso se si stampa, se no i primi liberi da 256.
    let mut byte = [0u8; 512];
    let mut extra = 256;
    for b in 0..256usize {
        if matches!(b, 33..=126 | 161..=172 | 174..=255) {
            byte[b] = b as u8;
        } else {
            byte[extra] = b as u8;
            extra += 1;
        }
    }
    let mut out = vec![Vec::new(); FINE as usize];
    let mut c = json.chars();
    while c.by_ref().any(|c| c == '"') {
        let mut pezzo = Vec::new();
        loop {
            let k = match c.next()? {
                '"' => break,
                '\\' => match c.next()? {
                    'u' => (0..4).try_fold(0, |v, _| Some(v * 16 + c.next()?.to_digit(16)?))?,
                    k => k as u32,
                },
                k => k as u32,
            };
            pezzo.push(*byte.get(k as usize)?);
        }
        let digits = c.as_str().trim_start_matches([':', ' ']);
        let id: usize = digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())].parse().ok()?;
        if let Some(slot) = out.get_mut(id) {
            *slot = pezzo;
        }
    }
    Some(out)
}

/// Da hertz alla scala mel (quella di Slaney) e ritorno.
fn mel(f: f32) -> f32 {
    if f < 1000.0 { f * 3.0 / 200.0 } else { 15.0 + libm::logf(f / 1000.0) * 27.0 / libm::logf(6.4) }
}
fn hertz(m: f32) -> f32 {
    if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * libm::expf((m - 15.0) * libm::logf(6.4) / 27.0) }
}

/// Lo spettrogramma che il modello si aspetta: [1, 80 bande, 3000 quadri].
fn spettro(campioni: &[f32]) -> Tensor {
    let campioni = &campioni[..campioni.len().min(FINESTRA)];
    let punti: Vec<f32> = (0..BANDE + 2).map(|i| hertz(mel(8000.0) * i as f32 / (BANDE + 1) as f32)).collect();
    let filtri: Vec<f32> = (0..BANDE * BINS)
        .map(|i| {
            let (b, f) = (i / BINS, (i % BINS) as f32 * (HZ / N) as f32);
            let (a, c, z) = (punti[b], punti[b + 1], punti[b + 2]);
            ((f - a) / (c - a)).min((z - f) / (z - c)).max(0.0) * 2.0 / (z - a)
        })
        .collect();
    let giro: Vec<(f32, f32)> = (0..N).map(|i| (libm::cosf(2.0 * PI * i as f32 / N as f32), libm::sinf(2.0 * PI * i as f32 / N as f32))).collect();
    // Il campione `i`, col suono specchiato ai due bordi e silenzio dopo la fine.
    let at = |i: isize| {
        let i = i.unsigned_abs();
        let i = if i >= FINESTRA { 2 * FINESTRA - 2 - i } else { i };
        campioni.get(i).copied().unwrap_or(0.0)
    };
    let mut out = vec![-10.0; BANDE * QUADRI];
    let mut q = [0.0; N];
    let mut p = [0.0; BINS];
    for t in 0..QUADRI {
        let start = (t * SALTO) as isize - (N / 2) as isize;
        // Il silenzio in coda resta a -10 (il logaritmo del minimo).
        if start >= campioni.len() as isize && start + (N as isize) < FINESTRA as isize {
            continue;
        }
        q.iter_mut().enumerate().for_each(|(i, v)| *v = at(start + i as isize) * (0.5 - 0.5 * giro[i].0));
        for (k, p) in p.iter_mut().enumerate() {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &v) in q.iter().enumerate() {
                let (c, s) = giro[i * k % N];
                re += v * c;
                im += v * s;
            }
            *p = re * re + im * im;
        }
        for b in 0..BANDE {
            let e: f32 = filtri[b * BINS..][..BINS].iter().zip(&p).map(|(a, b)| a * b).sum();
            out[b * QUADRI + t] = libm::log10f(e.max(1e-10));
        }
    }
    let top = out.iter().copied().fold(f32::MIN, f32::max);
    out.iter_mut().for_each(|v| *v = (v.max(top - 8.0) + 4.0) / 4.0);
    Tensor::new(&[1, BANDE, QUADRI], out)
}
