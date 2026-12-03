//! Audio su QEMU virt: virtio-sound (device id 25) in virtio-mmio v2, polling. Solo uscita PCM
//! S16, 48 kHz, stereo. Comandi sulla coda di controllo (0), blocchi audio sulla coda TX (2).
//! Nessun heap: code e buffer sono statici, identità 1:1 con la RAM (MMU).

use core::arch::asm;
use core::mem::offset_of;
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping, read_volatile as rv, write_volatile as wv};

const BASE: u64 = 0x0a00_0000;
const STRIDE: u64 = 0x200;
const SLOTS: u64 = 32;
const MAGIC: u32 = 0x7472_6976;
const DEV_SOUND: u32 = 25;
const QN: usize = 4;
const LIMIT: u32 = 500_000_000;

const R_MAGIC: u64 = 0x000;
const R_VERSION: u64 = 0x004;
const R_DEVID: u64 = 0x008;
const R_DFEAT: u64 = 0x010;
const R_DFEATSEL: u64 = 0x014;
const R_DRVFEAT: u64 = 0x020;
const R_DRVFEATSEL: u64 = 0x024;
const R_QSEL: u64 = 0x030;
const R_QNUMMAX: u64 = 0x034;
const R_QNUM: u64 = 0x038;
const R_QREADY: u64 = 0x044;
const R_QNOTIFY: u64 = 0x050;
const R_STATUS: u64 = 0x070;
const R_QDESC: u64 = 0x080;
const R_QAVAIL: u64 = 0x090;
const R_QUSED: u64 = 0x0a0;

const ST_DRIVER: u32 = 2;
const ST_DRIVER_OK: u32 = 4;
const ST_FEATURES_OK: u32 = 8;
const VIRTIO_F_VERSION_1: u32 = 1; // bit 32, nella parola di selezione 1
const DESC_NEXT: u16 = 1;
const DESC_WRITE: u16 = 2;

// Comandi e costanti di virtio-sound (spec virtio 1.2, sez. 5.14).
const CMD_PCM_INFO: u32 = 0x0100;
const CMD_PCM_SET_PARAMS: u32 = 0x0101;
const CMD_PCM_PREPARE: u32 = 0x0102;
const CMD_PCM_START: u32 = 0x0104;
const CMD_PCM_STOP: u32 = 0x0105;
const S_OK: u32 = 0x8000;
const DIR_OUTPUT: u8 = 0;
const FMT_S16: u8 = 5;
const RATE_48000: u8 = 7;

const CHUNK_FRAMES: usize = 1024; // stereo S16: 4 byte per frame, 4096 byte per blocco
const CHUNKS: usize = 40; // circa 0,85 s di tono

#[repr(C)]
#[derive(Clone, Copy)]
struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UsedElem {
    id: u32,
    len: u32,
}

#[repr(C, align(16))]
struct Vq {
    desc: [Desc; QN],
    avail_flags: u16,
    avail_idx: u16,
    avail_ring: [u16; QN],
    used_flags: u16,
    used_idx: u16,
    used_ring: [UsedElem; QN],
}

static mut CTL: Vq = Vq {
    desc: [Desc { addr: 0, len: 0, flags: 0, next: 0 }; QN],
    avail_flags: 0,
    avail_idx: 0,
    avail_ring: [0; QN],
    used_flags: 0,
    used_idx: 0,
    used_ring: [UsedElem { id: 0, len: 0 }; QN],
};
static mut TXQ: Vq = Vq {
    desc: [Desc { addr: 0, len: 0, flags: 0, next: 0 }; QN],
    avail_flags: 0,
    avail_idx: 0,
    avail_ring: [0; QN],
    used_flags: 0,
    used_idx: 0,
    used_ring: [UsedElem { id: 0, len: 0 }; QN],
};
static mut REQ: [u8; 32] = [0; 32];
static mut RESP: [u8; 64] = [0; 64];
static mut XFER: [u8; 4 + CHUNK_FRAMES * 4] = [0; 4 + CHUNK_FRAMES * 4];
static mut XRESP: [u8; 8] = [0; 8];

struct Dev {
    base: u64,
    ctl_av: u16,
    ctl_used: u16,
    tx_av: u16,
    tx_used: u16,
}

