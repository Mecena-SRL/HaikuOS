//! La grafica, una riga alla volta: quattro sfondi (a caselle, ruotati o a punti), 128 figure, finestre e velature.
use super::{get16, Mem, W};

/// Punto trasparente.
const NO: u16 = 0x8000;

#[derive(Clone, Copy)]
struct Obj {
    c: u16,
    prio: u8,
    velo: bool,
}

fn colore(m: &Mem, i: usize) -> u16 { get16(&m.pal, i * 2) & 0x7fff }

fn testo(m: &Mem, bg: usize, y: usize, out: &mut [u16; W]) {
    let cnt = m.reg(8 + bg * 2);
    let hofs = m.reg(0x10 + bg * 4) as usize & 511;
    let y = y + (m.reg(0x12 + bg * 4) as usize & 511);
    let caselle = (cnt as usize >> 2 & 3) * 0x4000;
    let mappa = (cnt as usize >> 8 & 31) * 0x800;
    let grandi = cnt & 0x80 != 0;
    let (mw, mh) = (if cnt & 0x4000 != 0 { 512 } else { 256 }, if cnt & 0x8000 != 0 { 512 } else { 256 });
    let y = y & (mh - 1);
    let blocco_y = if y >= 256 { if mw == 512 { 2 } else { 1 } } else { 0 };
    for (x, p) in out.iter_mut().enumerate() {
        let x = (x + hofs) & (mw - 1);
        let e = get16(&m.vram, (mappa + (blocco_y + x / 256) * 0x800 + (y / 8 % 32) * 64 + (x / 8 % 32) * 2) & 0xffff) as usize;
        let tx = if e & 0x400 != 0 { 7 - x % 8 } else { x % 8 };
        let ty = if e & 0x800 != 0 { 7 - y % 8 } else { y % 8 };
        let n = e & 0x3ff;
        *p = if grandi {
            let a = caselle + n * 64 + ty * 8 + tx;
            match if a < 0x1_0000 { m.vram[a] } else { 0 } { 0 => NO, c => colore(m, c as usize) }
        } else {
            let a = caselle + n * 32 + ty * 4 + tx / 2;
            let c = if a < 0x1_0000 { m.vram[a] >> (4 * (tx & 1)) & 15 } else { 0 };
            if c == 0 { NO } else { colore(m, (e >> 12) * 16 + c as usize) }
        };
    }
}

/// Coordinate nello sfondo ruotato del punto `x` della riga.
fn ruotato(m: &Mem, bg: usize, x: usize) -> (i32, i32) {
    let k = bg - 2;
    let pa = m.reg(0x20 + k * 0x10) as i16 as i32;
    let pc = m.reg(0x24 + k * 0x10) as i16 as i32;
    ((m.affine[k][0] + pa * x as i32) >> 8, (m.affine[k][1] + pc * x as i32) >> 8)
}

fn affine(m: &Mem, bg: usize, out: &mut [u16; W]) {
    let cnt = m.reg(8 + bg * 2);
    let lato = 128i32 << (cnt >> 14);
    let caselle = (cnt as usize >> 2 & 3) * 0x4000;
    let mappa = (cnt as usize >> 8 & 31) * 0x800;
    for (x, p) in out.iter_mut().enumerate() {
        let (mut u, mut v) = ruotato(m, bg, x);
        if cnt & 0x2000 != 0 { u &= lato - 1; v &= lato - 1; }
        *p = NO;
        if u < 0 || v < 0 || u >= lato || v >= lato { continue; }
        let (u, v) = (u as usize, v as usize);
        let n = m.vram[(mappa + v / 8 * (lato as usize / 8) + u / 8) & 0xffff] as usize;
        let c = m.vram[(caselle + n * 64 + v % 8 * 8 + u % 8) & 0xffff];
        if c != 0 { *p = colore(m, c as usize); }
    }
}

