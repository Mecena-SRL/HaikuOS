//! I modelli pronti: per ogni effetto, un nome e ciò che cambia rispetto a com'è di serie. Le scelte sono numeri,
//! nell'ordine delle loro parole; `mix` è «Quanto effetto»; una banda nominata si accende da sola.
use super::Info;
use alloc::vec::Vec;

type Model = (&'static str, &'static str);

static MODELS: &[(&str, &[Model])] = &[
    ("equalizzatore", &[
        ("Voce chiara", "0.forma=3 0.dove=80 0.pende=1 1.dove=250 1.quanto=-2.5 1.largo=1.2 2.dove=3500 2.quanto=2 2.largo=1.5 3.forma=2 3.dove=10000 3.quanto=2.5"),
        ("Voce che non graffia", "0.forma=3 0.dove=80 0.pende=1 1.dove=3200 1.quanto=-6 1.quando=1 1.soglia=-32 2.dove=7000 2.quanto=-6 2.largo=1.5 2.quando=2"),
        ("Parlato in una stanza", "0.forma=3 0.dove=100 0.pende=1 1.dove=400 1.quanto=-4 2.dove=2500 2.quanto=2.5 2.largo=1.5"),
        ("Cassa che spinge", "0.forma=3 0.dove=30 1.dove=60 1.quanto=4 1.largo=0.8 2.dove=350 2.quanto=-5 3.dove=3500 3.quanto=3.5"),
        ("Basso che si legge", "0.forma=3 0.dove=35 1.dove=90 1.quanto=2 2.dove=250 2.quanto=-2.5 3.dove=900 3.quanto=3"),
        ("Acustica senza rimbombo", "0.forma=3 0.dove=80 1.dove=180 1.quanto=-4 1.largo=0.9 2.dove=5000 2.quanto=2 2.largo=1.5"),
        ("Via i fischi", "0.dove=3000 0.quanto=-10 0.largo=4 0.quando=2"),
        ("Al telefono", "0.forma=3 0.dove=400 0.pende=2 1.forma=4 1.dove=3000 1.pende=2 2.dove=1500 2.quanto=4"),
        ("Brano finito, più aria", "0.forma=1 0.dove=80 0.quanto=1 1.dove=300 1.quanto=-1 1.largo=1.5 2.forma=2 2.dove=12000 2.quanto=1.5"),
    ]),
    ("saturazione", &[
        ("Nastro caldo", "spinta=7 pende=20"),
        ("Voce più piena", "tipo=1 spinta=6 mix=60"),
        ("Basso che si sente al telefono", "tipo=1 da=300 spinta=16 mix=50"),
        ("Batteria arrabbiata", "tipo=2 spinta=14 mix=40"),
        ("Cassetta vecchia", "spinta=10 tono=-30 soffio=25 oscilla=35"),
        ("Rotto apposta", "tipo=4 spinta=18"),
    ]),
    ("ampli", &[
        ("Chiaro, da arpeggio", "guadagno=3 alti=6 cassa=1 stanza=15"),
        ("Crema, appena sporco", "testa=1 guadagno=5.5 medi=6 volume=3 cassa=2"),
        ("Ritmica tagliente", "testa=2 guadagno=6 alti=6.5 presenza=6 volume=2.5 cassa=2"),
        ("Muro", "testa=3 guadagno=8 bassi=6 medi=3.5 alti=6 volume=2.5 cassa=2 fruscio=1"),
        ("Assolo che canta", "testa=3 guadagno=6.5 bassi=4.5 medi=7 volume=2.5 cassa=2 stanza=20"),
        ("Basso con le dita", "testa=4 guadagno=4 bassi=6 alti=4 volume=4 cassa=4"),
    ]),
    ("compressore", &[
        ("Voce davanti a tutti", "carattere=1 soglia=-24 rapporto=3.5 piega=8 attacco=6 ritorno=80 recupera=5"),
        ("Voce appena tenuta", "carattere=2 soglia=-20 piega=12 attacco=20 solo=1 recupera=2"),
        ("Parlato sempre uguale", "soglia=-28 rapporto=4 piega=10 attacco=5 ritorno=150 bassi=90 recupera=10"),
        ("Batteria che respira", "carattere=3 soglia=-22 rapporto=5 attacco=30 ritorno=100 recupera=5 mix=60"),
        ("Basso fermo", "carattere=3 soglia=-22 rapporto=4 attacco=15 recupera=6"),
        ("Colla per il gruppo", "carattere=4 soglia=-16 attacco=30 solo=1 bassi=100 recupera=2"),
        ("Brano finito, leggero", "bande=1 0.soglia=-22 0.rapporto=1.6 0.attacco=40 0.ritorno=200 1.soglia=-24 1.rapporto=1.5 1.attacco=30 2.soglia=-27 2.rapporto=1.5 3.soglia=-30 3.rapporto=1.5 3.attacco=10 3.ritorno=80"),
    ]),
    ("transitori", &[
        ("Secco e davanti", "attacco=38 coda=-40"),
        ("Più schiocco", "attacco=50"),
        ("Meno stanza", "coda=-55"),
        ("Colpo più morbido", "attacco=-40"),
        ("Coda lunga", "coda=45"),
    ]),
    ("limitatore", &[
        ("Per ascoltarlo in rete", "spinta=4"),
        ("Forte", "carattere=2 spinta=8"),
        ("Morbido, su una voce", "carattere=1 spinta=4"),
        ("Per un CD", "spinta=5 tetto=-0.3 bit=2"),
        ("Solo un paracadute", "tetto=-0.5"),
    ]),
    ("intonazione", &[
        ("Naturale", "fretta=80 lascia=12"),
        ("Ritornello preciso", "modo=1 fretta=25 lascia=5 vibrato=80"),
        ("Voce acuta, appena", "voce=1 fretta=100 lascia=15 quanto=80"),
        ("Effetto robot", "modo=2 fretta=0 vibrato=0"),
        ("Un'ottava sotto", "sposta=-12 quanto=0"),
    ]),
    ("sibilanti", &[
        ("Voce di donna, vicina", "da=6200 fino=11500"),
        ("Voce d'uomo, vicina", "da=4500 fino=8500 quanto=7"),
        ("Parlato", "da=4000 fino=10000 quanto=6 cerca=1"),
        ("Coro", "da=5000 fino=10000 quanto=10"),
        ("Piatti che graffiano", "da=6000 fino=14000 quanto=6 cerca=1"),
    ]),
    ("pulizia", &[
        ("Parlato in esterno", "fruscio=60 vento=70"),
        ("Intervista, voce sempre uguale", "fruscio=55 stanza=30 vento=30 pari=1"),
        ("Ronzio della corrente", "fruscio=20 ronzio=100"),
        ("Stanza che rimbomba", "fruscio=30 stanza=60"),
        ("Disco di vinile", "fruscio=40 colpetti=80"),
    ]),
    ("riverbero", &[
        ("Stanza piccola", "grande=60 dura=0.5 acuti=60 dopo=0 distanza=2 mix=22"),
        ("Studio di legno", "grande=250 dura=0.9 distanza=4 mix=22"),
        ("Voce su piastra", "tipo=2 dura=1.8 bassi=70 acuti=80 dopo=40 mix=20"),
        ("Sala da concerto", "tipo=1 grande=12000 dura=2.3 dopo=25 distanza=15 mix=28"),
        ("Chiesa di legno, piccola", "tipo=1 grande=2500 dura=2.8 bassi=110 acuti=45 distanza=9 mix=26"),
        ("Cattedrale", "tipo=1 grande=20000 dura=7 muri=1 dopo=50 distanza=25 mix=35"),
        ("Molla dell'ampli", "tipo=3 dura=1.8"),
        ("Rullante anni Ottanta", "grande=800 dura=1.6 taglia=280 mix=40"),
    ]),
    ("eco", &[
        ("Nastro stanco", "torna=50 acuti=3500 oscilla=40 scioglie=15 mix=28"),
        ("Ribattuto anni Cinquanta", "a_tempo=1 ms=110 torna=8 mix=35"),
        ("Da una parte all'altra", "carattere=2 va=1 acuti=9000"),
        ("In fondo alla frase", "carattere=2 ogni=8 torna=30 acuti=5000 parte=12 mix=25"),
        ("Pedale scuro", "carattere=1 a_tempo=1 ms=420 torna=60 acuti=2200 mix=35"),
        ("Al contrario", "carattere=3 ogni=8 torna=30 mix=45"),
    ]),
    ("movimento", &[
        ("Coro largo", "da=1 hz=0.5 profondo=45 copie=4 mix=50"),
        ("Piano anni Settanta", "moto=2 da=1 hz=0.35 profondo=60 mix=45"),
        ("Jet che passa", "moto=1 da=1 hz=0.12 profondo=80 torna=65 mix=50"),
        ("Tremolo a tempo", "moto=3 ogni=0.5 profondo=60"),
        ("Organo che gira", "moto=5 da=1 hz=6 profondo=70"),
        ("Filtro che si apre", "moto=7 ogni=16 profondo=80 centro=1200"),
        ("Gira intorno", "moto=6 ogni=8 profondo=80"),
    ]),
    ("porta", &[
        ("Rullante, lascia respirare", "da=150 apre=-28 chiude=-34 resta=110 chiude_in=180 lascia=-18"),
        ("Cassa pulita", "fino=200 apre=-26 chiude=-32 resta=70 chiude_in=90 lascia=-60"),
        ("Chitarra senza fruscio", "apre=-48 chiude=-54 resta=150 chiude_in=250 lascia=-50"),
        ("Respiri più piano", "modo=1 apre=-38 chiude=-44 chiude_in=200 lascia=-10"),
        ("Fa posto a chi parla", "modo=2 apre=-36 chiude=-42 apre_in=40 resta=250 chiude_in=600 lascia=-9"),
    ]),
    ("larghezza", &[
        ("Appena più largo", "largo=125 bassi=120"),
        ("Tutto intorno", "largo=160 bassi=150"),
        ("Bassi al centro", "bassi=140"),
        ("Una traccia sola, in due", "da_una=1"),
        ("Tutto al centro", "largo=0"),
    ]),
];

