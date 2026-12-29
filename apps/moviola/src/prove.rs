//! La mano e i tasti, su un film di cui mancano i filmati: il programma deve reggere anche così.
use crate::{
    banco::*,
    consegna::Esito,
    esporta::{Consegna, Esce},
    mano::Modi,
    pellicola::Passo,
    Moviola, Uscita,
};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use haiku_moviola::{
    diario::Carta,
    film::{Id, Pezzo, Ripresa},
    taglio::Lato,
    tempo::{Tempo, SECONDO},
};

const S: Tempo = SECONDO;

/// Una carta che resta anche quando il programma si chiude.
#[derive(Clone, Default)]
struct Foglio(Rc<RefCell<Vec<u8>>>);
impl Carta for Foglio {
    fn lunga(&mut self) -> u64 {
        self.0.borrow_mut().lunga()
    }
    fn leggi(&mut self, da: u64, n: usize) -> Vec<u8> {
        self.0.borrow_mut().leggi(da, n)
    }
    fn aggiungi(&mut self, b: &[u8]) -> bool {
        self.0.borrow_mut().aggiungi(b)
    }
    fn taglia(&mut self, n: u64) -> bool {
        self.0.borrow_mut().taglia(n)
    }
}

/// Tre riprese in fila, di 4, 6 e 5 secondi, su 1410 per 870 punti.
fn film() -> (Moviola, Vec<Id>, [Foglio; 2]) {
    let carte = [Foglio::default(), Foglio::default()];
    let mut m = Moviola::nuova(vec![Box::new(carte[0].clone()), Box::new(carte[1].clone())], 0);
    m.misura(1410, 870, 256);
    let mut v = vec![];
    for (i, lunga) in [4, 6, 5].into_iter().enumerate() {
        let r = m.film.metti(Ripresa { nome: format!("Ripresa {}", i + 1), lunga: 60 * S, larga: 1920, alta: 1080, canali: 2, hz: 48000, ..Default::default() });
        let pezzi = m.pezzi_di(r, Some((10 * S, (10 + lunga) * S)));
        let (serie, t) = (m.serie(), m.film.lunga(m.serie()));
        v.push(m.film.inserisci(serie, pezzi, t, m.modo_taglio())[0]);
    }
    m.segna("Prova");
    m.tasto("Ctrl+Alt+2");
    m.tutto_in_vista();
    disegna(&mut m);
    (m, v, carte)
}
fn disegna(m: &mut Moviola) {
    m.giro(0.0, 0, &|| false);
    m.disegna();
}
fn dove(m: &Moviola, c: Cosa) -> (i32, i32) {
    let r = m.zone.iter().rev().find(|z| z.2 == c).unwrap_or_else(|| panic!("non c'è {c:?}")).1;
    (r.cx(), r.cy())
}
fn clic(m: &mut Moviola, (x, y): (i32, i32)) {
    m.giu(x, y, 1, false, Modi::default());
    m.su();
    disegna(m);
}
/// Prende in un punto e lascia più in là, in tre passi.
fn porta(m: &mut Moviola, (x, y): (i32, i32), (dx, dy): (i32, i32), modi: Modi) {
    m.giu(x, y, 1, false, modi);
    for i in 1..=3 {
        m.mosso(x + dx * i / 3, y + dy * i / 3, modi);
        disegna(m);
    }
    m.su();
    disegna(m);
}
/// I pezzi della traccia del film: quale ripresa, dove, quanto.
fn fila(m: &Moviola) -> Vec<(char, Tempo, Tempo)> {
    let v = m.film.fila(m.film.prima(m.serie()));
    v.iter().map(|(_, p)| (m.film.get::<Ripresa>(p.fonte).unwrap().nome.chars().last().unwrap(), p.a, p.lungo)).collect()
}
fn punti(m: &Moviola, t: Tempo) -> i32 {
    (t as f64 / S as f64 * m.v.scala) as i32
}

