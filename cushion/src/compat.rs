//! Programmi Linux a 32 bit (i386). Il processore li esegue da sé (`CODE32`); qui le loro chiamate diventano quelle a 64 bit di
//! `sys.rs`: un altro numero, e le strutture rifatte con numeri lunghi il doppio in pagine nostre (`Mem::lay`). Numeri e strutture
//! vengono dalla documentazione pubblica, nessun codice copiato.
use crate::sys::*;
use crate::*;

/// L'ultima pagina che un programma a 32 bit può avere: sotto c'è la pila. Ci stanno le istruzioni con cui torna da un gestore di
/// segnali chi non ne porta di sue (`sigreturn`, a 8 `rt_sigreturn`).
pub(crate) const GATE: u64 = 0xFFFF_E000;
pub(crate) const GATE_CODE: [u8; 15] = [0x58, 0xB8, 119, 0, 0, 0, 0xCD, 0x80, 0xB8, 173, 0, 0, 0, 0xCD, 0x80];
const HERE: u64 = -100i64 as u64;
const RBX: usize = 13;
const RBP: usize = 8;

/// Il numero x86-64 delle chiamate i386 che hanno gli stessi argomenti.
const N: u16 = 999;
#[rustfmt::skip]
const TO64: [u16; 411] = [
    N, 60, 57, 0, 1, 2, 3, 61, 85, 86, 87, N, 80, N, 133, 90, 94, N, N, N, 39, N, N, 105,
    102, N, N, 37, N, 34, N, N, N, 21, 141, N, 162, 62, 82, 83, 84, 32, 22, N, N, 12, 106, 104,
    N, 107, 108, N, N, N, 16, N, N, 109, N, N, 95, N, N, 33, 110, 111, 112, N, N, N, 113, 114,
    N, N, N, 160, N, N, N, N, 115, 116, N, 88, N, 89, N, N, N, N, N, 11, N, N, 91, 93,
    140, 141, N, N, N, N, N, 103, N, N, N, N, N, N, N, N, N, N, N, N, N, N, 74, N,
    N, N, 63, N, N, N, N, N, N, N, N, N, 121, 81, N, N, 135, N, 122, 123, N, N, 23, 73,
    26, 19, 20, 124, 75, N, 149, 150, 151, 152, 142, 143, 144, 145, 24, 146, 147, N, N, 25, 117, N, N, N,
    7, N, 119, N, 157, N, N, 14, 127, N, N, 130, N, N, 92, 79, 125, 126, N, 40, N, N, 58, N,
    N, N, N, N, N, N, 94, 102, 104, 107, 108, 113, 114, 115, 116, 93, 117, 118, 119, 120, 92, 105, 106, 122,
    123, N, 27, 28, 217, N, N, N, 186, 221, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 40,
    N, 203, 204, N, N, N, N, N, N, N, 221, N, 231, N, 213, 233, 232, N, 218, N, N, N, 225, 226,
    N, N, N, N, N, N, 234, N, 221, N, 237, 239, 238, N, N, N, N, N, N, N, N, N, N, N,
    N, N, N, 253, 254, 255, N, 257, 258, 259, 260, N, N, 263, 264, 265, 266, 267, 268, 269, N, N, 272, 273,
    N, 275, 277, N, N, N, 309, 281, N, 282, 283, 284, N, N, N, 289, 290, 291, 292, 293, 294, N, N, N,
    N, 299, N, N, 302, N, N, N, 306, 307, N, N, N, N, N, N, N, 316, N, 318, 319, N, N, 41,
    53, 49, 42, 50, 288, 55, 54, 51, 52, 44, 46, 45, 47, 48, N, 324, N, N, N, N, N, N, N, 332,
    N, N, N, N, N, N, N, N, N, 64, N, 29, N, 30, 67, N, N, N, N, 228, N, N, 229, N,
    224, N, 287,
];

/// Le chiamate di `socketcall`, da 1.
const SOCKET: [u64; 20] = [41, 49, 42, 50, 43, 51, 52, 53, 44, 45, 44, 45, 48, 54, 55, 46, 47, 288, 299, 307];

