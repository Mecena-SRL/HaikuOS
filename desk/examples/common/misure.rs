//! Una macchina di prova per il Monitor attività (docs/monitor.md): numeri inventati per le anteprime, nel formato vero
//! (`haiku_monitor::foto`). Nel sistema vero li scrive il kernel. I conti tornano come là: ogni µs è di qualcuno e in
//! un luogo, e i totali sono le somme.
use haiku_monitor::foto::{luogo::*, riga, Tipo, LUOGHI, LUOGO, MANCA, SISTEMA};

/// Quante volte al secondo, un po' mosso: `s` secondi dall'inizio, `f` il passo dell'onda.
fn onda(v: u64, s: u64, f: u64) -> u64 {
    let x = (s * f % 41) as i64 - 20;
    (v as i64 + v as i64 * (20 - x.abs() * 2) / 60).max(0) as u64
}

struct App {
    nome: &'static str,
    nota: &'static str,
    /// µs di scheda grafica al secondo, KB, KB sulla scheda, fili, stato.
    n: [u64; 5],
    chiede: [u64; 7],
    quote: [u64; 4],
    /// Dove passa il tempo: luogo, µs e volte al secondo.
    uso: &'static [(usize, u64, u64)],
}

const NO: [u64; 4] = [MANCA; 4];
const FUORI: &str = "guscio nativo";
const APP: [App; 9] = [
    App { nome: "Browser", nota: FUORI, n: [96_000, 1_240_000, MANCA, 4, 1], chiede: [58, 6, 184, 0, 20, 3, 0], quote: [4, 40, 1_500_000, 131_072], uso: &[(SUO, 318_000, 180), (GRAFICA, 38_000, 58), (SCRIVANIA, 4_000, 60), (FILE, 2_000, 6), (RETE, 41_000, 184), (KERNEL, 9_000, 271), (MK_MEM, 3_000, 40), (MK_GPU, 2_000, 58), (MK_DISCO, 900, 3), (MK_RETE, 1_200, 184)] },
    App { nome: "Moviola", nota: FUORI, n: [190_000, 2_100_000, MANCA, 4, 0], chiede: [24, 92, 0, 48, 12, 0, 0], quote: [4, 60, 2_600_000, 524_288], uso: &[(SUO, 205_000, 96), (GRAFICA, 24_000, 24), (SCRIVANIA, 2_000, 60), (FILE, 12_000, 92), (SUONO, 5_000, 48), (KERNEL, 6_000, 176), (MK_MEM, 1_400, 30), (MK_GPU, 8_000, 24), (MK_DISCO, 7_000, 88)] },
    App { nome: "Steam", nota: "guscio Linux", n: [12_000, 880_000, MANCA, 22, 0], chiede: [MANCA; 7], quote: NO, uso: &[(SUO, 52_000, 1900), (GUSCIO, 33_000, 1900), (GRAFICA, 7_000, 12), (FILE, 1_200, 3), (RETE, 3_000, 41), (MK_GPU, 500, 12), (MK_RETE, 600, 41)] },
    App { nome: "Musica", nota: FUORI, n: [0, 46_000, MANCA, 2, 0], chiede: [2, 8, 0, 100, 10, 0, 0], quote: [2, 0, 65_536, 0], uso: &[(SUO, 1_100, 110), (GRAFICA, 900, 2), (SCRIVANIA, 300, 60), (FILE, 1_200, 8), (SUONO, 7_000, 100), (KERNEL, 400, 120), (MK_DISCO, 300, 4)] },
    App { nome: "Posta", nota: FUORI, n: [0, 62_000, MANCA, 1, 0], chiede: [1, 1, 2, 0, 4, 0, 0], quote: [1, 0, 98_304, 0], uso: &[(SUO, 2_000, 8), (GRAFICA, 700, 1), (FILE, 200, 1), (RETE, 900, 2), (KERNEL, 150, 8)] },
    App { nome: "Carta", nota: FUORI, n: [0, 88_000, MANCA, 1, 0], chiede: [1, 1, 0, 0, 4, 0, 0], quote: [1, 0, 98_304, 0], uso: &[(SUO, 1_900, 6), (GRAFICA, 800, 1), (FILE, 60, 1), (KERNEL, 120, 6)] },
    App { nome: "File", nota: "dentro il sistema", n: [0, MANCA, MANCA, MANCA, 0], chiede: [MANCA; 7], quote: NO, uso: &[(SUO, 1_100, 60), (GRAFICA, 1_400, 1), (FILE, 100, 1)] },
    App { nome: "Orologio", nota: FUORI, n: [0, 4_000, MANCA, 1, 2], chiede: [1, 0, 0, 0, 4, 0, 0], quote: [1, 0, 16_384, 0], uso: &[(SUO, 300, 5), (GRAFICA, 300, 1), (KERNEL, 90, 5)] },
    App { nome: "Monitor attività", nota: FUORI, n: [0, 3_200, MANCA, 1, 0], chiede: [1, 2, 0, 0, 4, 1, 0], quote: [1, 0, 16_384, 0], uso: &[(SUO, 700, 8), (GRAFICA, 900, 1), (KERNEL, 110, 8)] },
];
/// Quel che il sistema fa per sé.
const SUOI: &[(usize, u64, u64)] = &[(GRAFICA, 22_000, 60), (SCRIVANIA, 41_000, 60), (FILE, 400, 2), (RETE, 9_000, 1200), (SUONO, 900, 20), (MESSAGGI, 300, 2), (USB, 500, 4), (KERNEL, 5_000, 1000), (MK_CPU, 9_000, 1000), (MK_MEM, 700, 1), (MK_GPU, 6_000, 60), (MK_RETE, 22_000, 2700), (MK_AUDIO, 6_000, 1000)];