#[test]
fn un_clic_sceglie_e_porta_li_la_testina() {
    let (mut m, v, _) = film();
    let p = dove(&m, Cosa::Pezzo(v[1]));
    clic(&mut m, p);
    assert_eq!(m.v.scelti, [v[1]]);
    assert!((m.v.t - 7 * S).abs() < S / 5, "{}", m.v.t);
    // In fondo al film resta l'ultimo fotogramma.
    m.tasto("Fine");
    let fot = m.formato().fps.fot();
    assert_eq!((m.v.t, m.istante()), (15 * S, 15 * S - fot));
    // Dove non c'è niente si sceglie niente.
    let y = m.posto(Quale::Tempo).unwrap().b() - 10;
    clic(&mut m, (p.0, y));
    assert!(m.v.scelti.is_empty());
}

#[test]
fn tirare_un_bordo_spinge_il_resto_e_si_annulla() {
    let (mut m, v, _) = film();
    let (due, due_s) = (dove(&m, Cosa::Bordo(v[1], Lato::Coda, false)), punti(&m, 2 * S));
    porta(&mut m, due, (-due_s, 0), Modi::default());
    let f = fila(&m);
    assert!((f[1].2 - 4 * S).abs() < S / 10 && f[2].1 == 4 * S + f[1].2, "{f:?}");
    // Il suono va col suo pezzo.
    assert!(m.film.tutti::<Pezzo>().filter(|(_, p)| p.fonte == m.film.get::<Pezzo>(v[1]).unwrap().fonte).all(|(_, p)| p.lungo == f[1].2));
    m.tasto("Ctrl+Z");
    assert_eq!(fila(&m), [('1', 0, 4 * S), ('2', 4 * S, 6 * S), ('3', 10 * S, 5 * S)]);
    m.tasto("Maiusc+Ctrl+Z");
    assert_eq!(fila(&m), f);
}

#[test]
fn trascinare_un_pezzo_lo_cambia_di_posto() {
    let (mut m, v, _) = film();
    let (p, l) = (dove(&m, Cosa::Pezzo(v[0])), punti(&m, 6 * S));
    porta(&mut m, p, (l, 0), Modi::default());
    assert_eq!(fila(&m).iter().map(|x| x.0).collect::<alloc::string::String>(), "213");
    // Sopra il film va su una traccia sua.
    m.tasto("Ctrl+Z");
    disegna(&mut m);
    porta(&mut m, p, (0, -70), Modi::default());
    assert_eq!(fila(&m).len(), 2);
    assert_eq!(m.film.get::<haiku_moviola::film::Traccia>(m.film.get::<Pezzo>(v[0]).unwrap().traccia).unwrap().nome, "Sopra");
    // Esc a metà strada: come se non si fosse mosso niente.
    m.tasto("Ctrl+Z");
    disegna(&mut m);
    m.giu(p.0, p.1, 1, false, Modi::default());
    m.mosso(p.0 + 300, p.1, Modi::default());
    m.tasto("Esc");
    m.su();
    assert_eq!(fila(&m), [('1', 0, 4 * S), ('2', 4 * S, 6 * S), ('3', 10 * S, 5 * S)]);
}

#[test]
fn i_tasti_dividono_ed_eliminano() {
    let (mut m, _, _) = film();
    m.vai(7 * S);
    m.tasto("Ctrl+B");
    assert_eq!(fila(&m)[1..3], [('2', 4 * S, 3 * S), ('2', 7 * S, 3 * S)]);
    disegna(&mut m);
    let id = m.film.fila(m.film.prima(m.serie()))[1].0;
    let p = dove(&m, Cosa::Pezzo(id));
    clic(&mut m, p);
    m.tasto("⌫");
    assert_eq!(fila(&m), [('1', 0, 4 * S), ('2', 4 * S, 3 * S), ('3', 7 * S, 5 * S)]);
}

#[test]
fn una_ripresa_portata_dal_materiale_entra_nel_taglio() {
    let (mut m, v, _) = film();
    let r = m.film.get::<Pezzo>(v[2]).unwrap().fonte;
    let (a, b) = (dove(&m, Cosa::Ripresa(r)), dove(&m, Cosa::Pezzo(v[1])));
    // Verso l'inizio del secondo pezzo.
    let b = (b.0 - punti(&m, 2 * S), b.1);
    porta(&mut m, a, (b.0 - a.0, b.1 - a.1), Modi::default());
    let f = fila(&m);
    assert_eq!((f[0].0, f[1], f[2].0, f[2].1), ('1', ('3', 4 * S, 60 * S), '2', 64 * S));
}