impl Mem {
    /// `n` numeri a 32 bit da `a`.
    fn ints(&mut self, a: u64, n: u64) -> Result<Vec<u64>, i64> {
        Ok(self.get(a, n * 4)?.chunks(4).map(|c| le(c, 0, 4)).collect())
    }

    /// Li scrive a 32 bit; quelli che non ci stanno, al massimo.
    fn put_ints(&mut self, a: u64, v: &[u64]) -> Result<(), i64> {
        self.write(a, &v.iter().flat_map(|&x| (x.min(u32::MAX as u64) as u32).to_le_bytes()).collect::<Vec<_>>())
    }

    /// Numeri a 64 bit sul nostro tavolo: dove stanno.
    fn longs(&mut self, v: &[u64]) -> u64 {
        self.lay(&v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>())
    }
}

/// `lungo` col segno.
fn signed(x: u64) -> u64 {
    x as u32 as i32 as u64
}

impl Session {
    /// La chiamata che il thread `t`, a 32 bit, ha nei registri.
    pub(crate) fn compat(&mut self, w: &mut World, t: usize) -> Out {
        let r = self.tasks[t].cpu.regs;
        let m = self.m(t)?;
        // Un programma a 64 bit che salta nei 32 non ha un tavolo suo.
        if m.long() == 8 {
            return Err(Halt::E(ENOSYS));
        }
        m.clear();
        self.i386(w, t, r[RAX] as u32 as u64, [RBX, RCX, RDX, RSI, RDI, RBP].map(|i| r[i] as u32 as u64))
    }

    fn ask(&mut self, w: &mut World, t: usize, nr: u64, a: [u64; 6]) -> Out {
        self.tasks[t].nr = nr;
        self.syscall(w, t, nr, a)
    }

    /// Una chiamata con tempi o altri numeri `long` in memoria: l'argomento `i.0` ne porta dentro `i.1`, `o.0` ne riceve `o.1`.
    fn thin(&mut self, w: &mut World, t: usize, nr: u64, mut a: [u64; 6], i: (usize, u64), o: (usize, u64)) -> Out {
        let m = self.m(t)?;
        if i.1 > 0 && a[i.0] != 0 {
            let v: Vec<u64> = m.ints(a[i.0], i.1)?.into_iter().map(signed).collect();
            a[i.0] = m.longs(&v);
        }
        let to = if o.1 > 0 { core::mem::take(&mut a[o.0]) } else { 0 };
        if to != 0 {
            a[o.0] = m.longs(&vec![0; o.1 as usize]);
        }
        let r = self.ask(w, t, nr, a)?;
        if to != 0 {
            let m = self.m(t)?;
            let v: Vec<u64> = m.get(a[o.0], o.1 * 8)?.chunks(8).map(|c| le(c, 0, 8)).collect();
            m.put_ints(to, &v)?;
        }
        Ok(r)
    }

    /// Le chiamate nuove coi tempi a 64 bit: metà della frazione può essere sporca.
    fn clean(&mut self, w: &mut World, t: usize, nr: u64, mut a: [u64; 6], i: usize, n: u64) -> Out {
        if a[i] != 0 {
            let m = self.m(t)?;
            let v: Vec<u64> = m.ints(a[i], n * 2)?.chunks(4).flat_map(|c| [c[0] | c[1] << 32, c[2]]).collect();
            a[i] = m.longs(&v);
        }
        self.ask(w, t, nr, a)
    }

