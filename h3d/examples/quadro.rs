//! Una scena di prova da guardare, in un file PPM: `cargo run --release --example quadro -- quadro.ppm`.
#[path = "../tests/banco/mod.rs"]
mod banco;
#[path = "../tests/scene/mod.rs"]
mod scene;

use haiku_gpu::{hal::Lines, soft::Soft, Op};

fn main() {
    let (linee, [w, h]) = (Lines::new(), [900, 750]);
    let (mut ram, mut ops) = (vec![0u32; 1 << 24], vec![Op::Loop; 1 << 18]);
    let px = scene::quadro(&mut Soft::<64, 64>::new("prova", &mut ram, &mut ops, &linee, || 0).with(1, banco::compila), &linee, [w, h]);
    let mut f = format!("P6 {w} {h} 255\n").into_bytes();
    f.extend(px.iter().flat_map(|p| p.to_le_bytes()[..3].to_vec()));
    std::fs::write(std::env::args().nth(1).expect("dove lo salvo?"), f).unwrap();
}