#[test]
fn i_file_lasciati_sulla_linea_entrano_in_fila() {
    let (mut m, v, _) = film();
    let r = m.film.get::<Pezzo>(v[2]).unwrap().fonte;
    let (x, y) = dove(&m, Cosa::Pezzo(v[1]));
    m.cadono(&[r, r], x - punti(&m, 2 * S), y);
    assert_eq!(fila(&m).iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), [('1', 0), ('3', 4 * S), ('3', 64 * S), ('2', 124 * S), ('3', 130 * S)]);
    // Altrove restano solo nel materiale.
    m.cadono(&[r], 10, 10);
    assert_eq!(fila(&m).len(), 5);
}

#[test]
fn un_numero_si_scrive_e_si_trascina() {
    use crate::aspetto::Che;
    let (mut m, v, _) = film();
    let p = dove(&m, Cosa::Pezzo(v[0]));
    clic(&mut m, p);
    let n = dove(&m, Cosa::Numero(Che::Scala));
    clic(&mut m, n);
    m.tasto("Ctrl+A");
    m.scrive("150");
    m.tasto("Invio");
    assert_eq!(m.vale(Che::Scala, v[0]), Some(150.0));
    disegna(&mut m);
    porta(&mut m, n, (30, 0), Modi::default());
    assert!(m.vale(Che::Scala, v[0]).unwrap() > 150.0);
}

#[test]
fn il_film_si_ritrova_e_ricorda_i_gesti() {
    let (mut m, _, carte) = film();
    m.vai(7 * S);
    m.tasto("Ctrl+B");
    let testo = m.film.testo();
    drop(m);
    // La prima copia si è rovinata: si apre dalla seconda.
    carte[0].0.borrow_mut().truncate(20);
    let mut m = Moviola::nuova(carte.iter().map(|c| Box::new(c.clone()) as Box<dyn Carta>).collect(), 1);
    assert_eq!(m.film.testo(), testo);
    assert_eq!(fila(&m).len(), 4);
    m.tasto("Ctrl+Z");
    assert_eq!(fila(&m).len(), 3);
}

#[test]
fn il_banco_si_ritrova_come_era() {
    let (mut m, _, _) = film();
    m.tasto("Ctrl+Alt+3");
    m.vai(7 * S);
    m.tasto("I");
    m.tasto("+");
    m.tasto("N");
    let visore = |m: &Moviola| m.posto(crate::banco::Quale::Visore);
    let r = m.giunti[0].r;
    let giunto = (r.cx(), r.cy());
    porta(&mut m, giunto, (60, 40), Modi::default());
    let (come, dove) = (m.vista(), visore(&m));
    let (mut n, _, _) = film();
    n.riprendi(&come);
    assert_eq!((n.vista(), visore(&n)), (come.clone(), dove));
    assert!(visore(&n) != visore(&film().0));
    // Tagliata a metà o rovinata non fa danni.
    for k in (0..come.len()).step_by(5) {
        n.riprendi(&come[..k]);
        n.riprendi(&come.replacen(&come[k..k + 1], "9", 1));
        disegna(&mut n);
    }
}

#[test]
fn un_progetto_di_un_altro_programma_si_apre_e_si_annulla() {
    let (m, _, _) = film();
    let xml = haiku_scambio::scrivi(&m.film, m.serie(), haiku_scambio::Formato::Xmeml, 0).unwrap().0;
    let (mut n, _, _) = film();
    n.tasto("Ctrl+A");
    n.tasto("Canc");
    assert!(fila(&n).is_empty());
    assert_eq!(n.arriva_file("Montaggio.xml", Rc::new(xml)), crate::materiale::Arrivo::Progetto);
    assert_eq!(fila(&n), fila(&m));
    n.tasto("Ctrl+Z");
    assert!(fila(&n).is_empty());
}