    fn i386(&mut self, w: &mut World, t: usize, n: u64, a: [u64; 6]) -> Out {
        let [b, c, d, s, i, p] = a;
        const NO: (usize, u64) = (0, 0);
        let pair = |lo: u64, hi: u64| lo | hi << 32;
        // Oltre i 4 GB non c'è niente.
        let fits = |at: u64, len: u64| if at + len > GATE { Err(Halt::E(ENOMEM)) } else { Ok(()) };
        match n {
            13 => self.thin(w, t, 201, a, NO, (0, 1)),
            43 => self.thin(w, t, 100, a, NO, (0, 4)),
            191 => self.thin(w, t, 97, a, NO, (1, 2)),
            76 => {
                self.thin(w, t, 97, a, NO, (1, 2))?;
                let m = self.m(t)?;
                let v: Vec<u64> = m.ints(c, 2)?.into_iter().map(|x| x.min(0x7FFF_FFFF)).collect();
                Ok(m.put_ints(c, &v).map(|_| 0)?)
            }
            77 => self.thin(w, t, 98, a, NO, (1, 18)),
            78 => self.thin(w, t, 96, a, NO, (0, 2)),
            104 => self.thin(w, t, 38, a, (1, 4), (2, 4)),
            105 => self.thin(w, t, 36, a, NO, (1, 4)),
            114 => self.thin(w, t, 61, a, NO, (3, 18)),
            116 => self.thin(w, t, 99, a, NO, (0, 14)),
            142 => self.thin(w, t, 23, a, (4, 2), NO),
            162 => self.thin(w, t, 35, a, (0, 2), NO),
            260 => self.thin(w, t, 223, a, (2, 4), (3, 4)),
            261 => self.thin(w, t, 224, a, NO, (1, 4)),
            265 => self.thin(w, t, 228, a, NO, (1, 2)),
            266 => self.thin(w, t, 229, a, NO, (1, 2)),
            267 => self.thin(w, t, 230, a, (2, 2), NO),
            309 => self.thin(w, t, 271, a, (2, 2), NO),
            320 => self.thin(w, t, 280, a, (2, 4), NO),
            325 => self.thin(w, t, 286, a, (2, 4), (3, 4)),
            326 => self.thin(w, t, 287, a, NO, (1, 4)),
            // Il tempo c'è solo per chi aspetta; per gli altri è un numero.
            240 if matches!(c & 0x7f, 0 | 6 | 9 | 11) => self.thin(w, t, 202, a, (3, 2), NO),
            422 if matches!(c & 0x7f, 0 | 6 | 9 | 11) => self.clean(w, t, 202, a, 3, 1),
            240 | 422 => self.ask(w, t, 202, a),
            407 => self.clean(w, t, 230, a, 2, 1),
            409 => self.clean(w, t, 223, a, 2, 2),
            411 => self.clean(w, t, 286, a, 2, 2),
            412 => self.clean(w, t, 280, a, 2, 2),
            414 => self.clean(w, t, 271, a, 2, 1),
            417 => self.ask(w, t, 299, a),
            420 => self.clean(w, t, 220, a, 3, 1),
            // `select`: la maschera dei segnali e quanto è lunga; quella vecchia ha gli argomenti in memoria.
            308 | 413 => {
                let m = self.m(t)?;
                let v = if p == 0 { vec![0; 2] } else { m.ints(p, 2)? };
                let a = [b, c, d, s, i, m.longs(&v)];
                if n == 308 { self.thin(w, t, 270, a, (4, 2), NO) } else { self.clean(w, t, 270, a, 4, 1) }
            }
            82 => {
                let v = self.m(t)?.ints(b, 5)?;
                self.thin(w, t, 23, [v[0], v[1], v[2], v[3], v[4], 0], (4, 2), NO)
            }
            // Date dei file: secondi, o secondi e milionesimi.
            30 | 271 | 299 => {
                let (dir, path, at) = if n == 299 { (b, c, d) } else { (HERE, b, c) };
                let m = self.m(t)?;
                let at = match at {
                    0 => 0,
                    at => {
                        let v = m.ints(at, if n == 30 { 2 } else { 4 })?;
                        m.longs(&if n == 30 { [v[0], 0, v[1], 0] } else { [v[0], v[1] * 1000, v[2], v[3] * 1000] })
                    }
                };
                self.ask(w, t, 280, [dir, path, at, 0, 0, 0])
            }

            // ---- File ----
            19 => self.ask(w, t, 8, [b, signed(c), d, 0, 0, 0]),
            140 => {
                let at = self.ask(w, t, 8, [b, pair(d, c), i, 0, 0, 0])?;
                Ok(self.m(t)?.write(s, &at.to_le_bytes()).map(|_| 0)?)
            }
            92 | 93 => self.ask(w, t, n - 16, [b, signed(c), 0, 0, 0, 0]),
            193 | 194 => self.ask(w, t, n - 117, [b, pair(c, d), 0, 0, 0, 0]),
            180 | 181 => self.ask(w, t, n - 163, [b, c, d, pair(s, i), 0, 0]),
            333 | 334 => self.ask(w, t, n - 38, [b, c, d, pair(s, i), 0, 0]),
            324 => self.ask(w, t, 285, [b, c, pair(d, s), pair(i, p), 0, 0]),
            55 | 221 => self.ask(w, t, 72, [b, if (12..=14).contains(&c) { c - 7 } else { c }, d, 0, 0, 0]),
            // `stat`: quella di prima (106-108) e quella coi numeri a 64 bit.
            106..=108 | 195..=197 | 300 => {
                let to = if n == 300 { d } else { c };
                let at = self.m(t)?.longs(&[0; 18]);
                match n {
                    300 => self.ask(w, t, 262, [b, c, at, s, 0, 0]),
                    _ => self.ask(w, t, [4, 6, 5][(n - if n < 195 { 106 } else { 195 }) as usize], [b, at, 0, 0, 0, 0]),
                }?;
                let m = self.m(t)?;
                let v = m.get(at, 144)?;
                let f = |o, n| le(&v, o, n);
                let (dev, ino, links, mode, uid, gid, rdev, size, blocks) = (f(0, 8), f(8, 8), f(16, 8), f(24, 4), f(28, 4), f(32, 4), f(40, 8), f(48, 8), f(64, 8));
                let mut o = if n < 195 {
                    pack(&[(dev, 4), (ino, 4), (mode, 2), (links, 2), (uid, 2), (gid, 2), (rdev, 4), (size, 4), (4096, 4), (blocks, 4)])
                } else {
                    pack(&[(dev, 8), (0, 4), (ino, 4), (mode, 4), (links, 4), (uid, 4), (gid, 4), (rdev, 8), (0, 4), (size, 8), (4096, 4), (blocks, 8)])
                };
                o.extend((72..120).step_by(8).flat_map(|k| (f(k, 8) as u32).to_le_bytes()));
                o.extend(if n < 195 { [0; 8] } else { ino.to_le_bytes() });
                Ok(m.write(to, &o).map(|_| 0)?)
            }
            99 | 100 | 268 | 269 => {
                let at = self.m(t)?.longs(&[0; 15]);
                self.ask(w, t, if matches!(n, 99 | 268) { 137 } else { 138 }, [b, at, 0, 0, 0, 0])?;
                let m = self.m(t)?;
                let v: Vec<u64> = m.get(at, 120)?.chunks(8).map(|c| le(c, 0, 8)).collect();
                let wide = if n > 200 { 8 } else { 4 };
                let f = |k: usize, n| (if n == 4 { v[k].min(u32::MAX as u64) } else { v[k] }, n);
                let o = pack(&[f(0, 4), f(1, 4), f(2, wide), f(3, wide), f(4, wide), f(5, wide), f(6, wide), (v[7], 8), f(8, 4), f(9, 4), f(10, 4), (0, 16)]);
                Ok(m.write(if n > 200 { d } else { c }, &o).map(|_| 0)?)
            }
            // Le cartelle: nomi più stretti, col tipo in fondo; `readdir` ne dà uno alla volta.
            141 | 89 => {
                let len = if n == 89 { 280 } else { d.min(32768) };
                let at = self.m(t)?.lay(&vec![0; len as usize]);
                let k = self.ask(w, t, 217, [b, at, len, 0, 0, 0])?;
                let v = self.m(t)?.get(at, k)?;
                let (mut o, mut from) = (Vec::new(), 0);
                while from < v.len() {
                    let e = &v[from..from + le(&v, from + 16, 2) as usize];
                    let name = e[19..].split(|x| *x == 0).next().unwrap_or(&[]);
                    let (long, head) = ((name.len() + 12).next_multiple_of(4), o.len());
                    o.extend(pack(&[(le(e, 0, 8), 4), (le(e, 8, 8), 4), (if n == 89 { name.len() } else { long } as u64, 2)]));
                    o.extend(name);
                    from += e.len();
                    if n == 89 {
                        // Quelli dopo questo si rileggeranno.
                        o.push(0);
                        self.open_of(t, b)?.borrow_mut().pos = le(e, 8, 8);
                        break;
                    }
                    o.resize(head + long, 0);
                    o[head + long - 1] = e[18];
                }
                self.m(t)?.write(c, &o)?;
                Ok(if n == 89 { !o.is_empty() as u64 } else { o.len() as u64 })
            }

            // ---- Memoria ----
            90 | 192 => {
                let [at, len, prot, flags, fd, off] = if n == 192 { [b, c, d, s, i, p << 12] } else { <[u64; 6]>::try_from(self.m(t)?.ints(b, 6)?).unwrap_or_default() };
                if flags & 0x10_0010 != 0 {
                    fits(at, len)?;
                }
                let prot = self.m(t)?.wants(prot);
                self.ask(w, t, 9, [if fits(at, len).is_ok() { at } else { 0 }, len, prot, flags, fd, off])
            }
            125 => {
                fits(b, c)?;
                let prot = self.m(t)?.wants(d);
                self.ask(w, t, 10, [b, c, prot, 0, 0, 0])
            }
            91 | 163 => {
                fits(b, c)?;
                if n == 163 && s & 2 != 0 {
                    fits(i, d)?;
                }
                self.ask(w, t, if n == 91 { 11 } else { 25 }, a)
            }

            // ---- Processi ----
            7 => self.ask(w, t, 61, [b, c, d, 0, 0, 0]),
            11 => self.ask(w, t, 59, a),
            120 => {
                // Gli ultimi due sono al contrario, e i dati del thread sono una voce della GDT.
                let area = if b & 0x80000 != 0 { Some(self.area(t, s)?) } else { None };
                let id = self.ask(w, t, 56, [b & !0x80000, c, d, i, 0, 0])?;
                if let (Some((k, desc)), Some(x)) = (area, self.tasks.iter_mut().find(|x| x.tid as u64 == id)) {
                    x.cpu.tls[k] = desc;
                }
                Ok(id)
            }
            243 => {
                let (k, desc) = self.area(t, b)?;
                self.m(t)?.write(b, &(k as u32 + 12).to_le_bytes())?;
                self.tasks[t].cpu.tls[k] = desc;
                Ok(0)
            }
            244 => {
                let k = self.m(t)?.u32(b)?;
                let d = *self.tasks[t].cpu.tls.get((k as usize).wrapping_sub(12)).ok_or(EINVAL)?;
                let bit = |n: u64| d >> n & 1;
                let v = if d == 0 { [0, 0, 0x28] } else { [d >> 16 & 0xFF_FFFF | d >> 56 << 24, d & 0xFFFF | d >> 32 & 0xF_0000, bit(54) | bit(42) << 1 | (bit(41) ^ 1) << 3 | bit(55) << 4 | bit(52) << 6] };
                Ok(self.m(t)?.put_ints(b + 4, &v).map(|_| 0)?)
            }
            284 => {
                let at = self.m(t)?.longs(&[0; 4]);
                self.ask(w, t, 247, [b, c, if d == 0 { 0 } else { at }, s, 0, 0])?;
                let m = self.m(t)?;
                if d != 0 {
                    let v = m.ints(at, 7)?;
                    m.put_ints(d, &[v[0], 0, v[2], v[4], v[5], v[6]])?;
                }
                Ok(0)
            }
            // Gli utenti di una volta stavano in 16 bit.
            165 | 171 => {
                let u = self.ask(w, t, 102, a)?;
                for x in &a[..3] {
                    self.m(t)?.write(*x, &(u as u16).to_le_bytes())?;
                }
                Ok(0)
            }
            109 => {
                let at = self.m(t)?.lay(&[0; 390]);
                self.ask(w, t, 63, [at, 0, 0, 0, 0, 0])?;
                let v = self.m(t)?.get(at, 325)?;
                Ok(self.m(t)?.write(b, &v).map(|_| 0)?)
            }

            // ---- Segnali ----
            // Funzione, segnali bloccati, opzioni, ritorno; nella versione nuova i segnali stanno in fondo e sono 64. `signal` vale
            // una volta sola.
            48 | 67 | 174 => {
                let m = self.m(t)?;
                let new = match (n, c) {
                    (48, _) => m.longs(&[c, 0xC000_0000, 0, 0]),
                    (_, 0) => 0,
                    (67, _) => {
                        let v = m.ints(c, 4)?;
                        m.longs(&[v[0], v[2], v[3], v[1]])
                    }
                    _ => {
                        let v = m.ints(c, 5)?;
                        m.longs(&[v[0], v[1], v[2], pair(v[3], v[4])])
                    }
                };
                let old = m.longs(&[0; 4]);
                self.ask(w, t, 13, [b, new, old, 8, 0, 0])?;
                let m = self.m(t)?;
                let v: Vec<u64> = m.get(old, 32)?.chunks(8).map(|c| le(c, 0, 8)).collect();
                match n {
                    48 => return Ok(v[0]),
                    _ if d == 0 => {}
                    67 => m.put_ints(d, &[v[0], v[3] as u32 as u64, v[1], v[2]])?,
                    _ => m.put_ints(d, &[v[0], v[1], v[2], v[3] as u32 as u64, v[3] >> 32])?,
                }
                Ok(0)
            }
            126 => {
                let m = self.m(t)?;
                let new = if c == 0 { 0 } else { let v = m.u32(c)? as u64; m.longs(&[v]) };
                let old = m.longs(&[0]);
                self.ask(w, t, 14, [b, new, old, 8, 0, 0])?;
                let v = self.m(t)?.u32(old)?;
                Ok(if d == 0 { Ok(()) } else { self.m(t)?.write(d, &v.to_le_bytes()) }.map(|_| 0)?)
            }
            73 => {
                let at = self.m(t)?.longs(&[0]);
                self.ask(w, t, 127, [at, 8, 0, 0, 0, 0])?;
                let v = self.m(t)?.u32(at)?;
                Ok(self.m(t)?.write(b, &v.to_le_bytes()).map(|_| 0)?)
            }
            72 => {
                let at = self.m(t)?.longs(&[d]);
                self.ask(w, t, 130, [at, 8, 0, 0, 0, 0])
            }
            186 => {
                let m = self.m(t)?;
                let new = if b == 0 { 0 } else { let v = m.ints(b, 3)?; m.longs(&v) };
                let old = m.longs(&[0; 3]);
                self.ask(w, t, 131, [new, old, 0, 0, 0, 0])?;
                let m = self.m(t)?;
                let v: Vec<u64> = m.get(old, 24)?.chunks(8).map(|c| le(c, 0, 8)).collect();
                Ok(if c == 0 { Ok(()) } else { m.put_ints(c, &v) }.map(|_| 0)?)
            }
            119 | 173 => self.back(t, n == 173),
            177 | 421 => {
                let at = self.m(t)?.lay(&[0; 128]);
                let a = [b, at, d, s, 0, 0];
                let sig = if n == 177 { self.thin(w, t, 128, a, (2, 2), NO) } else { self.clean(w, t, 128, a, 2, 1) }?;
                let m = self.m(t)?;
                if c != 0 {
                    let v = m.ints(at, 8)?;
                    let mut o = [0; 32];
                    (o[0], o[2], o[5]) = (v[0], v[2], v[6]);
                    m.put_ints(c, &o)?;
                }
                Ok(sig)
            }
            259 => {
                let m = self.m(t)?;
                let at = if c == 0 { 0 } else {
                    let v = m.ints(c, 4)?;
                    m.longs(&[v[0], pair(v[1], v[2]), v[3]])
                };
                self.ask(w, t, 222, [b, at, d, 0, 0, 0])
            }

            // ---- Socket, memoria e semafori di System V ----
            102 => {
                let nr = *SOCKET.get((b as usize).wrapping_sub(1)).ok_or(EINVAL)?;
                let k = match b { 9 | 10 | 14 | 15 | 8 | 18 | 20 => 4 + (b >= 14 && b < 16) as u64, 11 | 12 => 6, 19 => 5, 4 | 13 => 2, _ => 3 };
                let mut a = self.m(t)?.ints(c, k)?;
                a.resize(6, 0);
                self.i386_sock(w, t, nr, [a[0], a[1], a[2], a[3], a[4], a[5]])
            }
            366 => self.i386_sock(w, t, 54, a),
            117 => {
                // Il numero della chiamata, e per `shmat` una forma vecchia che non usa nessuno.
                match b & 0xFFFF {
                    1 => self.ask(w, t, 65, [c, i, d, 0, 0, 0]),
                    4 => self.thin(w, t, 220, [c, i, d, p, 0, 0], (3, 2), NO),
                    2 => self.ask(w, t, 64, [c, d, s, 0, 0, 0]),
                    3 => {
                        let v = self.m(t)?.u32(i)? as u64;
                        self.i386(w, t, 394, [c, d, s, v, 0, 0])
                    }
                    21 => {
                        let at = self.ask(w, t, 30, [c, i, d, 0, 0, 0])?;
                        Ok(self.m(t)?.put_ints(s, &[at]).map(|_| 0)?)
                    }
                    22 => self.ask(w, t, 67, [i, 0, 0, 0, 0, 0]),
                    23 => self.ask(w, t, 29, [c, d, s, 0, 0, 0]),
                    24 => self.i386(w, t, 396, [c, d, i, 0, 0, 0]),
                    _ => Err(Halt::E(ENOSYS)),
                }
            }
            394 | 396 if (if n == 394 { d } else { c }) & 0xFF == 2 => {
                let at = self.m(t)?.lay(&[0; 112]);
                self.ask(w, t, if n == 394 { 66 } else { 31 }, if n == 394 { [b, c, 2, at, 0, 0] } else { [b, 2, at, 0, 0, 0] })?;
                let m = self.m(t)?;
                let v = m.get(at, 112)?;
                let f = |o| (le(&v, o, 8), 4);
                let mut o = v[..36].to_vec();
                if n == 394 {
                    o.extend(pack(&[f(48), (0, 4), f(64), (0, 4), f(80), (0, 8)]));
                } else {
                    o.extend(pack(&[f(48), f(56), (0, 4), f(64), (0, 4), f(72), (0, 4), f(80), f(84), f(88), (0, 8)]));
                }
                Ok(m.write(if n == 394 { s } else { d }, &o).map(|_| 0)?)
            }
            394 => self.ask(w, t, 66, a),
            396 => self.ask(w, t, 31, a),
            _ => match TO64.get(haiku_caps::nospec(n as usize, TO64.len())).copied().filter(|_| n < TO64.len() as u64).unwrap_or(N) {
                // Dal 424 in poi sono gli stessi dappertutto; `clone3` ha strutture sue, e chi non la trova usa `clone`.
                N if (424..600).contains(&n) && n != 435 => self.ask(w, t, n, a),
                N => {
                    *self.unknown.entry(n + 10_000).or_default() += 1;
                    Err(Halt::E(ENOSYS))
                }
                nr => self.ask(w, t, nr as u64, a),
            },
        }
    }

