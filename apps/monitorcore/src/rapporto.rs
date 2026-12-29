//! Le stesse misure come testo: per il Terminale (`monitor`), il file esportato e le prove in emulatore.
use super::foto::*;
use super::SERIE;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

fn c(v: Option<u64>, f: impl Fn(u64) -> String) -> String {
    v.map_or("-".into(), f)
}

/// Colonne allineate: la prima a sinistra, le altre a destra.
fn tabella(o: &mut String, righe: &[Vec<String>]) {
    let n = righe.iter().map(|r| r.len()).max().unwrap_or(0);
    let largo: Vec<usize> = (0..n).map(|i| righe.iter().filter_map(|r| r.get(i)).map(|t| t.chars().count()).max().unwrap_or(0)).collect();
    for r in righe {
        for (i, t) in r.iter().enumerate() {
            let vuoto = largo[i] - t.chars().count();
            if i == 0 {
                o.push_str(t);
                o.extend(core::iter::repeat_n(' ', vuoto));
            } else {
                o.extend(core::iter::repeat_n(' ', vuoto + 2));
                o.push_str(t);
            }
        }
        while o.ends_with(' ') {
            o.pop();
        }
        o.push('\n');
    }
}

/// Le righe di testa: processore, memoria, grafica, dischi, rete.
pub fn testa(p: &Passo) -> String {
    let f = p.ora;
    let mut o = String::new();
    let cpu = f.di(Tipo::Cpu).next();
    let mut r = Vec::new();
    r.push(["Acceso da".into(), acceso(f.ora)].into());
    r.push(["Processore".into(), c(p.cpu(), per), format!("{} core, {}", p.quanti_core(), p.risvegli()), cpu.map_or(String::new(), |c| c.nome.clone())].into());
    r.push(["Memoria".into(), c(p.memoria(), per), format!("{} liberi", c(f.ram(RAM_LIBERA), kb)), PRESSIONE[p.pressione() as usize].into()].into());
    r.push(["Grafica".into(), c(p.gpu(), per), String::new(), f.di(Tipo::Gpu).next().map_or("disegna il processore".into(), |g| g.nome.clone())].into());
    for (t, n) in [(Tipo::Disco, "Dischi"), (Tipo::Rete, "Rete")] {
        r.push([n.into(), c(p.flusso(t), |v| format!("{}/s", kb(v)))].into());
    }
    tabella(&mut o, &r);
    o
}

/// App e programmi, il più pesante in cima.
pub fn app(p: &Passo) -> String {
    let mut v: Vec<&Voce> = p.ora.di(Tipo::App).collect();
    v.sort_by_key(|a| core::cmp::Reverse((p.di(a, US), a.o0(APP_KB))));
    let mut r: Vec<Vec<String>> = [["APP", "FINESTRA", "CPU", "TEMPO", "GPU", "MEMORIA", "RICHIESTE/S", "TIPO"].map(String::from).into()].into();
    for a in v {
        let q: Option<u64> = (0..RICHIESTE.len()).map(|i| p.al_secondo(a, APP_R + i)).sum();
        r.push([a.nome.clone(), c(a.n(APP_FIN).filter(|&f| f > 0), |f| format!("{f}")), p.parte(a), c(a.n(US), durata), c(p.di_un_core(a, APP_GPU), per), c(a.n(APP_KB), kb), c(q, mila), a.nota.clone()].into());
    }
    let mut o = String::new();
    tabella(&mut o, &r);
    o
}

/// Servizi, kernel e microkernel: tempo in tutto, parte di un core adesso, volte al secondo, costo di una volta.
pub fn parti(p: &Passo) -> String {
    let mut o = String::new();
    for (t, titolo) in [(Tipo::Srv, "SERVIZIO"), (Tipo::Kern, "KERNEL"), (Tipo::Mk, "MICROKERNEL")] {
        let mut v: Vec<&Voce> = p.ora.di(t).collect();
        v.sort_by_key(|a| core::cmp::Reverse(p.di(a, US)));
        let mut r: Vec<Vec<String>> = [[titolo, "CORE", "TEMPO", "VOLTE/S", "PER VOLTA", "RIAVVII"].map(String::from).into()].into();
        for a in v {
            let volta = p.di(a, US).zip(p.di(a, VOLTE)).and_then(|(us, n)| volta(us, n)).unwrap_or("-".into());
            let riavvii = if t == Tipo::Mk { c(a.n(MK_RIAVVII), |n| format!("{n}")) } else { String::new() };
            r.push([a.sigla.clone(), c(p.di_un_core(a, US), per), c(a.n(US), durata), c(p.al_secondo(a, VOLTE), mila), volta, riavvii].into());
        }
        tabella(&mut o, &r);
        o.push('\n');
    }
    o.pop();
    o
}

