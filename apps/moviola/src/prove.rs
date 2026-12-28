//! La mano e i tasti, su un film di cui mancano i filmati: il programma deve reggere anche così.
use crate::{banco::*, mano::Modi, Moviola};
use alloc::{boxed::Box, format, rc::Rc, vec, vec::Vec};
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
    let xml = haiku_scambio::scrivi(&m.film, m.serie(), haiku_scambio::Formato::Xmeml).unwrap().0;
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