    /// Le attese di un socket sono due numeri `long`.
    fn i386_sock(&mut self, w: &mut World, t: usize, nr: u64, mut a: [u64; 6]) -> Out {
        if nr == 54 && a[1] == 1 && matches!(a[2], 20 | 21) && a[4] >= 8 {
            a[4] = 16;
            return self.thin(w, t, 54, a, (3, 2), (0, 0));
        }
        self.ask(w, t, nr, a)
    }

    /// `struct user_desc` ad `a`: quale delle voci del thread (-1: una libera) e il suo descrittore.
    fn area(&mut self, t: usize, a: u64) -> Result<(usize, u64), i64> {
        let v = self.m(t)?.ints(a, 4)?;
        let tls = self.tasks[t].cpu.tls;
        let k = if v[0] == u32::MAX as u64 { tls.iter().position(|d| *d == 0).ok_or(ESRCH)? } else { (v[0] as usize).wrapping_sub(12) };
        let f = v[3];
        // Vuoto, o «non c'è»: la voce si libera.
        let none = f & 0x20 != 0 || v[1] | v[2] | f == 0;
        let desc = if none { 0 } else { segment(v[1] as u32, v[2] as u32, (f >> 1 & 1) << 2 | (f >> 3 & 1 ^ 1) << 1, (f >> 4 & 1) << 3 | (f & 1) << 2 | f >> 6 & 1) };
        if k < 3 { Ok((k, desc)) } else { Err(EINVAL) }
    }

