//! Matrice per vettori sulle schede, con gli stessi numeri di `mat`.
//!
//! Buffer 0 una fascia della matrice, 1 i vettori uno dopo l'altro, 2 i risultati (tutte le righe del
//! primo vettore, poi del secondo). Parametri: righe, blocchi per riga, parole di intestazione, parole di
//! una riga, fili utili. Un filo per ogni riga di ogni vettore: quelli in più, che servono a completare un
//! blocco, non fanno niente.

use haiku_gpu::{BinOp, Program, UnOp, R};

use crate::mat::{x_words, Form};

/// Operazioni al massimo.
pub const OPS: usize = 640;

pub fn params(form: Form, rows: usize, blocks: usize, vecs: usize) -> [u32; 5] {
    [rows as u32, blocks as u32, form.head(blocks) as u32, form.stride(blocks) as u32, (rows * vecs) as u32]
}

pub fn program<const N: usize>(form: Form, p: &mut Program<N>) {
    let [rows, blocks, head, stride, threads] = [0, 1, 2, 3, 4].map(|i| p.param(i));
    let (g, two) = (p.gid(), p.konst(2));
    let good = p.bin(BinOp::Lt, g, threads);
    p.begin_if(good);
    let (vec, r) = (p.bin(BinOp::Div, g, rows), p.bin(BinOp::Rem, g, rows));
    let row = p.mul(r, stride);
    let body = p.add(row, head);
    let xw = p.konst(x_words(1) as u32);
    let xw = p.mul(xw, blocks);
    let x = p.mul(vec, xw);
    let eight = p.konst(8);
    let scales = p.mad(blocks, eight, x);
    let sums = p.add(scales, blocks);
    let (one, low, k16, by) = (p.konst(1), p.konst(15), p.konst(16), p.konst(24));
    let left: [R; 4] = [24, 16, 8, 0].map(|s| p.konst(s));
    let words: [R; 8] = core::array::from_fn(|i| p.konst(i as u32));
    let (all, b) = (p.konst(0), p.konst(0));
    let load = |p: &mut Program<N>, buf, at| {
        let at = p.shl(at, two);
        p.load(buf, at)
    };
    p.begin_loop();
    let done = p.ge(b, blocks);
    p.break_if(done);
    let sum = p.konst(0);
    let xb = p.mad(b, eight, x);
    let xs: [R; 8] = core::array::from_fn(|i| {
        let at = p.add(xb, words[i]);
        load(p, 1, at)
    });
    // Un numero con segno da un byte: su in cima, poi giù ripetendo il segno.
    let byte = |p: &mut Program<N>, v, l| {
        let v = p.shl(v, l);
        p.sar(v, by)
    };
    match form {
        Form::Q8 => {
            let wb = p.mad(b, eight, body);
            for i in 0..8 {
                let at = p.add(wb, words[i]);
                let w = load(p, 0, at);
                for l in left {
                    let (a, c) = (byte(p, w, l), byte(p, xs[i], l));
                    let s = p.mad(a, c, sum);
                    p.set(sum, s);
                }
            }
        }
        Form::Q4 => {
            let wb = p.mad(b, words[4], body);
            for i in 0..4 {
                let at = p.add(wb, words[i]);
                let w = load(p, 0, at);
                for (l, up) in left.into_iter().zip([0, 8, 16, 24]) {
                    for high in 0..2 {
                        let by = p.konst(up + 4 * high);
                        let q = p.shr(w, by);
                        let q = p.and(q, low);
                        let c = byte(p, xs[i + 4 * high as usize], l);
                        let s = p.mad(q, c, sum);
                        p.set(sum, s);
                    }
                }
            }
        }
    }
    let at = p.add(scales, b);
    let s = load(p, 1, at);
    let v = p.un(UnOp::IToF, sum);
    let v = p.bin(BinOp::FMul, v, s);
    match form {
        Form::Q8 => {
            let at = p.shr(b, one);
            let at = p.add(row, at);
            let h = load(p, 0, at);
            let odd = p.and(b, one);
            let by = p.mul(odd, k16);
            let h = p.shr(h, by);
            let k = p.un(UnOp::HToF, h);
            let a = p.fmad(k, v, all);
            p.set(all, a);
        }
        Form::Q4 => {
            let at = p.add(row, b);
            let h = load(p, 0, at);
            let k = p.un(UnOp::HToF, h);
            let a = p.fmad(k, v, all);
            let h = p.shr(h, k16);
            let m = p.un(UnOp::HToF, h);
            let at = p.add(sums, b);
            let t = load(p, 1, at);
            let a = p.fmad(m, t, a);
            p.set(all, a);
        }
    }
    let n = p.add(b, one);
    p.set(b, n);
    p.end_loop();
    let at = p.shl(g, two);
    p.store(2, at, all);
    p.end_if();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mat::{dot, noise, pack, pack_x, B};
    use crate::gguf::Kind;
    use haiku_gpu::cpu;

    #[test]
    fn come_il_processore() {
        for (form, kind, size) in [(Form::Q8, Kind::Q8_0, 34), (Form::Q4, Kind::Q4_0, 18)] {
            let (rows, n) = (5, 3);
            let mut m = vec![0u32; rows * form.stride(n)];
            for (r, row) in m.chunks_exact_mut(form.stride(n)).enumerate() {
                let src: Vec<u8> = (0..n * size).map(|i| if i % size == 1 { 0x2C } else { ((i + r * 31) * 97 >> 2) as u8 }).collect();
                pack(kind, &src, &mut vec![0.0; n * B], row);
            }
            let mut x = vec![0; 2 * x_words(n)];
            x.chunks_exact_mut(x_words(n)).enumerate().for_each(|(i, x)| pack_x(&noise(i as u32 + 1, n * B), x));
            let mut p = Program::<OPS>::new();
            program(form, &mut p);
            let mut out = vec![0; 2 * rows];
            cpu::run(&p, &params(form, rows, n, 2), &mut [&mut m.clone(), &mut x.clone(), &mut out], 2 * rows as u32).unwrap();
            for (g, &o) in out.iter().enumerate() {
                let want = dot(form, n, &m[g % rows * form.stride(n)..], &x[g / rows * x_words(n)..]);
                assert!((f32::from_bits(o) - want).abs() <= want.abs().max(1.0) * 1e-5, "{form:?} {g}: {} {want}", f32::from_bits(o));
            }
        }
    }
}
