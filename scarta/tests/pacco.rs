//! I file del pacco di sistema (`sistema/lista.txt`), compressi come fa `sistema/build.rs`: il kernel li scioglie
//! con `lzma::esatti`, e devono tornare com'erano. Vuole `xz`.
use haiku_scarta::lzma::esatti;
use std::{fs, path::Path, process::Command, thread};

#[test]
fn ogni_file_del_pacco_torna_uguale() {
    let radice = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let lista = fs::read_to_string(radice.join("sistema/lista.txt")).unwrap();
    let nomi: Vec<&str> = lista.lines().filter(|l| !l.is_empty()).collect();
    for gruppo in nomi.chunks(4) {
        thread::scope(|s| for nome in gruppo {
            s.spawn(move || {
                let f = radice.join(nome);
                let veri = fs::read(&f).unwrap();
                let z = Command::new("xz").args(["--format=lzma", "-9e", "-c"]).arg(&f).output().expect("manca xz").stdout;
                assert!(esatti(z[0], &z[13..], veri.len(), veri.len()).as_deref() == Some(&veri[..]), "{nome}");
                // Troncato: niente, non mezzo file.
                assert!(esatti(z[0], &z[13..z.len() / 2], veri.len(), veri.len()).as_deref() != Some(&veri[..]), "{nome}");
            });
        });
    }
}
