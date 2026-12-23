//! Registri del MAC dopo la sintonia (in `ath9k_hw_reset`: code, interruzioni, QoS, tempi,
//! DMA; `hw.c` e `mac.c` di ath9k, ISC, vedi l'intestazione di `ar9271.rs`). Valori come li
//! lascia ath9k_htc in modo stazione: code 0..3 dati, 8 CAB, 9 beacon, parametri predefiniti
//! (aifs 2, cw 15..1023), slot di 9 µs, mitigazione delle interruzioni in ricezione.

use super::reset::{rmw, Chan};
use super::{HwError, Regs};

const IO: HwError = HwError::Io;

/// Code: (numero, `AR_DLCL_IFS`, `AR_QMISC`, `AR_DMISC`). Dati: fine anticipata, backoff.
/// CAB e beacon: gating DBA, blocco dell'arbitro, beacon senza backoff dopo la trama.
const QUEUES: [(u32, u32, u32, u32); 6] = [
    (0, 0x2ffc0f, 0x800, 0x1102),
    (1, 0x2ffc0f, 0x800, 0x1102),
    (2, 0x2ffc0f, 0x800, 0x1102),
    (3, 0x2ffc0f, 0x800, 0x1102),
    (8, 0x2ffc0f, 0x862, 0x41102),
    (9, 0x100401, 0x8a2, 0x251102),
];

/// Configura code, interruzioni, QoS, tempi e DMA del MAC per il canale `c`.
pub async fn setup<R: Regs>(r: &mut R, c: Chan) -> Result<(), HwError> {
    // Orologio del MAC in MHz (`ath9k_hw_set_clockrate`): 44 a 2,4 GHz, doppio a 40 MHz.
    let clk = if c.ht40.is_some() { 88 } else { 44 };
    let mut w = [(0u32, 0u32); 64];
    let mut n = 0;
    let mut put = |reg, v| {
        w[n] = (reg, v);
        n += 1;
    };
    // `ath9k_hw_init_queues`: ogni DCU alla sua QCU, poi le code attive.
    for i in 0..10 {
        put(0x1000 + 4 * i, 1 << i);
    }
    for (q, ifs, qmisc, dmisc) in QUEUES {
        put(0x1040 + 4 * q, ifs);
        put(0x1080 + 4 * q, 0x8200a); // tentativi: 32 brevi e lunghi, 10 a trama
        put(0x09c0 + 4 * q, qmisc);
        put(0x1100 + 4 * q, dmisc);
        put(0x10c0 + 4 * q, 0); // niente burst
    }
    put(0x0920, 0xffff_ec00); // CAB: tempo pronto di ath9k (risposta beacon 6-1)
    // `ath9k_hw_init_interrupt_masks`: errori, mitigazione RX, TX per le code 0..3 e 8.
    put(0x00a0, 0x8180_0964);
    put(0x00a4, 0x10f << 16);
    put(0x00a8, 0x10f << 16);
    put(0x00ac, 0x80_0000); // timer GTT
    put(0x4028, !0);
    put(0x402c, 0x23f60);
    put(0x4034, 0);
    // `ath9k_hw_init_qos`.
    put(0x8118, 0x100aa);
    put(0x811c, 0x3210);
    put(0x8108, 0x52);
    put(0x81ec, 0xff);
    for i in 0..4 {
        put(0x81f0 + 4 * i, !0);
    }
    // `ath9k_hw_init_global_settings`: SIFS 10 µs, slot 9 µs, ACK 64 µs, CTS 48 µs.
    put(0x1030, 8 * clk);
    put(0x1070, 9 * clk);
    put(0x8114, 0x200); // `AR_RXFIFO_CFG`
    put(0x4080, 8); // `AR_OBS`
    put(0x002c, 700 << 16 | 250); // `AR_RIMT`: primo 700 µs, ultimo 250 µs
    r.write(&w[..n]).await.ok_or(IO)?;
    let eifs = r.read(0x10b0).await.ok_or(IO)? / clk * clk;
    r.write(&[(0x10b0, eifs)]).await.ok_or(IO)?;
    rmw(r, 0x8014, 48 * clk << 16 | 64 * clk, 0x3FFF_3FFF).await?;
    rmw(r, 0x801c, clk - 1, 0x7F).await?;
    rmw(r, 0x8120, 0x4, 0).await?; // `AR_PCU_MIC_NEW_LOC_ENA`
    rmw(r, 0x8004, 0x2000_0000, 0).await?; // `AR_STA_ID1_PRESERVE_SEQNUM`
    // `ath9k_hw_set_dma`: niente prefetch AHB, DMA a 128 byte, soglia TX 256 byte.
    rmw(r, 0x4024, 0x4, 0).await?;
    rmw(r, 0x0030, 0x45, 0x3F7).await?;
    rmw(r, 0x0034, 0x5, 0x7).await
}

/// Rete a cui siamo associati: BSSID e AID (`ath9k_hw_write_associd`). Zeri = nessuna.
pub async fn associd<R: Regs>(r: &mut R, bssid: [u8; 6], aid: u16) -> Result<(), HwError> {
    let b = bssid;
    let hi = u16::from_le_bytes([b[4], b[5]]) as u32 | (aid as u32 & 0x3fff) << 16;
    r.write(&[(0x8008, u32::from_le_bytes([b[0], b[1], b[2], b[3]])), (0x800c, hi)]).await.ok_or(IO)
}
