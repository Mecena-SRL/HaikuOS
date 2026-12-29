//! La macchina finta delle anteprime (`desk/examples/common/misure.rs`), dove i conti tornano come nel kernel.
use super::*;
use crate::draw::manca;
use alloc::format;
use haiku_testo::draw::MAX_PAINT;
use strati::{di, pezzo, STRATI};

#[path = "../../../desk/examples/common/misure.rs"]
mod misure;

/// Il monitor dopo `n` letture, in una finestra grande `w` × `h`.
fn monitor(n: u64, w: i32, h: i32) -> Monitor {
    let mut c = Monitor::new();
    (c.m.w, c.m.h) = (w, h);
    for s in 0..n {
        assert!(c.leggi(&misure::lettura(s)));
    }
    c
}

/// Un clic al centro di quello che fa `h`.
fn premi(c: &mut Monitor, h: &Hit) {
    c.paint(&mut Vec::new());
    let r = c.hits.iter().rev().find(|x| x.1 == *h).unwrap_or_else(|| panic!("non c'è {h:?}")).0;
    let (x, y) = (r[0] + r[2] / 2, r[1] + r[3] / 2);
    assert_eq!(c.key(K_CLICK | (x as u32) << 12 | y as u32), Some(false));
}

fn sigla(c: &Monitor, nome: &str) -> String {
    c.foto.di(Tipo::App).find(|a| a.nome == nome).unwrap().sigla.clone()
}

#[test]
fn una_riga_va_e_torna() {
    let mut t = String::new();
    riga(&mut t, "app", "w1", "Carta \t mia", "guscio\nnativo", &[12, MANCA, 7]);
    riga(&mut t, "boh", "", "", "", &[1]);
    riga(&mut t, "ora", "", "", "", &[99]);
    let f = Foto::leggi(&t);
    let a = f.una(Tipo::App, "w1").unwrap();
    assert_eq!((f.ora, f.voci.len(), a.nome.as_str(), a.nota.as_str()), (99, 1, "Carta   mia", "guscio nativo"));
    assert_eq!((a.n(0), a.n(1), a.n(2), a.n(3)), (Some(12), None, Some(7), None));
    // Un titolo lunghissimo si taglia fra una lettera e l'altra.
    t.clear();
    riga(&mut t, "app", "w1", &"è".repeat(300), "", &[]);
    assert_eq!(Foto::leggi(&t).voci[0].nome, "è".repeat(80));
}

#[test]
fn numeri_a_parole() {
    assert_eq!([kb(0), kb(1023), kb(1536), kb(46_000), kb(16_280_000)], ["0 KB", "1023 KB", "1,5 MB", "45 MB", "16 GB"]);
    assert_eq!([per(0), per(4), per(340), per(1000)], ["0%", "0,4%", "34%", "100%"]);
    assert_eq!([mila(7), mila(14_924), mila(1_000_000)], ["7", "14.924", "1.000.000"]);
    assert_eq!([durata(340), durata(3_200), durata(12_000_000), durata(240_000_000)], ["340 µs", "3,2 ms", "12 s", "4 min"]);
    assert_eq!([acceso(1_000_000), acceso(8_040_000_000), acceso(90_000_000_000)], ["1 secondo", "2 ore e 14 minuti", "1 giorno e 1 ora"]);
}

/// Ogni µs è di qualcuno e in un luogo: chi per dove, i luoghi e i core danno lo stesso totale.
#[test]
fn i_conti_tornano() {
    let c = monitor(5, 1180, 740);
    let p = c.passo();
    let chi: u64 = c.foto.di(Tipo::Uso).map(|u| (0..LUOGHI).filter_map(|l| p.di(u, l)).sum::<u64>()).sum();
    let core: u64 = c.foto.di(Tipo::Core).filter_map(|k| p.di(k, US)).sum();
    let strati: u64 = STRATI[..4].iter().map(|&s| c.strato(s)).sum();
    assert_eq!(chi, strati);
    assert!(chi.abs_diff(core) < 8, "{chi} {core}"); // gli arrotondamenti dei core finti
    // Le app fanno il loro totale coi loro luoghi.
    for a in c.foto.di(Tipo::App) {
        assert_eq!(p.di(a, US), Some(c.passa_da(&a.sigla).iter().map(|x| x.1).sum()), "{}", a.nome);
    }
}