impl Info {
    pub fn models(&self) -> &'static [Model] {
        MODELS.iter().find(|m| m.0 == self.id).map_or(&[], |m| m.1)
    }

    /// Tutti i valori del modello `k`, e per ultimo quanto effetto in centesimi; 0 è «Di serie». La tonalità è del
    /// brano: resta com'è.
    pub fn model(&self, k: usize) -> Vec<(usize, f32)> {
        let mut v: Vec<(usize, f32)> = (0..self.len()).map(|i| (i, self.param(i).def)).chain([(self.len(), self.mix * 100.0)]).collect();
        let text = k.checked_sub(1).and_then(|k| self.models().get(k)).map_or("", |m| m.1);
        for (id, x) in text.split(' ').filter_map(|w| w.split_once('=')) {
            let (Some(i), Ok(x)) = (if id == "mix" { Some(self.len()) } else { self.index(id) }, x.parse()) else { continue };
            v[i].1 = x;
            if let Some(on) = id.split_once('.').and_then(|(k, _)| self.index(&alloc::format!("{k}.acceso"))) {
                v[on].1 = 1.0;
            }
        }
        v.retain(|&(i, _)| i == self.len() || !matches!(self.param(i).id, "tonica" | "scala" | "la"));
        v
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::*;

    /// Ogni parola è un comando vero nei suoi limiti, e il modello suona: né muto, né a pezzi, né molto più forte.
    #[test]
    fn i_modelli_suonano() {
        assert_eq!(super::MODELS.len(), EFFECTS.len());
        for info in EFFECTS {
            assert!(info.models().len() >= 5, "{}", info.id);
            for (k, (name, text)) in info.models().iter().enumerate() {
                for w in text.split(' ') {
                    let (id, x) = w.split_once('=').unwrap();
                    let x: f32 = x.parse().unwrap();
                    let (a, z) = if id == "mix" { (0.0, 100.0) } else { info.index(id).map(|i| (info.param(i).min, info.param(i).max)).unwrap_or_else(|| panic!("{name}: {id}")) };
                    assert!((a..=z).contains(&x), "{name}: {w}");
                }
                let all = info.model(k + 1);
                let mut f = Fx::new(info, 48_000.0);
                f.load(&all);
                f.mix = all.last().unwrap().1 / 100.0;
                // Un colpo di suono pieno ogni mezzo secondo, coi bassi più forti degli acuti.
                let (mut seed, mut low) = (7u32, 0.0f32);
                let dry: Vec<f32> = (0..96_000)
                    .map(|i| {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        low += 0.1 * ((seed as f32 / u32::MAX as f32 - 0.5) - low);
                        low * 3.0 * crate::audio::math::exp(-((i % 24_000) as f32) / 6000.0)
                    })
                    .collect();
                let (mut l, mut r) = (dry.clone(), dry.clone());
                for (l, r) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
                    f.process(l, r, None, Time::default());
                }
                let rms = |v: &[f32]| crate::audio::math::to_db((v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt());
                let (d, peak) = (rms(&l) - rms(&dry), l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs())));
                std::println!("{:14} {name:32} {d:+5.1} dB, picco {peak:.2}", info.id);
                assert!(peak.is_finite() && peak < 2.0 && (-24.0..9.0).contains(&d), "{name}: {d} dB, picco {peak}");
            }
        }
    }
}