fn r(base: u64, off: u64) -> u32 {
    unsafe { rv((base + off) as *const u32) }
}

fn w(base: u64, off: u64, v: u32) {
    unsafe { wv((base + off) as *mut u32, v) }
}

fn w64(base: u64, off: u64, v: u64) {
    w(base, off, v as u32);
    w(base, off + 4, (v >> 32) as u32);
}

fn barrier() {
    unsafe { asm!("dsb sy") }
}

/// Imposta la coda `q`: indirizzi di descrittori, avail e used dentro la stessa struttura.
fn setup_queue(base: u64, q: u32, vq: *mut Vq) -> bool {
    w(base, R_QSEL, q);
    if r(base, R_QNUMMAX) < QN as u32 {
        return false;
    }
    let a = vq as u64;
    w(base, R_QNUM, QN as u32);
    w64(base, R_QDESC, a);
    w64(base, R_QAVAIL, a + offset_of!(Vq, avail_flags) as u64);
    w64(base, R_QUSED, a + offset_of!(Vq, used_flags) as u64);
    w(base, R_QREADY, 1);
    true
}

/// Trova il dispositivo virtio-sound e lo avvia con le code di controllo e TX.
fn open() -> Option<Dev> {
    let base = (0..SLOTS)
        .map(|i| BASE + i * STRIDE)
        .find(|&b| r(b, R_MAGIC) == MAGIC && r(b, R_VERSION) == 2 && r(b, R_DEVID) == DEV_SOUND)?;
    w(base, R_STATUS, 0);
    w(base, R_STATUS, 1 | ST_DRIVER);
    w(base, R_DFEATSEL, 1);
    if r(base, R_DFEAT) & VIRTIO_F_VERSION_1 == 0 {
        return None;
    }
    w(base, R_DRVFEATSEL, 1);
    w(base, R_DRVFEAT, VIRTIO_F_VERSION_1);
    w(base, R_DRVFEATSEL, 0);
    w(base, R_DRVFEAT, 0);
    w(base, R_STATUS, 1 | ST_DRIVER | ST_FEATURES_OK);
    if r(base, R_STATUS) & ST_FEATURES_OK == 0 {
        return None;
    }
    if !setup_queue(base, 0, addr_of_mut!(CTL)) || !setup_queue(base, 2, addr_of_mut!(TXQ)) {
        return None;
    }
    w(base, R_STATUS, 1 | ST_DRIVER | ST_FEATURES_OK | ST_DRIVER_OK);
    Some(Dev { base, ctl_av: 0, ctl_used: 0, tx_av: 0, tx_used: 0 })
}

/// Invia una catena di due descrittori (lettura, poi scrittura) e attende il completamento.
fn submit(base: u64, q: u32, vq: *mut Vq, av: &mut u16, used: &mut u16, a: (u64, u32), b: (u64, u32)) -> bool {
    unsafe {
        wv(addr_of_mut!((*vq).desc[0]), Desc { addr: a.0, len: a.1, flags: DESC_NEXT, next: 1 });
        wv(addr_of_mut!((*vq).desc[1]), Desc { addr: b.0, len: b.1, flags: DESC_WRITE, next: 0 });
        wv(addr_of_mut!((*vq).avail_ring[*av as usize % QN]), 0u16);
    }
    *av = av.wrapping_add(1);
    unsafe { wv(addr_of_mut!((*vq).avail_idx), *av) };
    barrier();
    w(base, R_QNOTIFY, q);
    for _ in 0..LIMIT {
        barrier();
        let idx = unsafe { rv(addr_of!((*vq).used_idx)) };
        if idx != *used {
            *used = idx;
            return true;
        }
    }
    false
}

/// Comando di controllo: `req` nel buffer di richiesta, risposta in RESP. Vero se lo stato è OK.
fn ctl(d: &mut Dev, req: &[u8]) -> bool {
    unsafe {
        copy_nonoverlapping(req.as_ptr(), addr_of_mut!(REQ) as *mut u8, req.len());
    }
    let ok = submit(
        d.base,
        0,
        addr_of_mut!(CTL),
        &mut d.ctl_av,
        &mut d.ctl_used,
        (addr_of!(REQ) as u64, req.len() as u32),
        (addr_of!(RESP) as u64, 64),
    );
    ok && resp_u32(0) == S_OK
}

