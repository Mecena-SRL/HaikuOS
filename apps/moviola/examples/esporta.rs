//! Esporta il film di prova: `cargo run --release --example esporta -- CARTELLA-DEI-FILE USCITA CONSEGNA…`
//! (le consegne di `consegna::CONSEGNE`: `web`, `meglio`…). I file finiscono nella cartella USCITA.
use haiku_app_moviola::{consegna, esporta::{Consegna, Esce}, pellicola::{File, Passo}, prova, Moviola, Uscita};
use std::{io::Write, os::unix::fs::FileExt, rc::Rc, time::Instant};

struct Disco(std::fs::File, u32);
impl File for Disco {
    fn lungo(&self) -> u64 {
        self.0.metadata().map_or(0, |m| m.len())
    }
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize {
        self.0.read_at(b, da).unwrap_or(0)
    }
    fn chi(&self) -> u32 {
        self.1
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (da, su) = (&a[1], &a[2]);
    let apri = |i: u32| std::fs::File::open(format!("{da}/{}", prova::FILE[i as usize])).ok().map(|f| Rc::new(Disco(f, i)) as Rc<dyn File>);
    let mut m = Moviola::nuova(vec![Box::new(Vec::new()), Box::new(Vec::new())], 0);
    m.misura(1410, 870, 256);
    for (i, nome) in (0..).zip(prova::FILE) {
        m.arriva_file(nome, apri(i).expect(nome));
    }
    m.monta_prova();
    for k in &a[3..] {
        m.consegna(k);
        let Some(Uscita::Esporta(n, insieme, r)) = m.uscite.pop() else { panic!("{k}?") };
        let t = Instant::now();
        let mut c = Consegna::nuova(&r, None, None, &mut |i| apri(i));
        let (mut nome, mut dati) = (String::new(), Vec::new());
        let scrivi = |nome: &str, dati: &[u8]| std::fs::write(format!("{su}/{nome}"), dati).unwrap();
        loop {
            let p = c.passo(&|| true).expect("esporta");
            for e in c.esce.drain(..) {
                match e {
                    Esce::File(n) => {
                        if !nome.is_empty() {
                            scrivi(&nome, &dati);
                        }
                        (nome, dati) = (n, Vec::new());
                    }
                    Esce::Pezzo(b) => dati.write_all(&b).unwrap(),
                    Esce::Testa(b) => dati.splice(0..0, b).for_each(drop),
                    Esce::Daccapo => dati.clear(),
                }
            }
            if p == Passo::Fatto {
                break;
            }
        }
        scrivi(&nome, &dati);
        println!("{insieme}: {:.1} s", t.elapsed().as_secs_f32());
        m.esportata(n, consegna::Esito::Salvata);
    }
}