#[test]
fn differenze_fra_due_letture() {
    let (mut a, mut b) = (String::new(), String::new());
    for (t, ora, us, sonni) in [(&mut a, 10_000_000, 100, 50), (&mut b, 12_000_000, 500_100, 2_050)] {
        riga(t, "ora", "", "", "", &[ora]);
        riga(t, "core", "0", "", "", &[us, 0, sonni, 0]);
        riga(t, "core", "1", "", "", &[0, 1, 40, sonni / 50]);
        riga(t, "app", "w1", "Uno", "", &[us]);
    }
    riga(&mut b, "app", "w2", "Nuova", "", &[1_000]);
    let mut c = Monitor::new();
    assert!(c.leggi(&a) && c.leggi(&b));
    let p = c.passo();
    // Mezzo secondo in due, su due core: un quarto di un core, un ottavo del computer.
    assert_eq!((p.us(), p.cpu()), (2_000_000, Some(125)));
    assert_eq!(p.risvegli(), "1.000 risvegli al secondo, 2% dal sonno profondo");
    let una = |s| c.foto.una(Tipo::App, s).unwrap();
    assert_eq!((p.di_un_core(una("w1"), US), p.di_tutto(una("w1"))), (Some(250), Some(125)));
    // Chi è appena arrivato conta da zero, e il poco non diventa niente.
    assert_eq!((p.di(una("w2"), US), p.parte(una("w2"))), (Some(1_000), "<0,1%".into()));
    // Una lettura già vista o in pausa non cambia niente.
    assert!(!c.leggi(&b));
    c.pausa = true;
    assert!(!c.leggi(&misure::lettura(0)));
}

#[test]
fn pressione_della_memoria() {
    let p = |libera: u64, richiami: u64| {
        let (mut a, mut b) = (String::new(), String::new());
        for (t, ora, r) in [(&mut a, 1_000_000, 0), (&mut b, 2_000_000, richiami)] {
            riga(t, "ora", "", "", "", &[ora]);
            riga(t, "ram", "", "", "", &[1000, libera, 0, 0, 0, 0, 0, 0, 0, r]);
        }
        Passo { ora: &Foto::leggi(&b), prima: &Foto::leggi(&a) }.pressione()
    };
    assert_eq!([p(500, 0), p(200, 0), p(500, 50), p(60, 0), p(500, 300), p(20, 300)], [0, 1, 1, 2, 2, 3]);
}

/// Scelta un'app si accende solo quello che usa: è il senso della mappa.
#[test]
fn la_mappa_accende_solo_quel_che_si_usa() {
    let mut c = monitor(5, 1180, 740);
    c.vai(Vista::Mappa);
    let usa = |c: &Monitor, nome: &str, s: Strato, k: &str| c.usa(c.foto.una(Tipo::App, &sigla(c, nome)).unwrap(), pezzo(s, k).unwrap());
    // L'orologio disegna, ma non tocca rete, dischi e suono; Musica sì, il suono.
    for (nome, s, k, si) in [
        ("Orologio", Strato::Servizi, "grafica", true),
        ("Orologio", Strato::Servizi, "rete", false),
        ("Orologio", Strato::Hardware, "disco", false),
        ("Orologio", Strato::Micro, "cpu", true),
        ("Musica", Strato::Servizi, "suono", true),
        ("Musica", Strato::Hardware, "gpu", false),
        ("Browser", Strato::Micro, "rete", true),
        ("Steam", Strato::Servizi, "programmi", true),
        ("Browser", Strato::Servizi, "programmi", false),
    ] {
        assert_eq!(usa(&c, nome, s, k).0 > 0, si, "{nome} {k}");
    }
    assert_eq!(usa(&c, "Orologio", Strato::Servizi, "rete").1, "non lo usa");
    // Un clic sceglie, il secondo torna al computer intero.
    let s = Hit::Sel(Sel::App(sigla(&c, "Musica")));
    premi(&mut c, &s);
    assert_eq!(c.sel, Sel::App(sigla(&c, "Musica")));
    let da = c.passa_da(&sigla(&c, "Musica"));
    assert_eq!((da[0].0.as_str(), da.is_sorted_by_key(|x| core::cmp::Reverse(x.1))), ("Suono", true));
    premi(&mut c, &s);
    assert_eq!(c.sel, Sel::Tutto);
    // Dal pezzo a chi lo usa, il più pesante in cima.
    premi(&mut c, &Hit::Sel(Sel::Pezzo(Strato::Servizi, "rete")));
    let chi: Vec<String> = c.chi_usa(pezzo(Strato::Servizi, "rete").unwrap()).into_iter().map(|x| x.2).collect();
    assert_eq!(chi, ["Browser", "Il sistema", "Steam", "Posta"]);
}

