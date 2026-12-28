//! Spazi di colore e funzioni: tutto finisce in 0x00RRGGBB.
use crate::obj::{Dict, File, Lex, Obj};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// `floor` e radici senza libreria.
pub fn floor(x: f32) -> f32 {
    hdraw::geom::floorf(x)
}
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = f32::from_bits((x.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..3 {
        g = 0.5 * (g + x / g);
    }
    g
}

pub enum Func {
    /// Campioni: dominio, intervallo, dimensioni, valori per punto (già scalati).
    Sampled(Vec<f32>, Vec<usize>, usize, Vec<f32>),
    Exp(Vec<f32>, Vec<f32>, f32),
    Stitch(Vec<f32>, Vec<Func>, Vec<f32>, Vec<f32>),
    Calc(Vec<f32>, Vec<Obj>),
    /// Un array di funzioni a un'uscita.
    Many(Vec<Func>),
}

fn nums(f: &File, o: &Obj) -> Vec<f32> {
    f.resolve(o).arr().iter().map(|o| f.resolve(o).num() as f32).collect()
}

impl Func {
    pub fn load(f: &File, o: &Obj, depth: u8) -> Option<Func> {
        let o = f.resolve(o);
        if depth > 4 {
            return None;
        }
        if let Obj::Arr(a) = &o {
            return Some(Func::Many(a.iter().filter_map(|o| Func::load(f, o, depth + 1)).collect()));
        }
        let d: &Dict = o.dict()?;
        let n = |k: &str| nums(f, crate::obj::get(d, k));
        Some(match f.key(d, "FunctionType").int() {
            0 => {
                let size: Vec<usize> = n("Size").iter().map(|&v| v as usize).collect();
                let range = n("Range");
                let bps = f.key(d, "BitsPerSample").int().clamp(1, 32) as usize;
                let data = f.stream_data(&o)?;
                let m = range.len() / 2;
                let total = size.iter().try_fold(m, |a, &s| a.checked_mul(s))?.min(data.len() * 8 / bps);
                let dec = n("Decode");
                let dec = if dec.len() == 2 * m { dec } else { range.clone() };
                let max = ((1u64 << bps) - 1) as f32;
                let v = (0..total)
                    .map(|i| {
                        let bit = i * bps;
                        let x = (0..bps).fold(0u64, |a, k| a << 1 | (data[(bit + k) / 8] >> (7 - (bit + k) % 8) & 1) as u64);
                        dec[2 * (i % m)] + x as f32 / max * (dec[2 * (i % m) + 1] - dec[2 * (i % m)])
                    })
                    .collect();
                Func::Sampled(n("Domain"), size, m, v)
            }
            2 => {
                let (mut a, mut b) = (n("C0"), n("C1"));
                if a.is_empty() {
                    a.push(0.0);
                }
                if b.is_empty() {
                    b.push(1.0);
                }
                Func::Exp(a, b, f.key(d, "N").num() as f32)
            }
            3 => Func::Stitch(n("Domain"), f.key(d, "Functions").arr().iter().filter_map(|o| Func::load(f, o, depth + 1)).collect(), n("Bounds"), n("Encode")),
            4 => {
                let data = f.stream_data(&o)?;
                let mut l = Lex::new(&data);
                let mut code = Vec::new();
                while let Some(o) = l.obj() {
                    code.push(o);
                }
                // Senza le graffe di fuori.
                let brace = |o: Option<&Obj>, c: &[u8]| matches!(o, Some(Obj::Op(w)) if w.as_slice() == c);
                if brace(code.first(), b"{") && brace(code.last(), b"}") {
                    code.pop();
                    code.remove(0);
                }
                Func::Calc(n("Range"), code)
            }
            _ => return None,
        })
    }

    pub fn eval(&self, x: &[f32]) -> Vec<f32> {
        match self {
            Func::Sampled(dom, size, m, v) => {
                // Il campione più vicino.
                let (mut at, mut stride) = (0, *m);
                for (i, &s) in size.iter().enumerate() {
                    let (lo, hi) = (dom.get(2 * i).copied().unwrap_or(0.0), dom.get(2 * i + 1).copied().unwrap_or(1.0));
                    let t = ((x.get(i).copied().unwrap_or(0.0) - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
                    at += (t * (s.max(1) - 1) as f32 + 0.5) as usize * stride;
                    stride *= s;
                }
                (0..*m).map(|k| v.get(at + k).copied().unwrap_or(0.0)).collect()
            }
            Func::Exp(a, b, n) => {
                let t = x.first().copied().unwrap_or(0.0).max(0.0);
                // Esponenti non interi: fra le due potenze vicine basta a una sfumatura.
                let pw = |n: i32| (0..n).fold(1.0, |p, _| p * t);
                let k = floor(n.clamp(0.0, 16.0));
                let t = if *n == k {
                    pw(k as i32)
                } else if *n < 1.0 {
                    sqrt(t)
                } else {
                    pw(k as i32) + (pw(k as i32 + 1) - pw(k as i32)) * (n - k)
                };
                a.iter().zip(b).map(|(a, b)| a + t * (b - a)).collect()
            }
            Func::Stitch(dom, fs, bounds, enc) => {
                let t = x.first().copied().unwrap_or(0.0);
                let k = bounds.iter().take_while(|&&b| t >= b).count().min(fs.len().saturating_sub(1));
                let lo = if k == 0 { dom.first().copied().unwrap_or(0.0) } else { bounds[k - 1] };
                let hi = bounds.get(k).copied().unwrap_or_else(|| dom.get(1).copied().unwrap_or(1.0));
                let (a, b) = (enc.get(2 * k).copied().unwrap_or(0.0), enc.get(2 * k + 1).copied().unwrap_or(1.0));
                let t = a + (t - lo) / (hi - lo).max(1e-6) * (b - a);
                fs.get(k).map_or(Vec::new(), |f| f.eval(&[t]))
            }
            Func::Many(fs) => fs.iter().flat_map(|f| f.eval(x)).collect(),
            Func::Calc(range, code) => {
                let mut st: Vec<f32> = x.to_vec();
                calc(code, &mut 0, &mut st, 0);
                let n = range.len() / 2;
                st.split_off(st.len().saturating_sub(n))
            }
        }
    }
}

/// Calcolatore PostScript (funzioni di tipo 4).
fn calc(code: &[Obj], i: &mut usize, st: &mut Vec<f32>, depth: u8) {
    // I blocchi «{ … }» in attesa di `if` e `ifelse`.
    let mut blocks: Vec<usize> = Vec::new();
    let mut steps = 0;
    while *i < code.len() && steps < 4096 && depth < 16 {
        steps += 1;
        let o = &code[*i];
        *i += 1;
        let w = match o {
            Obj::Num(n) => {
                st.push(*n as f32);
                continue;
            }
            Obj::Bool(b) => {
                st.push(*b as u8 as f32);
                continue;
            }
            Obj::Op(w) => w.as_slice(),
            _ => continue,
        };
        if w == b"{" {
            blocks.push(*i);
            let mut open = 1;
            while *i < code.len() && open > 0 {
                if let Obj::Op(w) = &code[*i] {
                    open += (w.as_slice() == b"{") as i32 - (w.as_slice() == b"}") as i32;
                }
                *i += 1;
            }
            continue;
        }
        if w == b"}" {
            return;
        }
        let mut pop = || st.pop().unwrap_or(0.0);
        match w {
            b"if" => {
                if let Some(mut at) = blocks.pop() {
                    if pop() != 0.0 {
                        calc(code, &mut at, st, depth + 1);
                    }
                }
            }
            b"ifelse" => {
                let (no, yes) = (blocks.pop(), blocks.pop());
                if let Some(mut at) = if pop() != 0.0 { yes } else { no } {
                    calc(code, &mut at, st, depth + 1);
                }
            }
            b"dup" => st.extend(st.last().copied()),
            b"pop" => _ = pop(),
            b"exch" => {
                let n = st.len();
                if n > 1 {
                    st.swap(n - 1, n - 2);
                }
            }
            b"copy" => {
                let n = (pop() as usize).min(st.len());
                st.extend_from_within(st.len() - n..);
            }
            b"index" => {
                let n = pop() as usize;
                st.extend(st.len().checked_sub(n + 1).map(|k| st[k]));
            }
            b"roll" => {
                let (j, n) = (pop() as i32, (pop() as usize).min(st.len()));
                if n > 0 {
                    let k = st.len() - n;
                    st[k..].rotate_right(j.rem_euclid(n as i32) as usize);
                }
            }
            b"neg" | b"abs" | b"floor" | b"truncate" | b"cvi" | b"round" | b"ceiling" | b"sqrt" | b"cvr" | b"not" => {
                let a = pop();
                st.push(match w {
                    b"neg" => -a,
                    b"abs" => a.abs(),
                    b"floor" => floor(a),
                    b"ceiling" => -floor(-a),
                    b"round" => floor(a + 0.5),
                    b"sqrt" => sqrt(a),
                    b"not" => (a == 0.0) as u8 as f32,
                    b"cvr" => a,
                    _ => a as i32 as f32,
                });
            }
            _ => {
                let (b, a) = (pop(), pop());
                let t = |c: bool| c as u8 as f32;
                st.push(match w {
                    b"add" => a + b,
                    b"sub" => a - b,
                    b"mul" => a * b,
                    b"div" => a / if b == 0.0 { 1e-6 } else { b },
                    b"idiv" => (a as i32 / (b as i32).max(1)) as f32,
                    b"mod" => (a as i32 % (b as i32).max(1)) as f32,
                    b"eq" => t(a == b),
                    b"ne" => t(a != b),
                    b"gt" => t(a > b),
                    b"ge" => t(a >= b),
                    b"lt" => t(a < b),
                    b"le" => t(a <= b),
                    b"and" => t(a != 0.0 && b != 0.0),
                    b"or" => t(a != 0.0 || b != 0.0),
                    b"xor" => t((a != 0.0) != (b != 0.0)),
                    b"exp" => (0..b.clamp(0.0, 32.0) as i32).fold(1.0, |p, _| p * a),
                    _ => 0.0,
                });
            }
        }
    }
}

pub enum Space {
    Gray,
    Rgb,
    Cmyk,
    /// Tavolozza: colori già in RGB.
    Indexed(Vec<u32>),
    /// Separation e DeviceN: funzione verso lo spazio alternativo.
    Tint(usize, Box<Space>, Box<Func>),
    Lab,
    Pattern(Option<Box<Space>>),
}

pub fn rgb(r: f32, g: f32, b: f32) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    c(r) << 16 | c(g) << 8 | c(b)
}

impl Space {
    pub fn n(&self) -> usize {
        match self {
            Space::Gray | Space::Indexed(_) => 1,
            Space::Rgb | Space::Lab => 3,
            Space::Cmyk => 4,
            Space::Tint(n, ..) => *n,
            Space::Pattern(b) => b.as_ref().map_or(0, |b| b.n()),
        }
    }

    pub fn color(&self, c: &[f32]) -> u32 {
        let at = |i: usize| c.get(i).copied().unwrap_or(0.0);
        match self {
            Space::Gray => rgb(at(0), at(0), at(0)),
            Space::Rgb => rgb(at(0), at(1), at(2)),
            Space::Cmyk => {
                // L'inchiostro nero smorza tutto; i tre colori un poco meno del teorico, come nei lettori.
                let k = 1.0 - at(3);
                rgb((1.0 - at(0)) * k, (1.0 - at(1) * 0.93) * k, (1.0 - at(2) * 0.9) * k)
            }
            Space::Indexed(t) => t.get(at(0).max(0.0) as usize).copied().unwrap_or(0),
            Space::Tint(_, alt, f) => alt.color(&f.eval(c)),
            Space::Lab => {
                let l = at(0) / 100.0;
                rgb(l + at(1) / 400.0, l - at(1) / 800.0, l - at(2) / 300.0)
            }
            Space::Pattern(b) => b.as_ref().map_or(0x80_8080, |b| b.color(c)),
        }
    }

    /// Lo spazio `o`; i nomi si cercano in `res`/ColorSpace.
    pub fn load(f: &File, o: &Obj, res: &Dict, depth: u8) -> Space {
        let o = f.resolve(o);
        if depth > 5 {
            return Space::Gray;
        }
        let (name, a): (&[u8], &[Obj]) = match &o {
            Obj::Name(n) => (n, &[]),
            Obj::Arr(a) => (a.first().map_or(b"", |o| o.name()), a),
            _ => (b"", &[]),
        };
        let at = |i: usize| a.get(i).map(|o| f.resolve(o)).unwrap_or_default();
        let sub = |i: usize| Space::load(f, a.get(i).unwrap_or(&Obj::Null), res, depth + 1);
        match name {
            b"DeviceGray" | b"CalGray" | b"G" => Space::Gray,
            b"DeviceRGB" | b"CalRGB" | b"RGB" => Space::Rgb,
            b"DeviceCMYK" | b"CMYK" => Space::Cmyk,
            b"Lab" => Space::Lab,
            b"ICCBased" => match at(1).dict().map_or(3, |d| f.key(d, "N").int()) {
                1 => Space::Gray,
                4 => Space::Cmyk,
                _ => Space::Rgb,
            },
            b"Indexed" | b"I" => {
                let base = sub(1);
                let table = match at(3) {
                    Obj::Str(s) => s.to_vec(),
                    t => f.stream_data(&t).unwrap_or_default(),
                };
                let n = base.n().max(1);
                let lab = matches!(base, Space::Lab);
                Space::Indexed(
                    table
                        .chunks_exact(n)
                        .take((at(2).int().clamp(0, 255) + 1) as usize)
                        .map(|c| {
                            let v: Vec<f32> = c
                                .iter()
                                .enumerate()
                                .map(|(i, &b)| {
                                    if lab {
                                        if i == 0 {
                                            b as f32 / 2.55
                                        } else {
                                            b as f32 - 128.0
                                        }
                                    } else {
                                        b as f32 / 255.0
                                    }
                                })
                                .collect();
                            base.color(&v)
                        })
                        .collect(),
                )
            }
            b"Separation" | b"DeviceN" => {
                let n = if name == b"DeviceN" { at(1).arr().len() } else { 1 };
                match Func::load(f, &at(3), 0) {
                    Some(t) => Space::Tint(n, Box::new(sub(2)), Box::new(t)),
                    None => Space::Gray,
                }
            }
            b"Pattern" => Space::Pattern((a.len() > 1).then(|| Box::new(sub(1)))),
            _ => {
                let spaces = f.key(res, "ColorSpace");
                match spaces.dict().map(|d| crate::obj::get(d, core::str::from_utf8(name).unwrap_or("")).clone()) {
                    Some(o) if !matches!(o, Obj::Null) => Space::load(f, &o, res, depth + 1),
                    _ => Space::Gray,
                }
            }
        }
    }
}