/// La lettura al secondo `s`: i contatori sono la somma delle onde fin lì.
pub fn lettura(s: u64) -> String {
    let da = 8_040_000_000u64; // acceso da 2 ore e 14 minuti
    let c = |v: u64, f: u64| -> u64 { if v == MANCA { v } else { v * 600 + (0..=s).map(|i| onda(v, i, f)).sum::<u64>() } };
    let conto = |u: &[(usize, u64, u64)], f: u64| {
        let mut n = [0; 2 * LUOGHI];
        for &(l, us, volte) in u {
            (n[l], n[LUOGHI + l]) = (c(us, f), c(volte, f));
        }
        n
    };
    let mut o = String::new();
    let suo = conto(SUOI, 6);
    let mut tutti = suo;
    let mut grafica = c(24_000, 6);
    for (i, a) in APP.iter().enumerate() {
        let f = 5 + i as u64 * 3;
        let uso = conto(a.uso, f);
        tutti.iter_mut().zip(uso).for_each(|(t, u)| *t += u);
        grafica += c(a.n[0], f);
        let mut n = vec![uso[..LUOGHI].iter().sum(), c(a.n[0], f)];
        n.extend(&a.n[1..]);
        n.push(i as u64 + 1);
        n.extend(a.chiede.map(|v| c(v, f)));
        n.extend(a.quote);
        let sigla = format!("w{}", i + 1);
        riga(&mut o, "app", &sigla, a.nome, a.nota, &n);
        riga(&mut o, "uso", &sigla, "", "", &uso);
    }
    riga(&mut o, "uso", SISTEMA, "", "", &suo);
    for (l, &(tipo, sigla)) in LUOGO.iter().enumerate() {
        let (us, volte) = (tutti[l], tutti[LUOGHI + l]);
        match tipo {
            Tipo::Srv => riga(&mut o, "srv", sigla, "", "", &[us, volte, !matches!(sigla, "vpn" | "nas") as u64]),
            Tipo::Kern => riga(&mut o, "kern", sigla, "", "", &[us, volte]),
            Tipo::Mk => {
                let kb = [MANCA, 9_000, MANCA, 7_100, 2_480, MANCA, MANCA][l - MK_CPU];
                riga(&mut o, "mk", sigla, "", "", &[us, volte, if l == MK_CPU { 0 } else { MANCA }, (l != MK_DRIVER) as u64, c(kb, 6)]);
            }
            _ => {}
        }
    }
    let lavoro: u64 = tutti[..LUOGHI].iter().sum();
    for (i, parte) in [30, 15, 9, 27, 5, 4, 3, 7].into_iter().enumerate() {
        riga(&mut o, "core", &i.to_string(), "", "", &[lavoro * parte / 100, if i == 0 { 0 } else if i == 7 { 2 } else { 1 }]);
    }
    riga(&mut o, "ora", "", "", "", &[da + s * 1_000_000]);
    riga(&mut o, "cpu", "0", "Intel Core i7-1165G7", "x86-64-v3 · AVX2 · cache 12 MB", &[2800, 52, 2100]);
    riga(&mut o, "ram", "", "", "", &[16_280_000, 9_300_000 - s % 7 * 9_000, 610_000, 1_350_000, 4_520_000, 1_460_000, 500_000, 0, 0, 40 + s / 9]);
    riga(&mut o, "gpu", "0", "Intel Iris Xe", "gen 12", &[1, 412_000, grafica, c(260, 5), 2_097_152, MANCA]);
    riga(&mut o, "disco", "0", "Samsung 980 512 GB", "NVMe", &[301_000_000, 500_000_000, c(5_200, 11), c(1_900, 7)]);
    riga(&mut o, "rete", "0", "Intel Wi-Fi 6", "192.168.1.24", &[1, c(2_300, 9), c(180, 4)]);
    riga(&mut o, "audio", "0", "Realtek ALC256", "", &[]);
    o
}
