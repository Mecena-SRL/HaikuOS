//! I punti di sosta: dove ci si ferma, che cosa si vede, che cosa si prova.
use web::js::sosta::{corri, Corsa, Esito, Passo};

const HAIKU: &str = "const versi = [\"Vecchio stagno\", \"una rana\"];

function nuclei(parola) {
    const g = parola.match(/[aeiou]+/gi) || [];
    return g.length;
}

function sillabe(verso) {
    let conta = 0;
    for (const p of verso.split(\" \")) {
        const n = nuclei(p);
        conta += n;
    }
    return conta;
}

const metro = versi.map(sillabe);
console.log(\"Sillabe:\", metro);
";

fn voci(e: &Esito, globale: bool) -> Vec<String> {
    e.voci.iter().filter(|v| v.globale == globale).map(|v| format!("{}{}={}", "  ".repeat(v.liv as usize), v.nome, v.valore)).collect()
}

#[test]
fn fino_in_fondo() {
    let e = corri(HAIKU, &Corsa { prove: &["metro[0] * 10".into(), "manca".into()], ..Corsa::default() });
    assert!(e.fermo.is_none() && e.errore.is_none());
    assert_eq!(e.log, ["Sillabe: [ 4, 4 ]"]);
    assert_eq!(voci(&e, true), ["versi=Array, 2", "  [0]=\"Vecchio stagno\"", "  [1]=\"una rana\"", "metro=Array, 2", "  [0]=4", "  [1]=4"]);
    assert_eq!(e.prove, [Ok("40".into()), Err("ReferenceError: manca is not defined".into())]);
}

#[test]
fn punto_di_sosta_e_passi() {
    // Sulla riga vuota 7 ci si ferma alla prossima istruzione, dentro `sillabe`.
    assert_eq!(corri(HAIKU, &Corsa { punti: &[7], ..Corsa::default() }).fermo.unwrap().riga, 9);
    let mut c = Corsa { punti: &[12], ..Corsa::default() };
    let e = corri(HAIKU, &c);
    assert_eq!(e.fermo.unwrap().riga, 12);
    assert_eq!(voci(&e, false), ["verso=\"Vecchio stagno\"", "conta=0", "p=\"Vecchio\"", "n=2"]);
    // La seconda volta sullo stesso punto, poi un passo: il ciclo ricomincia dalla sua prima riga.
    c.da = e.fermo;
    let e = corri(HAIKU, &c);
    assert_eq!((e.fermo.unwrap().riga, voci(&e, false)[1].as_str()), (12, "conta=2"));
    let passo = |da: &Esito, passo: Passo, punti: &[u32]| corri(HAIKU, &Corsa { punti, da: da.fermo, passo, ..Corsa::default() });
    let e = passo(&e, Passo::Avanti, &[]);
    assert_eq!(e.fermo.unwrap().riga, 14);
    // Fuori da `sillabe` si torna nel programma, ma `map` la richiama: la prossima riga di fuori è la 18.
    let f = passo(&e, Passo::Fuori, &[]);
    assert_eq!(f.fermo.unwrap().riga, 18);
    // Dentro la prossima funzione, e un punto di sosta ferma anche chi va a passi.
    let d = passo(&e, Passo::Dentro, &[]);
    assert_eq!(d.fermo.unwrap().riga, 9);
    assert_eq!(passo(&d, Passo::Fuori, &[4]).fermo.unwrap().riga, 4);
    // Provare non cambia niente: rifatto, è uguale.
    let p = ["conta = 99".into(), "conta + 1".into()];
    let q = corri(HAIKU, &Corsa { da: d.fermo, passo: Passo::Qui, prove: &p, ..Corsa::default() });
    assert_eq!((q.fermo, voci(&q, false)), (d.fermo, voci(&d, false)));
    assert!(q.prove[0].is_err() || q.prove[0] == Ok("99".into()));
    // Senza altri punti arriva in fondo.
    assert_eq!(passo(&d, Passo::Via, &[]).log.len(), 1);
}

#[test]
fn errori_con_la_riga() {
    let e = corri("let a = 1;\nlet b = ;\n", &Corsa::default());
    assert_eq!(e.errore.as_ref().unwrap().0, 2, "{e:?}");
    let e = corri("// uno\nlet a = { b: null };\n\na.b.c = 2;\n", &Corsa::default());
    assert_eq!(e.errore.as_ref().unwrap().0, 4);
    assert_eq!(voci(&e, true), ["a=Object, 1", "  b=null"]);
    // Un ciclo che non finisce si ferma da sé.
    let e = corri("let n = 0;\nwhile (true) {\n    n++;\n}\n", &Corsa::default());
    assert!(e.errore.unwrap().1.contains("esaurito"));
    // Un `try` del programma non tiene in vita un programma fermato.
    let e = corri("while (true) {\n    try {\n        x();\n    } catch (e) {\n        console.log(1);\n    } finally {\n    }\n}\nfunction x() {\n    let q = 7;\n    q++;\n}", &Corsa { punti: &[11], ..Corsa::default() });
    assert_eq!((e.fermo.unwrap().riga, e.log.len()), (11, 0));
    assert_eq!(voci(&e, false), ["q=7"]);
}

#[test]
fn quel_che_si_vede() {
    let e = corri(
        "class Punto { constructor(x) { this.x = x; this.sé = this; } get doppio() { throw 1; } }
const p = new Punto(3);
const m = new Map([['a', 1]]);
const s = new Set([5]);
const lungo = Array.from({ length: 100 }, (_, i) => i);
const err = new Error('male');
setTimeout(() => {
    const dopo = 'più tardi';
    console.log(dopo);
}, 50);
",
        &Corsa { punti: &[9], ..Corsa::default() },
    );
    assert_eq!(voci(&e, false), ["dopo=\"più tardi\""]);
    let g = voci(&e, true);
    assert_eq!(&g[..3], ["p=Punto, 2", "  x=3", "  sé=Punto, 2"]);
    assert!(g.contains(&"m=Map, 1".into()) && g.contains(&"  a=1".into()) && g.contains(&"s=Set, 1".into()) && g.contains(&"  …=+60".into()) && g.contains(&"err=Error: male".into()), "{g:?}");
    // I numeri a caso e l'ora sono gli stessi a ogni giro.
    let t = "const a = [Math.random(), Date.now()];\nlet z;";
    let c = Corsa { punti: &[2], ora: 5000.0, ..Corsa::default() };
    assert_eq!(corri(t, &c).voci, corri(t, &c).voci);
}
