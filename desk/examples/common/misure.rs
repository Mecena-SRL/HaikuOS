//! Una macchina di prova per il Monitor attività (docs/monitor.md): numeri inventati per le anteprime, nel formato vero
//! (`haiku_monitor::foto`). Nel sistema vero li scrive il kernel.
use haiku_monitor::foto::{riga, MANCA};

/// Quante volte al secondo, un po' mosso: `s` secondi dall'inizio, `f` il passo dell'onda.
fn onda(v: u64, s: u64, f: u64) -> u64 {
    let x = (s * f % 41) as i64 - 20;
    (v as i64 + v as i64 * (20 - x.abs() * 2) / 60).max(0) as u64
}

/// La lettura al secondo `s`: i contatori sono la somma delle onde fin lì.
pub fn lettura(s: u64) -> String {
    let da = 8_040_000_000u64; // acceso da 2 ore e 14 minuti
    let c = |v: u64, f: u64| -> u64 { v * 600 + (0..=s).map(|i| onda(v, i, f)).sum::<u64>() };
    let mut o = String::new();
    riga(&mut o, "ora", "", "", "", &[da + s * 1_000_000]);
    riga(&mut o, "cpu", "0", "Intel Core i7-1165G7", "x86-64-v3 · AVX2 · cache 12 MB", &[2800, 52, 2100]);
    for (i, v) in [340_000, 190_000, 120_000, 520_000, 60_000, 45_000, 20_000, 160_000].into_iter().enumerate() {
        riga(&mut o, "core", &i.to_string(), "", "", &[c(v, 3 + i as u64), if i == 0 { 0 } else if i == 7 { 2 } else { 1 }]);
    }
    let app_kb = 4_520_000;
    riga(&mut o, "ram", "", "", "", &[16_280_000, 9_300_000 - s % 7 * 9_000, 610_000, 1_350_000, app_kb, 1_460_000, 500_000, 0, 0, 40 + s / 9]);
    riga(&mut o, "gpu", "0", "Intel Iris Xe", "gen 12", &[1, 412_000, c(310_000, 5), c(260, 5), 2_097_152, 640_000]);
    riga(&mut o, "disco", "0", "Samsung 980 512 GB", "NVMe", &[301_000_000, 500_000_000, c(5_200, 11), c(1_900, 7)]);
    riga(&mut o, "rete", "0", "Intel Wi-Fi 6", "192.168.1.24", &[1, c(2_300, 9), c(180, 4)]);
    riga(&mut o, "audio", "0", "Realtek ALC256", "", &[]);
    for (sigla, us, n, stato, kb) in [("cpu", 9_000, 1000, 1, 0), ("mem", 2_600, 12, 1, 9_000), ("gpu", 21_000, 260, 1, 48_000), ("disco", 14_000, 420, 1, 7_100), ("rete", 82_000, 2_900, 1, 2_480), ("audio", 6_000, 100, 1, 384), ("driver", 0, 0, 0, 0)] {
        riga(&mut o, "mk", sigla, "", "", &[c(us, 6), c(n, 6), 0, stato, c(kb, 6)]);
    }
    for (sigla, us, n, stato) in [
        ("programmi", 88_000, 1_900, 1),
        ("ia", 0, 0, 1),
        ("scrivania", 74_000, 60, 1),
        ("file", 23_000, 310, 1),
        ("rete", 31_000, 2_100, 1),
        ("suono", 9_000, 100, 1),
        ("memoria", 4_000, 30, 1),
        ("core", 8_000, 1000, 1),
        ("messaggi", 300, 2, 1),
        ("vpn", 0, 0, 0),
        ("nas", 0, 0, 0),
        ("aggiorna", 0, 0, 1),
        ("usb", 500, 4, 1),
    ] {
        riga(&mut o, "srv", sigla, "", "", &[c(us, 8), c(n, 8), stato]);
    }
    let app: [(&str, &str, u64, u64, u64, u64, u64, u64, [u64; 7]); 9] = [
        ("Browser", "guscio nativo", 418_000, 38_000, 1_240_000, 96_000, 4, 1, [58, 6, 184, 0, 20, 3, 0]),
        ("Moviola", "guscio nativo", 262_000, 24_000, 2_100_000, 410_000, 4, 0, [24, 92, 0, 48, 12, 0, 0]),
        ("Steam", "guscio Linux", 96_000, 7_000, 880_000, 120_000, 22, 0, [12, 3, 41, 0, 60, 0, 9]),
        ("Musica", "guscio nativo", 11_000, 900, 46_000, 0, 2, 0, [2, 8, 0, 100, 10, 0, 0]),
        ("Posta", "guscio nativo", 4_000, 700, 62_000, 0, 1, 0, [1, 1, 2, 0, 4, 0, 0]),
        ("Carta", "guscio nativo", 3_000, 800, 88_000, 0, 1, 0, [1, 1, 0, 0, 4, 0, 0]),
        ("File", "dentro il sistema", 2_600, 1_400, MANCA, 0, 1, 0, [MANCA; 7]),
        ("Orologio", "guscio nativo", 900, 300, 4_000, 0, 1, 2, [1, 0, 0, 0, 4, 0, 0]),
        ("Monitor attività", "guscio nativo", 1_800, 900, 3_200, 0, 1, 0, [1, 2, 0, 0, 4, 1, 0]),
    ];
    for (i, (nome, nota, us, dis, kb, vram, fili, stato, r)) in app.into_iter().enumerate() {
        let f = 5 + i as u64 * 3;
        let mut n = vec![c(us, f), c(dis, f), kb, vram, fili, stato, i as u64 + 1];
        n.extend(r.map(|v| if v == MANCA { MANCA } else { c(v, f) }));
        riga(&mut o, "app", &format!("w{}", i + 1), nome, nota, &n);
    }
    o
}