/// Ogni comando della tabella, in ogni modalità, con e senza niente di scelto: nessuno deve far cadere il programma.
/// Chiede una consegna: il suo numero, come si chiama, la richiesta.
fn chiede(m: &mut Moviola, chi: &str) -> (u32, String, String) {
    m.consegna(chi);
    match m.uscite.pop() {
        Some(Uscita::Esporta(n, nome, r)) => (n, nome, r),
        _ => panic!("{chi} non è stata chiesta"),
    }
}

/// I file di una richiesta; `suo` è il file di ogni ripresa.
fn esce(richiesta: &str, suo: Option<Vec<u8>>) -> Vec<(String, Vec<u8>)> {
    let mut c = Consegna::nuova(richiesta, None, None, &mut |_| Some(Rc::new(suo.clone()?) as _));
    while c.passo(&|| false).unwrap() != Passo::Fatto {}
    let mut file: Vec<(String, Vec<u8>)> = vec![];
    for e in c.esce {
        match e {
            Esce::File(nome) => file.push((nome, vec![])),
            Esce::Pezzo(b) => file.last_mut().unwrap().1.extend(b),
            Esce::Testa(b) => drop(file.last_mut().unwrap().1.splice(..0, b)),
            Esce::Daccapo => panic!(),
        }
    }
    file
}

#[test]
fn l_aaf_ha_dentro_i_campioni_delle_riprese() {
    // In ogni campione c'è scritto quale è: il canale e il posto.
    let campione = |canale: u32, i: u32| canale << 21 | i;
    let mut wav = prisma::audio::wav::broadcast_head(48000, 2, 480_000, None).unwrap();
    wav.extend((0..480_000).flat_map(|i| [campione(0, i), campione(1, i)]).flat_map(|v| v.to_le_bytes().into_iter().take(3)));
    let mut m = Moviola::nuova(vec![Box::new(Vec::new()), Box::new(Vec::new())], 0);
    m.misura(1410, 870, 256);
    let crate::materiale::Arrivo::Ripresa(r) = m.arriva_file("Voce.wav", Rc::new(wav.clone())) else { panic!() };
    let pezzi = m.pezzi_di(r, Some((4 * S, 6 * S)));
    m.film.inserisci(m.serie(), pezzi, 0, m.modo_taglio());
    let file = esce(&chiede(&mut m, "suono").2, Some(wav));
    // Uno per canale, con due secondi in più da ogni lato.
    let aaf = &file.iter().find(|f| f.0.ends_with(".aaf")).unwrap().1;
    let dove: Vec<usize> = aaf.windows(8).enumerate().filter(|(_, w)| *w == [&b"data"[..], &(288_000u32 * 3).to_le_bytes()].concat()).map(|x| x.0 + 8).collect();
    for (canale, x) in [(0, dove[0]), (1, dove[1])] {
        let v = aaf[x..x + 864_000].chunks_exact(3).map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]));
        assert!(v.eq((96_000..384_000).map(|i| campione(canale, i))), "canale {canale}");
    }
}

#[test]
fn una_versione_nuova_solo_se_il_film_cambia() {
    let (mut m, v, carte) = film();
    let (web, _) = (chiede(&mut m, "web"), m.esportata(1, Esito::Salvata));
    let suono = chiede(&mut m, "suono");
    assert_eq!((web.1.as_str(), suono.1.as_str()), ("Il mio film v1 per il web", "Il mio film v1 suono"));
    let qui = dove(&m, Cosa::Pezzo(v[1]));
    clic(&mut m, qui);
    m.tasto("Canc");
    assert_eq!(chiede(&mut m, "web").1, "Il mio film v2 per il web");
    // Non riuscita, o annullata: quella versione non c'è mai stata. Quelle salvate restano anche riaprendo.
    m.esportata(2, Esito::Rotta);
    m.fai("basta", 3);
    let mut n = Moviola::nuova(vec![Box::new(carte[0].clone()), Box::new(carte[1].clone())], 0);
    assert_eq!(chiede(&mut n, "web").1, "Il mio film v2 per il web");
    n.fai("basta", 1);
    n.tasto("Ctrl+Z");
    assert_eq!(chiede(&mut n, "web").1, "Il mio film v1 per il web");
}

