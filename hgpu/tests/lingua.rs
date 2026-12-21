//! Programmi a caso sull'interprete: sempre validi, e divisi in pezzi danno lo stesso risultato.
mod caso;
use caso::{caso, Taste};
use haiku_gpu::cpu;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[test]
fn programmi_a_caso_divisi_in_pezzi() {
    for seed in 0..300 {
        let c = caso(seed, Taste { wild: true, loose: true, group: true });
        let code = c.p.code().unwrap_or_else(|e| panic!("seme {seed}: {e:?}"));
        let at = |v: &[u32]| v.iter().map(|&x| AtomicU32::new(x)).collect::<Vec<_>>();
        let [out, all] = c.start(128);
        let b = [at(&c.input), at(&out), at(&all)];
        for first in [64, 0] {
            cpu::range(code, &c.params, &[&b[0], &b[1], &b[2]], first, 64).unwrap();
        }
        let got = [1, 2].map(|k: usize| b[k].iter().map(|x| x.load(Relaxed)).collect());
        assert_eq!(c.differ(&c.want(128), &got, 0.0), None, "seme {seed}");
    }
}
