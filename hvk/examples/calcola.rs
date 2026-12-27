//! Fa girare programmi di calcolo SPIR-V. Una riga per programma: `prog.spv entra.bin esce.bin gx gy gz parole`.
#[path = "../tests/banco/mod.rs"]
mod banco;

fn main() {
    for riga in std::io::stdin().lines().map(Result::unwrap) {
        let c: Vec<&str> = riga.split_whitespace().collect();
        let [spv, entra] = [c[0], c[1]].map(|f| banco::parole(&std::fs::read(f).unwrap()));
        let n: Vec<u32> = c[3..].iter().map(|n| n.parse().unwrap()).collect();
        let fuori = std::panic::catch_unwind(|| {
            let s = banco::traduci(&spv, &[]).map_err(|e| format!("{e:?}"))?;
            let gruppi = [n[0], n[1], n[2]];
            let [lento, svelto] = [false, true].map(|v| banco::esegui(s.code().unwrap(), &entra, n[3] as usize, gruppi, v));
            if lento != svelto {
                return Err("il compilato è diverso dall'interprete".to_string());
            }
            Ok(lento)
        });
        match fuori {
            Ok(Ok(v)) => std::fs::write(c[2], v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()).unwrap(),
            Ok(Err(e)) => println!("{}: {e}", c[0]),
            Err(_) => println!("{}: panico", c[0]),
        }
    }
}
