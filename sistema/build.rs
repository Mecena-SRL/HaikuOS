//! Con `pacco`: mette in fila i file di `lista.txt` in un pacco (intestazione di 16 byte: 'HPAK',
//! lunghezza, impronta; ogni file allineato a 16, compresso LZMA con `xz` se così occupa meno di tre quarti) e scrive la tabella che il kernel tiene con sé.
//! Il pacco va in `HAIKU_PACCO` (lo passa `x86/scripts/build.sh`).
use std::io::Write;
use std::process::{Command, Stdio};
use std::{env, fs, path::PathBuf, thread};

/// `dati` in LZMA (proprietà, 8 byte di misura, dati), se conviene. Senza `xz` il pacco viene più grande, ma va.
fn stringi(dati: &[u8]) -> Option<Vec<u8>> {
    let mut p = Command::new("xz").args(["--format=lzma", "-9e", "-c"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    let mut dentro = p.stdin.take()?;
    let o = thread::scope(|s| {
        s.spawn(move || dentro.write_all(dati));
        p.wait_with_output()
    });
    o.ok().filter(|o| o.status.success() && o.stdout.len() < dati.len() / 4 * 3).map(|o| o.stdout)
}

fn main() {
    println!("cargo:rerun-if-changed=lista.txt");
    println!("cargo:rerun-if-env-changed=HAIKU_PACCO");
    let qui = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let radice = qui.parent().unwrap();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut pacco = vec![0u8; 16];
    let mut tabella = String::from("pub const TABELLA: &[(&str, usize, usize, usize)] = &[\n");
    if env::var_os("CARGO_FEATURE_PACCO").is_some() {
        if Command::new("xz").arg("--version").output().is_err() {
            println!("cargo:warning=manca xz: i file del pacco restano interi, e un aggiornamento può non starci");
        }
        let lista = fs::read_to_string("lista.txt").unwrap();
        let mut file: Vec<_> = lista.lines().filter(|l| !l.is_empty()).map(|nome| {
            let file = radice.join(nome);
            println!("cargo:rerun-if-changed={}", file.display());
            (nome, fs::read(&file).unwrap_or_else(|e| panic!("{nome}: {e}")), None)
        }).collect();
        // Quanti ne regge il computer, per volta.
        for gruppo in file.chunks_mut(thread::available_parallelism().map_or(4, |n| n.get())) {
            thread::scope(|s| for (_, dati, stretto) in gruppo { s.spawn(|| *stretto = stringi(dati)); });
        }
        for (nome, dati, stretto) in &file {
            // Nome, posto, byte nel pacco, byte veri.
            let messi = stretto.as_ref().unwrap_or(dati);
            tabella += &format!("    ({nome:?}, {}, {}, {}),\n", pacco.len(), messi.len(), dati.len());
            pacco.extend_from_slice(messi);
            pacco.resize(pacco.len().next_multiple_of(16), 0);
        }
    }
    // FNV-1a a parole di 8 byte: la stessa di `impronta` in lib.rs.
    let h = pacco[16..].chunks_exact(8).fold(0xcbf2_9ce4_8422_2325u64, |h, w| (h ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x100_0000_01b3));
    let len = pacco.len() as u32;
    pacco[..4].copy_from_slice(b"HPAK");
    pacco[4..8].copy_from_slice(&len.to_le_bytes());
    pacco[8..16].copy_from_slice(&h.to_le_bytes());
    tabella += &format!("];\npub const LEN: usize = {len};\npub const IMPRONTA: u64 = {h:#x};\n");
    fs::write(out.join("tabella.rs"), tabella).unwrap();
    if env::var_os("CARGO_FEATURE_PACCO").is_some() {
        let dove = env::var_os("HAIKU_PACCO").map(PathBuf::from).unwrap_or_else(|| out.join("sistema.pak"));
        println!("cargo:rerun-if-changed={}", dove.display());
        fs::write(dove, pacco).unwrap();
    }
}