#[test]
fn ogni_luogo_ha_il_suo_pezzo() {
    for l in 0..LUOGHI {
        match strati::del_luogo(l) {
            Some(z) => assert_eq!(strati::luogo_di(z), Some(l)),
            None => assert!(matches!(l, luogo::SUO | luogo::KERNEL)),
        }
    }
    // Nessun servizio o microkernel della mappa resta senza conto.
    assert!([Strato::Servizi, Strato::Micro].into_iter().flat_map(di).all(|z| strati::luogo_di(z).is_some()));
}

#[test]
fn fermare_si_chiede_due_volte() {
    let mut c = monitor(3, 1180, 740);
    let s = sigla(&c, "Steam");
    let fin = c.foto.una(Tipo::App, &s).unwrap().o0(APP_FIN) as u32;
    c.sel = Sel::App(s);
    premi(&mut c, &Hit::Chiudi(fin));
    assert_eq!(core::mem::take(&mut c.fai), [Fai::Chiudi(fin)]);
    premi(&mut c, &Hit::Ferma(fin));
    assert!(c.fai.is_empty(), "prima si chiede");
    c.key(27);
    assert!(c.fai.is_empty() && c.chiede.is_none());
    premi(&mut c, &Hit::Ferma(fin));
    premi(&mut c, &Hit::Conferma(true));
    assert_eq!(core::mem::take(&mut c.fai), [Fai::Ferma(fin)]);
    // Quel che è del sistema non si chiude, e non c'è nemmeno il pulsante.
    let mut t = misure::lettura(9);
    riga(&mut t, "app", "w50", "Schermata di blocco", "dentro il sistema", &[0, 0, MANCA, MANCA, MANCA, AL_SISTEMA, 50]);
    c.leggi(&t);
    c.sel = Sel::App("w50".into());
    c.paint(&mut Vec::new());
    assert!(!c.hits.iter().any(|h| matches!(h.1, Hit::Chiudi(_) | Hit::Ferma(_))));
    assert_eq!(c.key(K_DEL), None);
    // Se l'app scelta si chiude, si torna al computer.
    c.leggi(&misure::lettura(10));
    assert_eq!(c.sel, Sel::Tutto);
}

