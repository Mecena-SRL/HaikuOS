//! Potenza di trasmissione (`ath9k_hw_4k_set_txpower` di ath9k, `eeprom_4k.c` ed `eeprom.c`,
//! ISC, vedi l'intestazione di `ar9271.rs`): potenza per velocità dalle tabelle dell'EEPROM,
//! limitata dai margini di banda (CTL), e curva del rilevatore di potenza (PDADC).
//! Senza banca dati regolamentare: dominio "nessun CTL" (si prende il minimo di tutti i CTL
//! della modalità), tetto 20 dBm, controllo per pacchetto (TPC) spento.
//! Differenza voluta: le tabelle di potenza si leggono con 3 voci (quelle dell'EEPROM 4k);
//! ath9k ne legge 4 e oltre l'ultimo pilota (solo 2484 MHz) sconfina nella tabella dopo;
//! le curve del rilevatore si fermano a 64 punti, dove ath9k scriverebbe fuori dalla tabella.
//! Provato contro l'originale C su 285 EEPROM casuali: uguale salvo i due casi detti.

use super::reset::{rmw, synth_center, Chan};
use super::{Eeprom, HwError, Regs};

/// Tetto e limite in mezzi dB (`MAX_RATE_POWER`, 20 dBm).
const MAX: u16 = 63;
const LIMIT: u16 = 40;
/// `AR_PHY_TPCRG1`, `AR_PHY_TPCRG5`, prima parola PDADC, `AR_PHY_POWER_TX_RATE_MAX`.
const TPCRG1: u32 = 0xa258;
const TPCRG5: u32 = 0xa26c;
const PDADC: u32 = 0xa280;
const RATE_MAX: u32 = 0x993c;
/// `AR_PHY_POWER_TX_RATE1..9`.
const RATE: [u32; 9] = [0x9934, 0x9938, 0xa234, 0xa238, 0xa38c, 0xa390, 0xa3cc, 0xa3d0, 0xa3d4];

/// Frequenza di un "fbin" a 2,4 GHz (`ath9k_hw_fbin2freq`).
fn freq(b: u8) -> i32 {
    2300 + b as i32
}

/// `ath9k_hw_interpolate`.
fn interp(t: i32, sl: i32, sr: i32, tl: i32, tr: i32) -> i32 {
    if sl == sr { tl } else { ((t - sl) * tr + (sr - t) * tl) / (sr - sl) }
}

/// Potenze obiettivo per `n` velocità a `f` MHz, dalla tabella a `off` di 3 voci da 1+n byte
/// (`ath9k_hw_get_{legacy_,}target_powers`).
fn target(e: &Eeprom, off: usize, n: usize, f: i32) -> [u16; 8] {
    let ch = |i: usize| e.u8(off + i * (1 + n));
    let (mut l, mut r) = (0, 0);
    if f > freq(ch(0)) {
        let mut i = 0;
        loop {
            if i == 3 || ch(i) == 0xFF {
                (l, r) = (i - 1, i - 1);
                break;
            }
            if f == freq(ch(i)) {
                (l, r) = (i, i);
                break;
            }
            if i > 0 && f < freq(ch(i)) && f > freq(ch(i - 1)) {
                (l, r) = (i - 1, i);
                break;
            }
            i += 1;
        }
    }
    let mut out = [0; 8];
    for (k, o) in out.iter_mut().enumerate().take(n) {
        let p = |i: usize| e.u8(off + i * (1 + n) + 1 + k) as i32;
        *o = interp(f, freq(ch(l)), freq(ch(r)), p(l), p(r)) as u8 as u16;
    }
    out
}

/// Margine di banda del CTL `i` a `f` MHz (`ath9k_hw_get_max_edge_power`, catena unica).
fn edge(e: &Eeprom, i: usize, f: i32) -> u16 {
    let at = |j: usize| (e.u8(279 + i * 8 + 2 * j), e.u8(280 + i * 8 + 2 * j) as u16);
    for j in 0..4 {
        let (b, ctl) = at(j);
        if b == 0xFF {
            break;
        }
        if f == freq(b) {
            return ctl & 0x3f;
        }
        if j > 0 && f < freq(b) {
            let (pb, pc) = at(j - 1);
            return if freq(pb) < f && pc >> 6 & 3 != 0 { pc & 0x3f } else { MAX };
        }
    }
    MAX
}