/// Modi 3, 4 e 5: lo schermo è un disegno a punti, che si può ruotare come uno sfondo.
fn punti(m: &Mem, modo: u16, out: &mut [u16; W]) {
    let pagina = if m.reg(0) & 0x10 != 0 { 0xa000 } else { 0 };
    let (w, h) = if modo == 5 { (160, 128) } else { (240, 160) };
    for (x, p) in out.iter_mut().enumerate() {
        let (u, v) = ruotato(m, 2, x);
        *p = NO;
        if u < 0 || v < 0 || u >= w || v >= h { continue; }
        let i = (v * w + u) as usize;
        *p = match modo {
            3 => get16(&m.vram, i * 2) & 0x7fff,
            4 => match m.vram[pagina + i] { 0 => NO, c => colore(m, c as usize) },
            _ => get16(&m.vram, pagina + i * 2) & 0x7fff,
        };
    }
}

const MISURE: [[(i32, i32); 4]; 3] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
];

fn figure(m: &Mem, y: usize, out: &mut [Obj; W], finestra: &mut [bool; W]) {
    let dc = m.reg(0);
    let in_fila = dc & 0x40 != 0;
    let minimo = if dc & 7 >= 3 { 512 } else { 0 };
    for i in 0..128 {
        let a0 = get16(&m.oam, i * 8) as i32;
        let a1 = get16(&m.oam, i * 8 + 2) as i32;
        let a2 = get16(&m.oam, i * 8 + 4) as usize;
        let ruota = a0 & 0x100 != 0;
        let modo = a0 >> 10 & 3;
        if (!ruota && a0 & 0x200 != 0) || a0 >> 14 == 3 || modo == 3 { continue; }
        let (w, h) = MISURE[(a0 >> 14) as usize][(a1 >> 14 & 3) as usize];
        let doppio = if ruota && a0 & 0x200 != 0 { 2 } else { 1 };
        let (bw, bh) = (w * doppio, h * doppio);
        let ry = (y as i32 - (a0 & 0xff)) & 0xff;
        if ry >= bh { continue; }
        let x0 = a1 << 23 >> 23;
        let grandi = a0 & 0x2000 != 0;
        let n = a2 & 0x3ff;
        if n < minimo { continue; }
        let passo = if grandi { 2 } else { 1 };
        let riga = if in_fila { w as usize / 8 * passo } else { 32 };
        let mat = if ruota {
            let g = (a1 >> 9 & 31) as usize * 32 + 6;
            [0, 8, 16, 24].map(|o| get16(&m.oam, g + o) as i16 as i32)
        } else {
            [0x100, 0, 0, 0x100]
        };
        for bx in 0..bw {
            let x = x0 + bx;
            if !(0..W as i32).contains(&x) { continue; }
            let (u, v) = if ruota {
                let (dx, dy) = (bx - bw / 2, ry - bh / 2);
                (((mat[0] * dx + mat[1] * dy) >> 8) + w / 2, ((mat[2] * dx + mat[3] * dy) >> 8) + h / 2)
            } else {
                (if a1 & 0x1000 != 0 { w - 1 - bx } else { bx }, if a1 & 0x2000 != 0 { h - 1 - ry } else { ry })
            };
            if u < 0 || v < 0 || u >= w || v >= h { continue; }
            let (u, v) = (u as usize, v as usize);
            let casella = (n + v / 8 * riga + u / 8 * passo) & 0x3ff;
            let base = 0x1_0000 + casella * 32;
            let c = if grandi {
                m.vram[(base + v % 8 * 8 + u % 8).min(0x1_7fff)]
            } else {
                m.vram[(base + v % 8 * 4 + u % 8 / 2).min(0x1_7fff)] >> (4 * (u & 1)) & 15
            };
            if c == 0 { continue; }
            if modo == 2 { finestra[x as usize] = true; continue; }
            let o = &mut out[x as usize];
            let prio = (a2 >> 10 & 3) as u8;
            if o.c != NO && o.prio <= prio { continue; }
            let pal = if grandi { 256 + c as usize } else { 256 + (a2 >> 12) * 16 + c as usize };
            *o = Obj { c: colore(m, pal), prio, velo: modo == 1 };
        }
    }
}

fn misto(a: u16, b: u16, ka: u32, kb: u32) -> u16 {
    let f = |s: u16| (((a >> s & 31) as u32 * ka + (b >> s & 31) as u32 * kb) >> 4).min(31) as u16;
    f(0) | f(5) << 5 | f(10) << 10
}