/// Ogni pagina in ogni forma: comandi leggibili dall'inizio alla fine, dentro il foglio dell'app isolata.
#[test]
fn ogni_pagina_in_ogni_forma() {
    let mut c = monitor(130, 1180, 740);
    // Trenta finestre, più di quante ne stiano aperte insieme.
    let mut t = misure::lettura(130);
    for i in 0..21 {
        riga(&mut t, "app", &format!("x{i}"), &format!("Finestra numero {i} con un titolo lungo"), "guscio nativo", &[5_000 + i, 0, 4_000, MANCA, 1, 0, 90 + i, 1, 2, 3, 4, 5, 6, 7]);
    }
    c.leggi(&t);
    let mut massimo = (0, String::new());
    for (w, h, fs) in [(1180, 740, 14), (1920, 1040, 14), (700, 500, 14), (360, 700, 16), (480, 240, 13), (240, 300, 13)] {
        (c.m.w, c.m.h, c.m.fs, c.m.lh) = (w, h, fs, fs * 3 / 2);
        for (v, ..) in VISTE {
            for sel in [Sel::Tutto, Sel::App(sigla(&c, "Browser")), Sel::Pezzo(Strato::Servizi, "grafica"), Sel::Pezzo(Strato::Hardware, "cpu"), Sel::Strato(Strato::Kernel)] {
                (c.sel, c.avanzata) = (sel.clone(), true);
                c.vai(v);
                let mut o = Vec::new();
                c.paint(&mut o);
                assert!(!o.is_empty());
                if o.len() > massimo.0 {
                    massimo = (o.len(), format!("{v:?} {sel:?} {w}x{h}"));
                }
            }
        }
    }
    assert!(massimo.0 < MAX_PAINT - 512, "{massimo:?}");
}

/// Se la pagina di adesso scrive `t`.
fn scrive(c: &mut Monitor, t: &str) -> bool {
    let mut o = Vec::new();
    c.paint(&mut o);
    o.windows(t.len()).any(|w| w == t.as_bytes())
}

#[test]
fn le_risorse_dicono_ogni_pezzo() {
    let mut c = monitor(4, 1180, 740);
    for (k, t) in [(2, "Lavori/s"), (3, "Letti finora"), (4, "collegata")] {
        c.vai(Vista::Risorsa(k));
        let v = [Tipo::Gpu, Tipo::Disco, Tipo::Rete][k as usize - 2];
        let nomi: Vec<String> = c.foto.di(v).map(|v| v.nome.clone()).collect();
        assert!(!nomi.is_empty() && nomi.iter().all(|n| scrive(&mut c, n)) && scrive(&mut c, t), "{v:?}");
    }
    // Un disco di cui non si sa il libero dice quant'è grande, un'app ferma perché è ferma.
    let mut t = String::new();
    riga(&mut t, "ora", "", "", "", &[c.foto.ora + 1_000_000]);
    riga(&mut t, "disco", "d", "Chiavetta", "", &[MANCA, 4096, 0, 0]);
    riga(&mut t, "app", "w9", "Foto", "guscio nativo", &[0, 0, MANCA, MANCA, MANCA, AL_FERMA, 9]);
    assert!(c.leggi(&t));
    c.vai(Vista::Risorsa(3));
    c.sel = Sel::App("w9".into());
    assert!(scrive(&mut c, "Chiavetta · 4 MB") && scrive(&mut c, "forse aspetta un permesso"));
}

#[test]
fn il_rapporto_si_legge() {
    let mut c = monitor(4, 1180, 740);
    assert_eq!(c.key(K_MENU | V_ESPORTA as u32), Some(false));
    let Some(Fai::Salva(nome, t)) = c.fai.pop() else { panic!() };
    assert_eq!(nome, "Monitor attività.txt");
    for s in ["Acceso da", "Intel Core i7-1165G7", "Moviola", "MK-DISCO", "SERVIZIO", "MICROKERNEL", "RICHIESTE/S", "Sui conti", "secondi\tProcessore\tMemoria"] {
        assert!(t.contains(s), "manca {s}\n{t}");
    }
    // Chi non è misurato resta un trattino.
    assert!(t.lines().any(|l| l.starts_with("File ") && l.contains(" - ")), "{t}");
}

#[test]
fn le_frecce_passano_le_righe() {
    let mut c = monitor(3, 1180, 740);
    c.vai(Vista::App);
    c.key(K_DOWN);
    let prima = c.sel.clone();
    assert_eq!(prima, Sel::App(sigla(&c, "Browser")));
    c.key(K_DOWN);
    c.key(K_UP);
    assert_eq!(c.sel, prima);
    // Un altro ordine: dalla memoria.
    c.paint(&mut Vec::new());
    premi(&mut c, &Hit::Ordina(2));
    assert_eq!(c.app()[0].nome, "Moviola");
    assert_eq!(manca(None, kb), "–");
}