/// Potenza per velocità, in mezzi dB (`ath9k_hw_set_4k_power_per_rate_table`), nell'ordine di
/// `enum ar5416_rates`: 6..54 Mb/s, CCK, XR, HT20 0..7, HT40 0..7, Dup CCK/OFDM, Ext CCK/OFDM.
fn rates(e: &Eeprom, c: Chan) -> [u16; 36] {
    let (ctl, syn) = (c.mhz as i32, synth_center(c) as i32);
    let ext = 2 * syn - ctl;
    let scaled = LIMIT.saturating_sub(e.u8(60) as u16).min(MAX);
    let mut t = [[0u16; 8]; 6]; // CCK, OFDM, HT20, CCK ext, OFDM ext, HT40
    t[0] = target(e, 183, 4, ctl);
    t[1] = target(e, 198, 4, ctl);
    t[2] = target(e, 213, 8, ctl);
    let modes: &[(u16, usize, usize, i32)] = if c.ht40.is_some() {
        t[3] = target(e, 183, 4, ext);
        t[4] = target(e, 198, 4, ext);
        t[5] = target(e, 240, 8, syn);
        &[(1, 0, 4, ctl), (2, 1, 4, ctl), (5, 2, 8, ctl), (1, 3, 1, ext), (2, 4, 1, ext), (7, 5, 8, syn)]
    } else {
        &[(1, 0, 4, ctl), (2, 1, 4, ctl), (5, 2, 8, ctl)]
    };
    // Dominio "nessun CTL": minimo dei margini di tutti i CTL della stessa modalità.
    for &(m, k, n, f) in modes {
        let mut max = MAX;
        for i in (0..12).take_while(|&i| e.u8(267 + i) != 0) {
            if e.u8(267 + i) as u16 & 0xf == m {
                max = max.min(edge(e, i, f));
            }
        }
        for v in &mut t[k][..n] {
            *v = (*v).min(max.min(scaled));
        }
    }
    let [cck, ofdm, ht20, cck_ext, ofdm_ext, ht40] = t;
    let mut r = [0u16; 36];
    r[..5].fill(ofdm[0]);
    r[5..8].copy_from_slice(&ofdm[1..4]);
    r[8..15].copy_from_slice(&[cck[0], cck[1], cck[1], cck[2], cck[2], cck[3], cck[3]]);
    r[15] = ofdm[0];
    r[16..24].copy_from_slice(&ht20);
    if c.ht40.is_some() {
        r[24..32].copy_from_slice(&ht40);
        r[32..].copy_from_slice(&[ht40[0], ht40[0], cck_ext[0], ofdm_ext[0]]);
    }
    r
}

/// Curva del rilevatore: tabella tensione→potenza tra `min` e `max` (mezzi dB ×2) dai 5
/// punti di un guadagno (`ath9k_hw_fill_vpd_table`).
fn vpd(min: i32, max: i32, pwr: [i32; 5], v: [i32; 5]) -> [i32; 64] {
    let mut out = [0; 64];
    let mut cur = min;
    for o in out.iter_mut().take(((max - min) / 2 + 1).clamp(0, 64) as usize) {
        let (mut l, mut r) = (0, 0);
        if cur > pwr[0] && cur >= pwr[4] {
            (l, r) = (4, 4);
        } else if cur > pwr[0] {
            for i in 0..4 {
                if pwr[i] == cur {
                    (l, r) = (i, i);
                    break;
                }
                if cur < pwr[i + 1] {
                    (l, r) = (i, i + 1);
                    break;
                }
            }
        }
        r = r.max(1);
        if l == 4 {
            l = 3;
        }
        *o = if pwr[l] == pwr[r] { v[l] } else { ((cur - pwr[l]) * v[r] + (pwr[r] - cur) * v[l]) / (pwr[r] - pwr[l]) } & 0xFF;
        cur += 2;
    }
    out
}