/// Byte `i` della risposta di controllo.
fn resp_u8(i: usize) -> u8 {
    unsafe { rv((addr_of!(RESP) as *const u8).add(i)) }
}

fn resp_u32(i: usize) -> u32 {
    u32::from_le_bytes([resp_u8(i), resp_u8(i + 1), resp_u8(i + 2), resp_u8(i + 3)])
}

/// Blocco audio sulla coda TX: stream 0, poi i campioni. Vero se il dispositivo risponde OK.
fn xfer(d: &mut Dev, samples: &[u8]) -> bool {
    unsafe {
        let x = addr_of_mut!(XFER) as *mut u8;
        copy_nonoverlapping(0u32.to_le_bytes().as_ptr(), x, 4);
        copy_nonoverlapping(samples.as_ptr(), x.add(4), samples.len());
    }
    let ok = submit(
        d.base,
        2,
        addr_of_mut!(TXQ),
        &mut d.tx_av,
        &mut d.tx_used,
        (addr_of!(XFER) as u64, 4 + samples.len() as u32),
        (addr_of!(XRESP) as u64, 8),
    );
    let st = unsafe { u32::from_le_bytes(rv(addr_of!(XRESP) as *const [u8; 4])) };
    ok && st == S_OK
}

/// Riproduce un tono quadro di 440 Hz (circa) sull'uscita virtio-sound. Ritorna false se manca.
pub fn play_tone() -> bool {
    let Some(mut d) = open() else {
        crate::puts("[info] nessun virtio-sound\n");
        return false;
    };
    // PCM_INFO sullo stream 0: deve essere un'uscita.
    // virtio_snd_query_info: code, start_id, count, size (dimensione di una voce pcm_info).
    let mut q = [0u8; 16];
    q[0..4].copy_from_slice(&CMD_PCM_INFO.to_le_bytes());
    q[8..12].copy_from_slice(&1u32.to_le_bytes());
    q[12..16].copy_from_slice(&32u32.to_le_bytes());
    let okc = ctl(&mut d, &q);
    if !okc || resp_u8(4 + 24) != DIR_OUTPUT {
        crate::puts("[errore] virtio-sound: stream 0 non è un'uscita\n");
        return false;
    }
    // PCM_SET_PARAMS: buffer 16 KiB, periodo 4 KiB, 2 canali, S16, 48 kHz.
    let mut p = [0u8; 24];
    p[0..4].copy_from_slice(&CMD_PCM_SET_PARAMS.to_le_bytes());
    p[8..12].copy_from_slice(&16384u32.to_le_bytes());
    p[12..16].copy_from_slice(&4096u32.to_le_bytes());
    p[20] = 2;
    p[21] = FMT_S16;
    p[22] = RATE_48000;
    let mut s = [0u8; 8];
    s[0..4].copy_from_slice(&CMD_PCM_PREPARE.to_le_bytes());
    let mut st = [0u8; 8];
    st[0..4].copy_from_slice(&CMD_PCM_START.to_le_bytes());
    let mut sp = [0u8; 8];
    sp[0..4].copy_from_slice(&CMD_PCM_STOP.to_le_bytes());
    if !ctl(&mut d, &p) || !ctl(&mut d, &s) || !ctl(&mut d, &st) {
        crate::puts("[errore] virtio-sound: impostazione PCM fallita\n");
        return false;
    }
    // Onda quadra, stesso valore nei due canali. `n` conta i frame su tutti i blocchi.
    let mut n: usize = 0;
    let mut buf = [0u8; CHUNK_FRAMES * 4];
    let mut sent = 0;
    for _ in 0..CHUNKS {
        for f in 0..CHUNK_FRAMES {
            let v: i16 = if (n / 55) % 2 == 0 { 6000 } else { -6000 };
            buf[f * 4..f * 4 + 2].copy_from_slice(&v.to_le_bytes());
            buf[f * 4 + 2..f * 4 + 4].copy_from_slice(&v.to_le_bytes());
            n += 1;
        }
        if !xfer(&mut d, &buf) {
            break;
        }
        sent += 1;
    }
    ctl(&mut d, &sp);
    crate::puts("[ok] virtio-sound: ");
    crate::put_dec(sent as u64);
    crate::puts(" blocchi audio inviati\n");
    sent == CHUNKS
}