fn rgb(c: u16) -> u32 {
    let f = |s: u16| { let v = (c >> s & 31) as u32; v << 3 | v >> 2 };
    0xff00_0000 | f(0) << 16 | f(5) << 8 | f(10)
}

pub(super) fn line(m: &Mem, y: usize, out: &mut [u32]) {
    let dc = m.reg(0);
    if dc & 0x80 != 0 { return out.fill(0xffff_ffff); }
    let modo = dc & 7;
    let mut bg = [[NO; W]; 4];
    let mut ci = [false; 4];
    for (i, b) in bg.iter_mut().enumerate() {
        if dc & 0x100 << i == 0 { continue; }
        ci[i] = true;
        match (modo, i) {
            (0, _) | (1, 0 | 1) => testo(m, i, y, b),
            (1, 2) | (2, 2 | 3) => affine(m, i, b),
            (3..=5, 2) => punti(m, modo, b),
            _ => ci[i] = false,
        }
    }
    let mut obj = [Obj { c: NO, prio: 4, velo: false }; W];
    let mut ow = [false; W];
    if dc & 0x1000 != 0 { figure(m, y, &mut obj, &mut ow); }

    // Cosa si vede in ogni punto, secondo le finestre.
    let mut vede = [0x3fu8; W];
    if dc & 0xe000 != 0 {
        vede.fill(m.reg(0x4a) as u8);
        if dc & 0x8000 != 0 {
            for x in 0..W { if ow[x] { vede[x] = (m.reg(0x4a) >> 8) as u8; } }
        }
        for k in [1usize, 0] {
            if dc & 0x2000 << k == 0 { continue; }
            let h = m.reg(0x40 + 2 * k);
            let v = m.reg(0x44 + 2 * k);
            let dentro = |p: usize, r: u16| {
                let (a, b) = ((r >> 8) as usize, (r & 0xff) as usize);
                if a <= b { p >= a && p < b } else { p >= a || p < b }
            };
            if !dentro(y, v) { continue; }
            for (x, s) in vede.iter_mut().enumerate() {
                if dentro(x, h) { *s = (m.reg(0x48) >> (8 * k)) as u8; }
            }
        }
    }

    let blend = m.reg(0x50);
    let (eva, evb) = ((m.reg(0x52) as u32 & 31).min(16), (m.reg(0x52) as u32 >> 8 & 31).min(16));
    let evy = (m.reg(0x54) as u32 & 31).min(16);
    let prio = [0, 1, 2, 3].map(|i| m.reg(8 + i * 2) & 3);
    // Gli sfondi accesi dal più vicino al più lontano.
    let mut ordine = [(0u16, 0usize); 4];
    let mut n = 0;
    for p in 0..4 {
        for i in 0..4 {
            if ci[i] && prio[i] == p { ordine[n] = (p, i); n += 1; }
        }
    }
    let fondo = colore(m, 0);
    for x in 0..W {
        // I due strati più vicini: colore e numero (0-3 sfondi, 4 figure, 5 fondo).
        let mut cima = [(fondo, 5usize); 2];
        let mut quanti = 0;
        let o = obj[x];
        let mut figura = o.c != NO && vede[x] & 16 != 0;
        for &(p, i) in &ordine[..n] {
            if figura && (o.prio as u16) <= p {
                cima[quanti] = (o.c, 4);
                quanti += 1;
                figura = false;
                if quanti == 2 { break; }
            }
            if bg[i][x] == NO || vede[x] & 1 << i == 0 { continue; }
            cima[quanti] = (bg[i][x], i);
            quanti += 1;
            if quanti == 2 { break; }
        }
        if figura && quanti < 2 { cima[quanti] = (o.c, 4); }
        let [(a, ia), (b, ib)] = cima;
        let sotto = blend & 0x100 << ib != 0;
        let c = if ia == 4 && o.velo && sotto {
            misto(a, b, eva, evb)
        } else if vede[x] & 32 == 0 || blend & 1 << ia == 0 {
            a
        } else {
            match blend >> 6 & 3 {
                1 if sotto => misto(a, b, eva, evb),
                2 => misto(a, 0x7fff, 16 - evy, evy),
                3 => misto(a, 0, 16 - evy, 0),
                _ => a,
            }
        };
        out[x] = rgb(c);
    }
}
