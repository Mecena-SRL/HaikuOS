//! Fotografa Moviola: `cargo run --release --example foto -- CARTELLA-DEI-FILE USCITA [larga alta scala]`.
//! La cartella ha i file di `prova::FILE`.
use haiku_app_moviola::{consegna, pellicola::File, prova, Moviola};
use std::{cell::RefCell, io::{Read, Seek, SeekFrom}, rc::Rc, time::Instant};

struct Disco(RefCell<std::fs::File>, u64);
impl File for Disco {
    fn lungo(&self) -> u64 {
        self.1
    }
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize {
        let mut f = self.0.borrow_mut();
        if f.seek(SeekFrom::Start(da)).is_err() {
            return 0;
        }
        let mut n = 0;
        while let Ok(k @ 1..) = f.read(&mut b[n..]) {
            n += k;
        }
        n
    }
}

fn salva(m: &Moviola, nome: &str) {
    let i = prisma::Image { w: m.largo as u32, h: m.alto as u32, px: m.px.clone() };
    std::fs::write(nome, prisma::image::encode(&i, prisma::image::Format::Png, 60).unwrap()).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (da, su) = (&a[1], &a[2]);
    let n = |i: usize, z: i32| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(z);
    let mut m = Moviola::nuova(vec![Box::new(Vec::new()), Box::new(Vec::new())], 0);
    let (w, h, s) = (n(3, 1410), n(4, 870), n(5, 256));
    m.misura(w, h, s);
    m.giro(0.0, 0, &|| true);
    m.disegna();
    salva(&m, &format!("{su}/vuota.png"));
    let t = Instant::now();
    for nome in prova::FILE {
        let f = std::fs::File::open(format!("{da}/{nome}")).expect(nome);
        let l = f.metadata().unwrap().len();
        m.arriva_file(nome, Rc::new(Disco(RefCell::new(f), l)));
    }
    m.monta_prova();
    println!("aperto in {:?}", t.elapsed());
    for (i, modo) in ["Semplice", "Avanzata", "Pro"].iter().enumerate() {
        m.tasto(&format!("Ctrl+Alt+{}", i + 1));
        for _ in 0..400 {
            let t = Instant::now();
            let ancora = m.giro(0.0, 0, &|| t.elapsed().as_millis() > 200);
            m.disegna();
            if !ancora {
                break;
            }
        }
        let t = Instant::now();
        m.misura(w, h + 1, s);
        m.misura(w, h, s);
        m.giro(0.0, 0, &|| true);
        m.disegna();
        println!("{modo}: tutto da capo in {:?}", t.elapsed());
        salva(&m, &format!("{su}/{modo}.png"));
        m.tasto("Ctrl+E");
        m.disegna();
        salva(&m, &format!("{su}/{modo}-esporta.png"));
        m.tasto("Esc");
        (m.v.modo, m.v.pagina) = (i, 0);
    }
    // Una consegna che esce, una che aspetta, una pronta.
    ["web", "colore", "suono"].iter().for_each(|k| m.consegna(k));
    for (i, modo) in ["Semplice", "Avanzata", "Pro"].iter().enumerate() {
        m.tasto(&format!("Ctrl+Alt+{}", i + 1));
        m.v.pagina = 1;
        m.esportando(2, 0.0, 0.0);
        m.esportando(2, 0.4, 6000.0);
        if i == 1 {
            m.esportata(1, consegna::Esito::Pronta);
        }
        m.giro(0.0, 0, &|| false);
        m.disegna();
        salva(&m, &format!("{su}/{modo}-coda.png"));
    }
}