    /// Ritorno dal gestore di un segnale (`frame`).
    fn back(&mut self, t: usize, rt: bool) -> Out {
        let sp = (self.tasks[t].cpu.regs[RSP] as u32).wrapping_sub(if rt { 4 } else { 8 }) as u64;
        let v = self.m(t)?.ints(sp + if rt { 164 } else { 8 }, 24)?;
        let x = &mut self.tasks[t];
        x.cpu.seg = [v[1] as u16, v[0] as u16];
        PLACE.iter().for_each(|&(k, i)| x.cpu.regs[i] = v[k]);
        x.cpu.regs[RFLAGS] = v[16] & 0xCD5 | 0x202;
        x.mask = if rt { v[22] | v[23] << 32 } else { v[20] | v[22] << 32 };
        self.back_to(t, sp)
    }
}

/// I registri nel `sigcontext`.
const PLACE: [(usize, usize); 9] = [(4, RDI), (5, RSI), (6, RBP), (7, RSP), (8, RBX), (9, RDX), (10, RCX), (11, RAX), (14, RIP)];

/// Dove va e com'è fatta la cornice di un segnale per un gestore a 32 bit: a chi ha chiesto i dettagli (`SA_SIGINFO`) anche `siginfo` e
/// `ucontext`. I registri diventano quelli del gestore. `top` è la cima della pila, `mask` i segnali bloccati finora.
pub(crate) fn frame(c: &mut Cpu, top: u64, [h, flags, back, _]: [u64; 4], [sig, code, addr]: [u64; 3], alt: [u64; 3], mask: u64) -> (u64, Vec<u8>) {
    let rt = flags & 4 != 0;
    let mut sc = [0u64; 24];
    (sc[0], sc[1], sc[2], sc[3]) = (c.seg[1] as u64, c.seg[0] as u64, 0x2B, 0x2B);
    PLACE.iter().for_each(|&(k, i)| sc[k] = c.regs[i]);
    (sc[12], sc[15], sc[16], sc[17], sc[18], sc[20], sc[21]) = (if sig == 11 { 14 } else { 0 }, CODE32, c.regs[RFLAGS], c.regs[RSP], 0x2B, mask, addr);
    (sc[22], sc[23]) = if rt { (mask, mask >> 32) } else { (mask >> 32, 0) };
    let long = if rt { 4 + 32 + 5 + 24 } else { 2 + 24 };
    let sp = ((top as u32).wrapping_sub(long * 4 - 4) & !15).wrapping_sub(4) as u64;
    let back = if flags & 0x0400_0000 != 0 { back } else { GATE + if rt { 8 } else { 0 } };
    let mut f = vec![back, sig];
    if rt {
        f.extend([sp + 16, sp + 144, sig, 0, code, addr]);
        f.resize(4 + 32 + 2, 0);
        f.extend(alt);
    }
    f.extend(sc);
    let r = &mut c.regs;
    (r[RAX], r[RDX], r[RCX], r[RSP], r[RIP], r[RFLAGS]) = (sig, if rt { sp + 16 } else { 0 }, if rt { sp + 144 } else { 0 }, sp, h, 0x202);
    (sp, f.iter().flat_map(|x| (*x as u32).to_le_bytes()).collect())
}