#[test]
fn esce_il_film_com_era_quando_lo_si_e_chiesto() {
    let (mut m, _, _) = film();
    (m.v.entrata, m.v.uscita) = (Some(3 * S), Some(4 * S));
    let tutte = ["web", "colore", "suono"].map(|c| chiede(&mut m, c).2);
    m.tasto("Ctrl+A");
    m.tasto("Canc");
    let file: Vec<(String, Vec<u8>)> = tutte.iter().flat_map(|r| esce(r, None)).collect();
    let nomi: Vec<&str> = file.iter().map(|f| f.0.rsplit(' ').next().unwrap()).collect();
    assert_eq!(nomi, ["web.mp4", "colore.mxf", "colore.edl", "colore.xml", "suono.mp4", "suono.aaf", "diretta.wav"]);
    // Un secondo: 25 fotogrammi, e il suo suono.
    let d = prisma::container::demux(&file[0].1).unwrap();
    assert_eq!((d.tracks[0].w, d.tracks[0].h, d.tracks[1].rate), (1920, 1080, 48000));
    assert_eq!(d.packets.iter().filter(|p| p.track == d.tracks[0].id).count(), 25);
    let wav = &file[6].1;
    assert_eq!(wav.len() - wav.windows(4).position(|w| w == b"data").unwrap() - 8, 48000 * 6);
}

#[test]
fn la_barra_del_sistema_fa_le_stesse_cose() {
    let (mut m, v, _) = film();
    let quanti = |m: &Moviola| m.film.tutti::<Pezzo>().count();
    let n = quanti(&m);
    m.v.scelti = vec![v[0]];
    for (c, quanti_dopo) in [("copia", n), ("incolla", n + 2), ("annulla", n)] {
        m.comando(c, 0);
        assert_eq!(quanti(&m), quanti_dopo, "{c}");
    }
    m.altri = vec!["Vacanze".into()];
    let s = m.menu_di_sistema();
    // Ogni voce ha un nome e un comando che c'è, e ogni menu comincia col solo nome.
    let voci: Vec<Vec<&str>> = s.lines().filter(|r| !r.is_empty()).map(|r| r.split('\t').collect()).collect();
    assert!(voci.iter().all(|v| !v[0].is_empty() && (v.len() == 1 || v.len() == 5 && (v[1] == "film" || !crate::comandi::nome_di(v[1]).is_empty()))), "{s}");
    assert!(s.starts_with("File\n") && s.contains("Apri «Vacanze»\tfilm\t1") && s.contains("\tmodo1\t0\tCtrl+Alt+2\tx\n"), "{s}");
    m.comando("film", 1);
    assert!(matches!(m.uscite.last(), Some(Uscita::Film(1))));
    // La finestra si sposta dal titolo, ma non dai suoi tasti; con un menu aperto no.
    disegna(&mut m);
    let a = m.appigli();
    assert!(a.len() > 3 && a[1..].iter().all(|r| r.x >= a[0].x && r.r() <= a[0].r() && r.b() <= a[0].b()));
    m.fai("menu", 0);
    disegna(&mut m);
    assert!(m.menu.is_none() || m.appigli().is_empty());
}

#[test]
fn nessun_comando_fa_cadere_il_programma() {
    for modo in ["Ctrl+Alt+1", "Ctrl+Alt+2", "Ctrl+Alt+3"] {
        for c in crate::comandi::COMANDI {
            for scelto in [false, true] {
                let (mut m, v, _) = film();
                m.tasto(modo);
                m.vai(5 * S);
                m.v.ripresa = m.film.get::<Pezzo>(v[0]).map(|p| p.fonte);
                if scelto {
                    m.v.scelti = vec![v[1]];
                }
                m.fai(c.0, 0);
                disegna(&mut m);
                m.tasto("Esc");
                m.tasto("Ctrl+Z");
                disegna(&mut m);
            }
        }
    }
}