/// Chi per dove, in µs di processore al secondo: una riga a testa, una colonna per ogni luogo da cui è passato qualcuno.
pub fn dove(p: &Passo) -> String {
    let chi: Vec<(&str, &Voce)> = p.ora.di(Tipo::Uso).map(|u| (p.ora.una(Tipo::App, &u.sigla).map_or(u.sigla.as_str(), |a| a.nome.as_str()), u)).collect();
    let us = |u: &Voce, l: usize| p.al_secondo(u, l).unwrap_or(0);
    let luoghi: Vec<usize> = (0..LUOGHI).filter(|&l| chi.iter().any(|(_, u)| us(u, l) > 0)).collect();
    let nome = |l: usize| match LUOGO[l] {
        (Tipo::App, _) => "SUO".into(),
        (Tipo::Mk, s) => format!("MK-{}", s.to_uppercase()),
        (_, s) => s.to_uppercase(),
    };
    let mut r: Vec<Vec<String>> = [["µS AL SECONDO".into(), "TUTTO".into()].into_iter().chain(luoghi.iter().map(|&l| nome(l))).collect()].into();
    let mut righe: Vec<(u64, Vec<String>)> = chi.iter().map(|(n, u)| {
        let tutto = (0..LUOGHI).map(|l| us(u, l)).sum();
        (tutto, [String::from(*n), mila(tutto)].into_iter().chain(luoghi.iter().map(|&l| match us(u, l) {
            0 => "-".into(),
            v => mila(v),
        })).collect())
    }).collect();
    righe.sort_by_key(|x| core::cmp::Reverse(x.0));
    r.extend(righe.into_iter().map(|x| x.1));
    let mut o = String::new();
    tabella(&mut o, &r);
    // La prova del nove: quel che è sui conti è quel che i core hanno lavorato.
    let core: u64 = p.ora.di(Tipo::Core).filter_map(|c| p.al_secondo(c, US)).sum();
    let conti: u64 = chi.iter().flat_map(|(_, u)| (0..LUOGHI).map(|l| us(u, l))).sum();
    o.push_str(&format!("\nSui conti {} µs, i core ne hanno lavorati {}.\n", mila(conti), mila(core)));
    o
}

/// Le richieste al sistema, una colonna per tipo.
pub fn richieste(p: &Passo) -> String {
    let mut r: Vec<Vec<String>> = [["RICHIESTE/S"].into_iter().chain(RICHIESTE).map(|t| t.to_uppercase()).collect::<Vec<_>>()].into();
    for a in p.ora.di(Tipo::App) {
        r.push([a.nome.clone()].into_iter().chain((0..RICHIESTE.len()).map(|i| c(p.al_secondo(a, APP_R + i), mila))).collect());
    }
    let mut o = String::new();
    tabella(&mut o, &r);
    o
}

/// Tutto, con la storia: il file che si esporta.
pub fn intero(p: &Passo, storia: &[Vec<u16>; 5]) -> String {
    let mut o = String::from("Monitor attività di HaikuOS\n\n");
    for t in [testa(p), app(p), dove(p), parti(p), richieste(p)] {
        o.push_str(&t);
        o.push('\n');
    }
    let n = storia.iter().map(|s| s.len()).max().unwrap_or(0);
    if n == 0 {
        o.pop();
        return o;
    }
    // Un valore al secondo; la virgola dei decimali è un punto, così lo legge anche un foglio di calcolo.
    o.push_str("STORIA (secondi fa; percento, poi KB al secondo)\nsecondi");
    SERIE.iter().for_each(|s| o.push_str(&format!("\t{s}")));
    o.push('\n');
    for i in 0..n {
        o.push_str(&format!("{}", n - 1 - i));
        for (k, s) in storia.iter().enumerate() {
            let v = (i + s.len()).checked_sub(n).and_then(|j| s.get(j)).filter(|&&v| v != u16::MAX);
            o.push_str(&match v {
                Some(&v) if k < 3 => format!("\t{}.{}", v / 10, v % 10),
                Some(v) => format!("\t{v}"),
                None => "\t-".into(),
            });
        }
        o.push('\n');
    }
    o
}