/// Confini tra i guadagni e 128 valori PDADC per la catena 0
/// (`ath9k_hw_get_gain_boundaries_pdadcs`, ramo EEPROM 4k, AR9280 e successivi).
fn pdadc(e: &Eeprom, c: Chan, gains: usize, overlap: i32) -> ([u16; 4], [u8; 128]) {
    let fbin = (synth_center(c) as i32 - 2300) as u8;
    let piers = (0..3).take_while(|&i| e.u8(120 + i) != 0xFF).count().max(1);
    let b = |i: usize| e.u8(120 + i);
    let (l, r) = if fbin <= b(0) {
        (0, 0)
    } else if fbin >= b(piers - 1) {
        (piers - 1, piers - 1)
    } else {
        (0..piers - 1).find_map(|i| (b(i) == fbin).then_some((i, i)).or((fbin < b(i + 1)).then_some((i, i + 1)))).unwrap_or((0, 0))
    };
    // Punti del pilota `p`, guadagno `g`: 5 potenze poi 5 tensioni.
    let pts = |p: usize, g: usize, v: usize| core::array::from_fn(|j| e.u8(123 + p * 20 + v * 10 + g * 5 + j) as i32);
    let (mut minp, mut maxp, mut tab) = ([0i32; 2], [0i32; 2], [[0i32; 64]; 2]);
    for g in 0..gains {
        let (pl, pr) = (pts(l, g, 0), pts(r, g, 0));
        if l == r {
            (minp[g], maxp[g]) = (pl[0], pl[4]);
            tab[g] = vpd(minp[g], maxp[g], pl, pts(l, g, 1));
        } else {
            (minp[g], maxp[g]) = (pl[0].max(pr[0]), pl[4].min(pr[4]));
            let (tl, tr) = (vpd(minp[g], maxp[g], pl, pts(l, g, 1)), vpd(minp[g], maxp[g], pr, pts(r, g, 1)));
            for j in 0..(((maxp[g] - minp[g]) / 2 + 1).clamp(0, 64) as usize) {
                tab[g][j] = interp(fbin as i32, b(l) as i32, b(r) as i32, tl[j], tr[j]) & 0xFF;
            }
        }
    }
    let (mut bnd, mut out, mut k) = ([58u16; 4], [0u8; 128], 0);
    for g in 0..gains {
        let t = &tab[g];
        bnd[g] = (if g + 1 == gains { maxp[g] / 2 } else { (maxp[g] + minp[g + 1]) / 4 } as u16).min(MAX);
        let mut ss = if g == 0 { -(minp[0] / 2) } else { bnd[g - 1] as i32 - minp[g] / 2 - overlap + 1 } as i16 as i32;
        let step = (t[1] - t[0]).max(1);
        while ss < 0 && k < 127 {
            out[k] = (t[0] + ss * step).max(0) as u8;
            (k, ss) = (k + 1, ss + 1);
        }
        let size = (((maxp[g] - minp[g]) / 2 + 1) as u8 as usize).clamp(2, 64);
        let tgt = (bnd[g] as i32 + overlap - minp[g] / 2) as u8 as i32;
        let maxi = tgt.min(size as i32);
        while ss < maxi && k < 127 {
            out[k] = t[ss as usize] as u8;
            (k, ss) = (k + 1, ss + 1);
        }
        let step = (t[size - 1] - t[size - 2]).max(1);
        while tgt >= maxi && ss <= tgt && k < 127 {
            out[k] = (t[size - 1] + (ss - maxi + 1) * step).min(255) as u8;
            (k, ss) = (k + 1, ss + 1);
        }
    }
    let last = if k > 0 { out[k - 1] } else { 0 };
    out[k.max(1)..].fill(last);
    (bnd, out)
}

/// Potenza di trasmissione sul canale (in `ath9k_hw_reset`, fine di `ar5008_hw_process_ini`).
pub async fn set<R: Regs>(r: &mut R, e: &Eeprom, c: Chan) -> Result<(), HwError> {
    let minor = e.u16(4) & 0xFFF;
    let overlap = if minor >= 2 { e.u8(76) as u32 } else { r.read(TPCRG5).await.ok_or(HwError::Io)? & 0xF };
    // Guadagni del rilevatore scelti nell'EEPROM (al più 2, dal più alto).
    let mask = e.u8(72);
    let mut g = [0u32; 2];
    let mut n = 0;
    for i in (0..4).rev() {
        if mask >> i & 1 != 0 && n < 2 {
            g[n] = i;
            n += 1;
        }
    }
    rmw(r, TPCRG1, ((n as u32).wrapping_sub(1) & 3) << 14 | g[0] << 16 | g[1] << 18, 0x3F_C000).await?;
    if e.u8(19) & 1 != 0 {
        let (bnd, val) = pdadc(e, c, n, overlap as i32);
        let mut w = [(0, 0); 33];
        w[0] = (TPCRG5, overlap & 0xF | (0..4).fold(0, |a, i| a | (bnd[i] as u32 & 0x3F) << (4 + 6 * i)));
        for j in 0..32 {
            w[1 + j] = (PDADC + 4 * j as u32, u32::from_le_bytes(val[4 * j..4 * j + 4].try_into().unwrap()));
        }
        r.write(&w).await.ok_or(HwError::Io)?;
    }
    // Tabella in scala: +5 dB (`AR5416_PWR_TABLE_OFFSET_DB`); a 40 MHz il PDADC chiede in più.
    let p = rates(e, c).map(|v| v.min(MAX) + 10);
    let inc = if minor >= 2 { e.u8(82) as u16 } else { 2 };
    let sm = |a: [usize; 4], add: u16| a.iter().enumerate().fold(0, |s, (i, &x)| s | ((p[x] + add) as u32 & 0x3f) << (24 - 8 * i));
    let regs = [
        sm([3, 2, 1, 0], 0),
        sm([7, 6, 5, 4], 0),
        sm([10, 9, 15, 8], 0),
        sm([14, 13, 12, 11], 0),
        sm([19, 18, 17, 16], 0),
        sm([23, 22, 21, 20], 0),
        sm([27, 26, 25, 24], inc),
        sm([31, 30, 29, 28], inc),
        sm([35, 34, 33, 32], 0),
    ];
    let n = if c.ht40.is_some() { 9 } else { 6 };
    let mut w = [(0, 0); 10];
    for i in 0..n {
        w[i] = (RATE[i], regs[i]);
    }
    w[n] = (RATE_MAX, MAX as u32);
    r.write(&w[..=n]).await.ok_or(HwError::Io)
}
