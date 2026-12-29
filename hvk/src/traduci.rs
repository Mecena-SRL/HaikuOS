//! Dalle istruzioni SPIR-V alle operazioni della nostra lingua.
//!
//! Le variabili di un programma SPIR-V qui non esistono: di ognuna si segue il valore, istruzione per istruzione, e diventa una variabile
//! della lingua solo dove due strade si ritrovano con valori diversi. Così chi ottimizza vede conti, non memoria.
//!
//! Il programma si percorre due volte. La prima ([`Giro::studia`], una volta sola) butta ciò che scrive e segna ciò che non si può sapere
//! prima di arrivare in fondo: quali variabili cambia ogni ramo, da dove si salta, quali valori servono anche nei pixel accanto. La
//! seconda scrive.
use crate::modulo::{Blocco, Errore, Esito, Istr, ROTTO};
use crate::programma::{Numero, Programma, Risorsa, Sfuma, VUOTO};
use crate::rami::{Caso, Nodo, Salto};
use crate::{B, F, U};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::{vec, vec::Vec};
use haiku_gpu::typed::{Buf, Shader, Var, Writer, V};
use haiku_gpu::{Mem, Op, DEPTH};

mod conti;
mod figure;

/// Un pezzo della memoria dell'app.
#[derive(Clone, Copy)]
pub struct Memoria<'a> {
    /// La stessa memoria: chi legge ciò che nessuno cambia mentre il programma gira, e chi legge e scrive.
    pub ferma: Buf<'a>,
    pub viva: Buf<'a>,
    /// Da che byte comincia, e di quanti è.
    pub da: U<'a>,
    pub lunga: U<'a>,
}

/// Quale di una fila di risorse: ciò che si sa già, e ciò che si sa solo mentre gira.
#[derive(Clone, Copy, Default)]
pub struct Quale<'a> {
    pub fisso: u32,
    pub mobile: Option<U<'a>>,
}
/// Chi descrive un'immagine o dice come leggerla (`h3d::immagini`): da che parola di `ferma`, e la sua parola più importante se si sa già.
#[derive(Clone, Copy)]
pub struct Figura<'a> {
    pub ferma: Buf<'a>,
    pub viva: Buf<'a>,
    pub posto: U<'a>,
    pub nota: Option<u32>,
}

/// Ciò che sta fuori dal programma: chi disegna o fa partire un calcolo sa dove si trova.
pub trait Mondo<'a> {
    /// Un numero che entra: qui (`punto` 0), nel pixel accanto a destra o sinistra (1), sopra o sotto (2), in tutti e due i versi (3). E in
    /// che posto del pixel, se non è quello che dice lui.
    fn entra(&self, g: &'a Writer, n: &Numero, punto: usize, dove: Option<Dove<'a>>) -> Esito<U<'a>>;
    /// Da che parte sono quei due pixel: 1 o -1.
    fn accanto(&self, g: &'a Writer) -> [F<'a>; 2];
    /// La memoria di una risorsa, la numero `quale` se sono tante.
    fn memoria(&self, g: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Memoria<'a>>;
    fn immagine(&self, g: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Figura<'a>>;
    fn lettore(&self, g: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Figura<'a>>;
    /// Le costanti che l'app dà col disegno.
    fn costanti(&self, g: &'a Writer) -> Esito<Memoria<'a>>;
    /// Per le app che vogliono memoria robusta: il byte di una parola che vale sempre zero, dove legge chi va oltre la fine di una
    /// risorsa. Chi ci scrive finisce nella parola dopo, che nessuno legge.
    fn zero(&self, _: &'a Writer) -> Option<U<'a>> {
        None
    }
    /// Un programma di geometria ha finito un vertice di quella fila, coi valori che [`Programma::escono`] ha adesso; o una striscia.
    fn emette(&self, _: &'a Writer, _: u32, _: &[U<'a>]) {}
    fn finisce(&self, _: u32) {}
}

/// Un posto dentro al pixel.
#[derive(Clone, Copy)]
pub enum Dove<'a> {
    /// Uno che il triangolo copre di sicuro.
    Coperto,
    Campione(U<'a>),
    /// Lontano così dal centro.
    Dal(F<'a>, F<'a>),
}

/// Un mondo in cui tutto vale zero.
pub(crate) struct Vuoto;
impl<'a> Mondo<'a> for Vuoto {
    fn entra(&self, g: &'a Writer, _: &Numero, _: usize, _: Option<Dove<'a>>) -> Esito<U<'a>> {
        Ok(g.k(0))
    }
    fn accanto(&self, g: &'a Writer) -> [F<'a>; 2] {
        [g.k(0.0); 2]
    }
    fn memoria(&self, g: &'a Writer, _: &Risorsa, _: Quale<'a>) -> Esito<Memoria<'a>> {
        self.costanti(g)
    }
    fn immagine(&self, g: &'a Writer, _: &Risorsa, _: Quale<'a>) -> Esito<Figura<'a>> {
        Ok(Figura { ferma: g.buf(0), viva: g.buf(0), posto: g.k(0), nota: None })
    }
    fn lettore(&self, g: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Figura<'a>> {
        self.immagine(g, r, quale)
    }
    fn costanti(&self, g: &'a Writer) -> Esito<Memoria<'a>> {
        Ok(Memoria { ferma: g.buf(0), viva: g.buf(0), da: g.k(0), lunga: g.k(0) })
    }
}

/// Che cosa si è scoperto al primo giro. Rami, cicli e cornici si contano nell'ordine in cui si aprono: è lo stesso nei due giri.
#[derive(Default, Debug)]
pub(crate) struct Studio {
    /// Per ogni ramo, ciclo o funzione: le variabili che cambia.
    toccati: Vec<Vec<u32>>,
    /// Per ogni cornice: qualcuno ne salta fuori, e qualcuno lo fa da dentro un'altra.
    cornici: Vec<(bool, bool)>,
    /// Per ogni funzione: i valori usati fuori dal ramo in cui nascono, e quanti registri occupano.
    fughe: BTreeMap<u32, Vec<(u32, usize)>>,
    /// Valori e variabili che servono anche nei pixel accanto, e lì sono diversi: in quanti pixel si contano, 3 o 4.
    vicini: BTreeMap<u32, usize>,
    letti: BTreeSet<u32>,
    pub butta: bool,
    /// Un pixel buttato può andare avanti: ciò che scrive da lì in poi non si vede.
    spegne: bool,
    /// Scrive nella memoria dell'app.
    pub scrive: bool,
}
impl Studio {
    /// Il programma legge questo posto?
    pub fn letto(&self, posto: u32) -> bool {
        self.letti.contains(&posto)
    }
    /// Ci scrive? Il suo ingresso è il primo costrutto, e tiene ciò che cambiano tutti gli altri.
    pub fn scritto(&self, posto: u32) -> bool {
        self.toccati.first().is_some_and(|t| t.binary_search(&posto).is_ok())
    }
}

/// Ciò che il primo giro segna, prima di tirare le somme.
#[derive(Default)]
struct Nota {
    toccati: Vec<BTreeSet<u32>>,
    /// Quanti posti c'erano quando si è aperto: gli altri sono suoi e finiscono con lui.
    inizio: Vec<u32>,
    aperti: Vec<usize>,
    salti: BTreeSet<usize>,
    /// Chi salta fuori da una cornice, e quelle che attraversa.
    attraversa: Vec<(usize, Vec<usize>)>,
    fughe: BTreeSet<u32>,
    /// Fughe solo se quella cornice c'è davvero.
    sospesi: Vec<(u32, usize)>,
    /// Funzione e registri di ogni valore.
    nati: BTreeMap<u32, (u32, usize)>,
    /// Chi dipende da chi.
    archi: Vec<(u32, u32)>,
    /// Valori di cui si chiede quanto cambiano da un pixel all'altro.
    radici: Vec<u32>,
    /// Chi dice quanto cambia, e che valore: se la sua risposta serve anche accanto, quel valore serve in tutti e quattro i pixel.
    pendenze: Vec<(u32, u32)>,
    letti: BTreeSet<u32>,
    butta: bool,
    spegne: bool,
    /// Scrive il pixel di un'immagine: le istruzioni che lo fanno si mettono solo la seconda volta.
    scrive: bool,
}

/// Il valore di un nome.
#[derive(Clone)]
enum Valore<'a> {
    Numeri(Vec<U<'a>>),
    Luogo(Luogo<'a>),
    /// Un'immagine, un lettore, o tutti e due: che variabile, e quale della sua fila.
    Figura([Option<(u32, Quale<'a>)>; 2]),
}
/// Dove punta un puntatore, e a che cosa.
#[derive(Clone)]
struct Luogo<'a> {
    tipo: u32,
    base: Base<'a>,
}
#[derive(Clone)]
enum Base<'a> {
    /// Fra le variabili: il posto, e gli indici che si sanno solo mentre gira, col loro passo e quanti possono essere.
    Posti(u32, Vec<(U<'a>, u32, u32)>),
    /// Nella memoria del blocco: la parola, e quante in più.
    Divisa(u32, Option<U<'a>>),
    App(App<'a>),
    /// Una risorsa di cui non si è ancora scelto niente.
    Risorsa(u32, Quale<'a>),
    /// Un pixel di un'immagine: da che byte, e se c'è davvero.
    Pixel(Buf<'a>, U<'a>, U<'a>),
}
#[derive(Clone, Copy)]
struct App<'a> {
    mem: Memoria<'a>,
    viva: bool,
    /// Byte in più che si sanno già, e quelli che si sanno mentre gira.
    piu: u32,
    giu: Option<U<'a>>,
    forma: Forma,
}
/// Come stanno in memoria i vettori e le matrici da qui in giù: byte fra un numero e l'altro, fra una colonna e l'altra (o fra una riga e
/// l'altra).
#[derive(Clone, Copy)]
struct Forma {
    numeri: u32,
    colonne: u32,
    righe: bool,
}

impl<'a> Valore<'a> {
    /// Tutti i registri che contiene, da leggere o da cambiare.
    fn registri(&mut self) -> Vec<&mut U<'a>> {
        match self {
            Valore::Numeri(v) => v.iter_mut().collect(),
            Valore::Figura(f) => f.iter_mut().flatten().filter_map(|f| f.1.mobile.as_mut()).collect(),
            Valore::Luogo(l) => match &mut l.base {
                Base::Posti(_, v) => v.iter_mut().map(|v| &mut v.0).collect(),
                Base::Divisa(_, g) | Base::Risorsa(_, Quale { mobile: g, .. }) => g.iter_mut().collect(),
                Base::Pixel(_, byte, dentro) => vec![byte, dentro],
                Base::App(a) => [&mut a.mem.da, &mut a.mem.lunga].into_iter().chain(&mut a.giu).collect(),
            },
        }
    }
}

/// Una variabile che cambia dentro un ramo o un ciclo.
#[derive(Clone, Copy)]
struct Casella<'a> {
    posto: u32,
    punto: usize,
    /// Il valore che aveva prima, e quello che `var` tiene se nessuno la tocca.
    prima: U<'a>,
    noto: U<'a>,
    var: Var<'a, u32>,
    cambia: bool,
}

/// Un pezzo di programma da cui si può saltare fuori. Se qualcuno lo fa diventa un ciclo da un giro solo.
struct Cornice<'a> {
    chi: Chi,
    numero: usize,
    vera: bool,
    /// Acceso da chi salta da dentro un'altra cornice: finita quella, si esce anche da questa.
    bandiera: Option<Var<'a, bool>>,
    caselle: Vec<Casella<'a>>,
    /// Il nome del valore che dà, e dove lo si mette in ogni pixel.
    esito: u32,
    ritorno: Vec<(usize, Registri<'a>)>,
    /// Le cornici più fuori verso cui qualcuno è saltato passando da qui.
    passate: BTreeSet<usize>,
    uscito: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chi {
    Funzione,
    Ciclo(u32),
    /// Il corpo di un ciclo, prima del seguito.
    Corpo(u32),
    Scelta(u32),
}

/// Un registro per ogni numero di un valore.
type Registri<'a> = Vec<Var<'a, u32>>;

pub(crate) struct Giro<'a, 'p> {
    g: &'a Writer,
    p: &'p Programma<'p>,
    mondo: &'p dyn Mondo<'a>,
    /// C'è al primo giro.
    nota: Option<Nota>,
    /// In che pixel si sta contando, e se lì si è letto qualcosa di diverso.
    punto: usize,
    diverso: bool,
    valori: Vec<Option<Valore<'a>>>,
    valori_vicini: [BTreeMap<u32, Valore<'a>>; 3],
    stato: Vec<U<'a>>,
    stato_vicino: [BTreeMap<u32, U<'a>>; 3],
    /// Ogni ramo è un ambito: chi lo contiene, e la cornice che lo ha aperto se può anche non esserci. Poi quelli aperti, e dove è nato
    /// ogni valore.
    ambiti: Vec<(usize, Option<usize>)>,
    aperti: Vec<usize>,
    nato: Vec<usize>,
    costrutti: usize,
    cornici: Vec<Cornice<'a>>,
    molte_cornici: usize,
    phi: BTreeMap<(u32, usize), (usize, Registri<'a>)>,
    fughe: BTreeMap<(u32, usize), Registri<'a>>,
    funzioni: Vec<u32>,
    divisa: Option<Buf<'a>>,
    /// Il valore che si sta contando, e i nomi inventati per chi non ne ha.
    corrente: u32,
    nomi: u32,
    /// I prodotti che una somma può prendersi dentro, per registro, coi loro fattori.
    prodotti: BTreeMap<u32, (U<'a>, U<'a>)>,
    /// Quando vale ciò che si scrive adesso, se si è dentro un ramo che non si è potuto aprire.
    piatto: Option<B<'a>>,
    /// L'ultima lettura di un'immagine che ha chiesto quanto cambia il punto, e la risposta: nei pixel accanto è la stessa.
    cambiata: (u32, Option<[[F<'a>; 3]; 2]>),
}

/// I nomi dati alle variabili, dopo quelli dei valori (la specifica ne permette meno di così). Poi quelli inventati.
const POSTI: u32 = 0x40_0000;
const INVENTATI: u32 = POSTI * 2;

impl<'a, 'p> Giro<'a, 'p> {
    fn nuovo(p: &'p Programma<'p>, g: &'a Writer, mondo: &'p dyn Mondo<'a>, nota: Option<Nota>) -> Self {
        let n = p.m.def.len();
        Giro {
            g,
            p,
            mondo,
            nota,
            punto: 0,
            diverso: false,
            valori: vec![None; n],
            valori_vicini: Default::default(),
            stato: Vec::new(),
            stato_vicino: Default::default(),
            ambiti: vec![(0, None)],
            aperti: vec![0],
            nato: vec![0; n],
            costrutti: 0,
            cornici: Vec::new(),
            molte_cornici: 0,
            phi: BTreeMap::new(),
            fughe: BTreeMap::new(),
            funzioni: Vec::new(),
            divisa: None,
            corrente: 0,
            nomi: INVENTATI,
            prodotti: BTreeMap::new(),
            piatto: None,
            cambiata: (0, None),
        }
    }

    pub fn studia(p: &Programma) -> Esito<Studio> {
        let mut esito = Ok(Nota::default());
        fn percorri(p: &Programma, g: &Writer) -> Esito<Nota> {
            let mut t = Giro::nuovo(p, g, &VUOTO, Some(Nota::default()));
            t.tutto()?;
            Ok(t.nota.unwrap_or_default())
        }
        let scritto = Shader::write(1, |g| esito = percorri(p, g));
        let n = esito?;
        let vera = |k: &usize| n.salti.contains(k);
        let mut s = Studio { toccati: n.toccati.iter().map(|t| t.iter().copied().collect()).collect(), letti: n.letti, butta: n.butta, spegne: n.spegne, ..Studio::default() };
        s.scrive = n.scrive || scritto.ops().iter().any(|o| matches!(o.mem(), Some(Mem::Buf(_))) && !matches!(o, Op::Load(..)));
        s.cornici = (0..s.toccati.len() + 1).map(|k| (vera(&k), n.attraversa.iter().any(|(a, v)| *a == k && v.iter().any(vera)))).collect();
        let fughe = n.fughe.iter().copied().chain(n.sospesi.iter().filter(|f| vera(&f.1)).map(|f| f.0)).collect::<BTreeSet<_>>();
        for id in fughe {
            let (di, registri) = n.nati.get(&id).copied().ok_or(ROTTO)?;
            s.fughe.entry(di).or_default().push((id, registri));
        }
        // Chi serve accanto: tutto ciò da cui dipende un valore di cui si chiede quanto cambia. Chi è diverso accanto: tutto ciò che
        // dipende da un numero che cambia da un pixel all'altro.
        let (mut da, mut verso) = (n.archi.clone(), n.archi.iter().map(|a| (a.1, a.0)).collect::<Vec<_>>());
        da.sort_unstable();
        verso.sort_unstable();
        let raggiunge = |archi: &[(u32, u32)], mut fila: Vec<u32>| {
            let mut visti: BTreeSet<u32> = fila.iter().copied().collect();
            while let Some(x) = fila.pop() {
                let k = archi.partition_point(|a| a.0 < x);
                fila.extend(archi[k..].iter().take_while(|a| a.0 == x).map(|a| a.1).filter(|y| visti.insert(*y)));
            }
            visti
        };
        if !n.radici.is_empty() {
            let servono = raggiunge(&da, n.radici);
            let varia = p.entrano.iter().filter(|e| e.1.sfuma != Sfuma::Piatto && e.1.interno.is_none_or(|q| matches!(q.0, 15 | 16))).map(|e| POSTI + e.0).collect();
            let quattro = raggiunge(&da, n.pendenze.iter().filter(|q| servono.contains(&q.0)).map(|q| q.1).collect());
            s.vicini = raggiunge(&verso, varia).intersection(&servono).map(|v| (*v, 3 + quattro.contains(v) as usize)).collect();
        }
        Ok(s)
    }

    pub fn scrivi(p: &'p Programma<'p>, g: &'a Writer, mondo: &'p dyn Mondo<'a>) -> Esito<(Vec<U<'a>>, U<'a>)> {
        let mut t = Giro::nuovo(p, g, mondo, None);
        t.tutto()?;
        Ok((p.usciti().map(|e| t.stato[e.0 as usize]).collect(), t.stato[0]))
    }

    /// Un conto fra costanti.
    pub fn conta(p: &Programma, g: &'a Writer, x: &Istr) -> Esito<Vec<U<'a>>> {
        let mondo: &dyn Mondo<'a> = &VUOTO;
        let mut t = Giro::nuovo(p, g, mondo, None);
        let (op, w) = p.m.di(x).split_first().ok_or(ROTTO)?;
        match t.valuta(*op as u16, x, w)? {
            Valore::Numeri(v) => Ok(v),
            _ => Err(ROTTO),
        }
    }

    fn vero(&self) -> bool {
        self.nota.is_none()
    }

    fn tutto(&mut self) -> Esito<()> {
        let (g, p) = (self.g, self.p);
        self.stato = vec![g.k(0u32); p.molti as usize];
        for (s, n) in &p.entrano {
            if self.vero() && !p.studio.letto(*s) {
                continue;
            }
            self.stato[*s as usize] = self.mondo.entra(g, n, 0, None)?;
            for punto in self.punti(POSTI + s).skip(1) {
                let v = self.mondo.entra(g, n, punto, None)?;
                self.stato_vicino[punto - 1].insert(*s, v);
            }
        }
        for (id, s) in &p.posti {
            if let Some(&da) = p.m.di(&p.m.def[*id as usize]).get(1) {
                let v = self.numeri(da)?;
                self.stato[*s as usize..][..v.len()].copy_from_slice(&v);
            }
        }
        if p.parole_divise > 0 {
            self.divisa = Some(g.shared(p.parole_divise));
        }
        self.chiama(p.ingresso.funzione, 0, Vec::new())
    }

    // ---- Ambiti, rami e salti.

    fn entra(&mut self, cornice: Option<usize>) {
        self.ambiti.push((*self.aperti.last().unwrap(), cornice));
        self.aperti.push(self.ambiti.len() - 1);
    }
    fn esce(&mut self) {
        self.aperti.pop();
    }

    /// I pixel in cui serve un valore o una variabile: sempre questo, a volte i due accanto, di rado anche quello di fronte.
    fn punti(&self, nome: u32) -> impl Iterator<Item = usize> + 'static {
        0..self.p.studio.vicini.get(&nome).copied().filter(|_| self.vero()).unwrap_or(1)
    }

    fn apri(&mut self) -> usize {
        self.costrutti += 1;
        let posti = self.stato.len() as u32;
        if let Some(n) = &mut self.nota {
            n.toccati.push(BTreeSet::new());
            n.inizio.push(posti);
            n.aperti.push(self.costrutti - 1);
        }
        self.costrutti - 1
    }
    /// Le variabili che un costrutto cambia, ognuna col registro che ne terrà il valore dopo.
    fn caselle(&mut self, costrutto: usize) -> Vec<Casella<'a>> {
        if !self.vero() {
            return Vec::new();
        }
        let p = self.p;
        let mut v = Vec::new();
        for &posto in &p.studio.toccati[costrutto] {
            for punto in self.punti(POSTI + posto) {
                let prima = self.stato_di(posto, punto);
                v.push(Casella { posto, punto, prima, noto: prima, var: self.g.var(prima), cambia: false });
            }
        }
        v
    }
    /// Il costrutto è finito: chi è cambiato sta nel suo registro.
    fn chiudi(&mut self, caselle: Vec<Casella<'a>>) {
        for c in caselle {
            self.imposta(c.posto, c.punto, if c.cambia { c.var.live() } else { c.prima });
        }
        if let Some(n) = &mut self.nota {
            let k = n.aperti.pop().unwrap();
            let inizio = n.inizio[k];
            let suoi: Vec<u32> = n.toccati[k].iter().copied().filter(|s| *s < inizio).collect();
            if let Some(&su) = n.aperti.last() {
                n.toccati[su].extend(&suoi);
            }
            n.toccati[k] = suoi.into_iter().collect();
        }
    }
    fn stato_di(&self, posto: u32, punto: usize) -> U<'a> {
        let vicino = if punto > 0 { self.stato_vicino[punto - 1].get(&posto) } else { None };
        vicino.copied().unwrap_or(self.stato[posto as usize])
    }
    fn imposta(&mut self, posto: u32, punto: usize, v: U<'a>) {
        if punto == 0 { self.stato[posto as usize] = v } else { _ = self.stato_vicino[punto - 1].insert(posto, v) }
    }
    /// Si arriva in fondo a una strada: i registri prendono il valore che le variabili hanno lì.
    fn salva(&self, caselle: &mut [Casella<'a>]) {
        for c in caselle {
            let ora = self.stato_di(c.posto, c.punto);
            if !ora.same(c.noto) && !ora.same(c.var.live()) {
                self.mettici(c.var, ora);
                c.cambia = true;
            }
        }
    }

    fn mettici(&self, r: Var<'a, u32>, v: U<'a>) {
        r.set(self.piatto.map_or(v, |c| c.sel(v, r.live())));
    }

    fn incornicia(&mut self, chi: Chi, caselle: Vec<Casella<'a>>) {
        let numero = self.molte_cornici;
        self.molte_cornici += 1;
        let (mut vera, bandiera) = if self.vero() { self.p.studio.cornici[numero] } else { (false, false) };
        let ciclo = matches!(chi, Chi::Ciclo(_));
        if ciclo {
            vera = true;
            // Un ciclo c'è sempre: chi ci passa attraverso ha bisogno della bandiera.
            if let Some(n) = &mut self.nota {
                n.salti.insert(numero);
            }
        }
        let bandiera = bandiera.then(|| self.g.var(false));
        if vera {
            self.g.open_loop();
        }
        if vera || !self.vero() {
            self.entra(if ciclo { None } else { Some(numero) });
        }
        self.cornici.push(Cornice { chi, numero, vera, bandiera, caselle, esito: 0, ritorno: Vec::new(), passate: BTreeSet::new(), uscito: false });
    }
    /// Fine di una cornice. `arriva`: qualcuno arriva fin qui senza saltare. Dà le sue caselle, e se qualcuno va avanti.
    fn scornicia(&mut self, arriva: bool) -> (Cornice<'a>, bool) {
        let mut c = self.cornici.pop().unwrap();
        if c.vera || !self.vero() {
            self.esce();
        }
        if c.vera {
            if !matches!(c.chi, Chi::Ciclo(_)) && arriva {
                self.salva(&mut c.caselle);
                self.g.stop_if(self.g.k(true));
            }
            self.g.close_loop();
            for k in &c.passate {
                if let Some(b) = self.cornici[*k].bandiera {
                    self.g.stop_if(b.live());
                }
            }
        }
        let va = c.uscito || arriva && !matches!(c.chi, Chi::Ciclo(_));
        (c, va)
    }

    fn salto(&mut self, s: Salto) -> Esito<()> {
        let g = self.g;
        let funzione = self.cornici.iter().rposition(|c| c.chi == Chi::Funzione).unwrap();
        let k = match s {
            Salto::Fuori(n) => self.cornici.iter().rposition(|c| c.chi == Chi::Ciclo(n) || c.chi == Chi::Scelta(n)),
            Salto::Avanti(n) => self.cornici.iter().rposition(|c| c.chi == Chi::Corpo(n)),
            Salto::Torna(v) => {
                self.torna(funzione, v)?;
                Some(funzione)
            }
            Salto::Butta => {
                self.scrivi_posto(0, g.k(!0u32));
                Some(0)
            }
        };
        let k = k.filter(|k| *k >= funzione || s == Salto::Butta).ok_or(Errore::Rotto("salto fuori dalla funzione"))?;
        let sopra: Vec<usize> = self.cornici[k + 1..].iter().map(|c| c.numero).collect();
        let numero = self.cornici[k].numero;
        if let Some(n) = &mut self.nota {
            n.salti.insert(numero);
            n.attraversa.push((numero, sopra));
        }
        let mut caselle = core::mem::take(&mut self.cornici[k].caselle);
        self.salva(&mut caselle);
        self.cornici[k].caselle = caselle;
        self.cornici[k].uscito = true;
        if let Some(b) = self.cornici[k].bandiera.filter(|_| self.cornici[k + 1..].iter().any(|c| c.vera)) {
            b.set(true);
        }
        self.cornici[k + 1..].iter_mut().filter(|c| c.vera).for_each(|c| _ = c.passate.insert(k));
        g.stop_if(g.k(true));
        Ok(())
    }
    /// Mette da parte il valore con cui una funzione torna.
    fn torna(&mut self, cornice: usize, v: u32) -> Esito<()> {
        let c = &self.cornici[cornice];
        let (esito, ritorno) = (c.esito, c.ritorno.clone());
        if !self.vero() && v != 0 {
            self.corrente = esito;
            self.numeri(v)?;
        }
        for (punto, var) in ritorno {
            self.punto = punto;
            let valori = self.numeri(v)?;
            var.iter().zip(valori).for_each(|(r, v)| r.set(v));
        }
        self.punto = 0;
        Ok(())
    }

    fn blocchi(&self) -> &'p [Blocco] {
        let k = self.p.alberi[self.funzioni.last().unwrap()].0;
        &self.p.m.funzioni[k].blocchi
    }

    fn lista(&mut self, nodi: &'p [Nodo]) -> Esito<bool> {
        for n in nodi {
            // Poche funzioni che si chiamano due volte l'una bastano a non finire mai.
            if self.g.full() || self.molte_cornici > 1 << 16 {
                return Err(Errore::Grande);
            }
            let arriva = match n {
                Nodo::Blocco(b) => {
                    let blocco = &self.blocchi()[*b];
                    let ciclo = matches!(blocco.fusione, crate::modulo::Fusione::Ciclo(..));
                    blocco.istr.iter().try_for_each(|x| self.istruzione(x, ciclo))?;
                    true
                }
                Nodo::Arco(da, a) => {
                    self.arco(*da, *a)?;
                    true
                }
                Nodo::Se { vero, dopo, si, no } => self.se(*vero, *dopo, si, no)?,
                Nodo::Ciclo { nome, dopo, corpo, seguito, .. } => self.ciclo(*nome, *dopo, corpo, seguito)?,
                Nodo::Scelta { nome, valore, dopo, casi } => self.scelta(*nome, *valore, *dopo, casi)?,
                Nodo::Salto(s) => {
                    self.salto(*s)?;
                    false
                }
            };
            if !arriva {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn se(&mut self, vero: u32, dopo: Option<usize>, si: &'p [Nodo], no: &'p [Nodo]) -> Esito<bool> {
        let vero = V::from_mask(self.uno(vero)?);
        if let Some(m) = dopo {
            self.dichiara(m)?;
        }
        let k = self.apri();
        let mut c = self.caselle(k);
        // Troppo in fondo non si aprono altri rami: si fanno tutte e due le strade, e vale ciò che scrive quella giusta.
        if self.piatto.is_some() || self.vero() && self.g.depth() + 4 >= DEPTH && self.dritti(si) && self.dritti(no) {
            let fuori = self.piatto;
            for (cond, strada) in [(vero, si), (!vero, no)] {
                self.piatto = Some(fuori.map_or(cond, |f| f & cond));
                self.braccio(strada, &mut c)?;
            }
            self.piatto = fuori;
            self.chiudi(c);
            return Ok(true);
        }
        let (cond, primo, altro) = if si.is_empty() { (!vero, no, si) } else { (vero, si, no) };
        self.g.open_if(cond);
        let mut arriva = self.braccio(primo, &mut c)?;
        if altro.is_empty() {
            arriva = true;
        } else {
            self.g.open_else();
            arriva |= self.braccio(altro, &mut c)?;
        }
        self.g.close_if();
        self.chiudi(c);
        Ok(arriva)
    }
    /// Si va dall'inizio alla fine senza cicli, salti, funzioni chiamate, vertici creati o fili che si aspettano.
    fn dritti(&self, nodi: &[Nodo]) -> bool {
        nodi.iter().all(|n| match n {
            Nodo::Blocco(b) => self.blocchi()[*b].istr.iter().all(|x| !matches!(x.op, 57 | 218..=221 | 224)),
            Nodo::Arco(..) => true,
            Nodo::Se { si, no, .. } => self.dritti(si) && self.dritti(no),
            _ => false,
        })
    }
    /// Una strada: comincia coi valori di prima.
    fn braccio(&mut self, nodi: &'p [Nodo], c: &mut [Casella<'a>]) -> Esito<bool> {
        c.iter().for_each(|c| self.imposta(c.posto, c.punto, c.noto));
        self.entra(None);
        let arriva = self.lista(nodi)?;
        if arriva {
            self.salva(c);
        }
        self.esce();
        Ok(arriva)
    }

    fn ciclo(&mut self, nome: u32, dopo: usize, corpo: &'p [Nodo], seguito: &'p [Nodo]) -> Esito<bool> {
        self.dichiara(dopo)?;
        let k = self.apri();
        let c = self.caselle(k);
        self.incornicia(Chi::Ciclo(nome), c);
        let mut c = core::mem::take(&mut self.cornici.last_mut().unwrap().caselle);
        for c in &mut c {
            // Una copia: alla fine del giro il registro cambia, e il valore di adesso può servire ancora.
            c.noto = c.var.get();
            self.imposta(c.posto, c.punto, c.noto);
        }
        self.cornici.last_mut().unwrap().caselle = c;

        // Al seguito si arriva anche saltando, e ognuno porta i suoi valori.
        let salta = self.nota.is_some() || self.p.studio.cornici[self.molte_cornici].0;
        if let (true, Some(Nodo::Blocco(b))) = (salta, seguito.first()) {
            self.dichiara(*b)?;
        }
        let k = self.apri();
        let c = if salta { self.caselle(k) } else { Vec::new() };
        self.incornicia(Chi::Corpo(nome), c);
        let arriva = self.lista(corpo)?;
        let (c, arriva) = self.scornicia(arriva);
        self.chiudi(c.caselle);
        if arriva && self.lista(seguito)? {
            let mut c = core::mem::take(&mut self.cornici.last_mut().unwrap().caselle);
            self.salva(&mut c);
            self.cornici.last_mut().unwrap().caselle = c;
        }
        let (mut c, arriva) = self.scornicia(true);
        c.caselle.iter_mut().for_each(|c| c.cambia = true);
        self.chiudi(c.caselle);
        Ok(arriva)
    }

    fn scelta(&mut self, nome: u32, valore: u32, dopo: usize, casi: &'p [Caso]) -> Esito<bool> {
        let g = self.g;
        let v = self.uno(valore)?;
        self.dichiara(dopo)?;
        // Dove si entra anche dal caso prima i valori di chi arriva da qui si mettono subito: chi cade ci scriverà sopra i suoi.
        let cade_qui = |k: usize| k > 0 && casi[k - 1].cade;
        for (k, c) in casi.iter().enumerate() {
            if let (true, Some(Nodo::Arco(da, a))) = (cade_qui(k), c.corpo.first()) {
                self.arco(*da, *a)?;
            }
        }
        let uguale = |q: &[u32]| q.iter().map(|k| v.eq(*k)).reduce(|a, b| a | b).unwrap_or(g.k(false));
        let nessuno = !casi.iter().map(|c| uguale(&c.quando)).reduce(|a, b| a | b).unwrap_or(g.k(false));
        let k = self.apri();
        let c = self.caselle(k);
        self.incornicia(Chi::Scelta(nome), c);
        let (mut cade, mut arriva) = (None::<Var<'a, bool>>, false);
        for (k, caso) in casi.iter().enumerate() {
            let mut c = core::mem::take(&mut self.cornici.last_mut().unwrap().caselle);
            let mut cond = uguale(&caso.quando);
            if caso.altrimenti {
                cond = if caso.quando.is_empty() { nessuno } else { cond | nessuno };
            }
            if let Some(cade) = cade {
                // Chi viene dal caso prima ha i suoi valori: stanno nei registri, come quelli di chi entra adesso.
                cond = cond | cade.live();
            }
            let cadra = caso.cade.then(|| g.var(false));
            g.open_if(cond);
            for c in &mut c {
                c.noto = if cade.is_some() { c.var.get() } else { c.prima };
                self.imposta(c.posto, c.punto, c.noto);
            }
            self.cornici.last_mut().unwrap().caselle = c;
            self.entra(None);
            let fatto = cade_qui(k) && matches!(caso.corpo.first(), Some(Nodo::Arco(..)));
            let va = self.lista(&caso.corpo[fatto as usize..])?;
            if va {
                let mut c = core::mem::take(&mut self.cornici.last_mut().unwrap().caselle);
                self.salva(&mut c);
                self.cornici.last_mut().unwrap().caselle = c;
                if let Some(c) = cadra {
                    c.set(true);
                }
            }
            self.esce();
            g.close_if();
            arriva |= va;
            cade = cadra;
        }
        // Un numero può non essere di nessun caso solo se manca quello per gli altri: SPIR-V lo vuole sempre.
        let mut c = core::mem::take(&mut self.cornici.last_mut().unwrap().caselle);
        for c in &mut c {
            c.noto = c.var.live();
            self.imposta(c.posto, c.punto, c.noto);
        }
        self.cornici.last_mut().unwrap().caselle = c;
        let (c, arriva) = self.scornicia(arriva);
        self.chiudi(c.caselle);
        Ok(arriva)
    }

    /// I valori scelti all'inizio di un blocco secondo da dove si viene.
    fn scelti(&self, blocco: usize) -> impl Iterator<Item = &'p Istr> {
        self.blocchi()[blocco].istr.iter().take_while(|x| x.op == 245)
    }
    fn dichiara(&mut self, blocco: usize) -> Esito<()> {
        for x in self.scelti(blocco) {
            let n = self.p.larghi(x.tipo)?;
            for punto in self.punti(x.id) {
                let var = (0..n).map(|_| self.g.var(0u32)).collect();
                self.phi.insert((x.id, punto), (*self.aperti.last().unwrap(), var));
            }
        }
        Ok(())
    }
    fn arco(&mut self, da: usize, a: usize) -> Esito<()> {
        let nome = self.blocchi()[da].nome;
        let mut nuovi = Vec::new();
        for x in self.scelti(a) {
            let v = self.p.m.di(x).chunks_exact(2).find(|c| c[1] == nome).ok_or(Errore::Rotto("arco senza valore"))?[0];
            for punto in self.punti(x.id) {
                (self.corrente, self.punto) = (x.id, punto);
                nuovi.push(((x.id, punto), self.numeri(v)?));
            }
            self.punto = 0;
        }
        for (chi, v) in nuovi {
            match self.phi.get(&chi).filter(|p| self.aperti.contains(&p.0)) {
                Some((_, var)) => var.iter().zip(v).for_each(|(r, v)| self.mettici(*r, v)),
                // Chi arriva per primo, e per forza: il registro nasce col suo valore.
                None => _ = self.phi.insert(chi, (*self.aperti.last().unwrap(), v.into_iter().map(|v| self.g.var(v)).collect())),
            }
        }
        Ok(())
    }

    /// Una funzione si copia dove la si chiama.
    fn chiama(&mut self, nome: u32, esito: u32, argomenti: Vec<[Option<Valore<'a>>; 4]>) -> Esito<()> {
        let p = self.p;
        if self.funzioni.contains(&nome) || self.funzioni.len() > 60 {
            return Err(Errore::Rotto("una funzione che chiama sé stessa"));
        }
        let (k, nodi) = p.alberi.get(&nome).filter(|a| !a.1.is_empty()).ok_or(ROTTO)?;
        let f = &p.m.funzioni[*k];
        if f.parametri.len() != argomenti.len() {
            return Err(Errore::Rotto("argomenti"));
        }
        self.funzioni.push(nome);
        for (&id, v) in f.parametri.iter().zip(argomenti) {
            for (punto, v) in v.into_iter().enumerate() {
                self.metti(id, punto, v)?;
            }
        }
        if let Some(fughe) = p.studio.fughe.get(&nome).filter(|_| self.vero()) {
            for &(id, n) in fughe {
                for punto in self.punti(id) {
                    let var = (0..n).map(|_| self.g.var(0u32)).collect();
                    self.fughe.insert((id, punto), var);
                }
            }
        }
        let k = self.apri();
        let vera = self.vero() && p.studio.cornici[self.molte_cornici].0;
        let (c, n) = (if vera { self.caselle(k) } else { Vec::new() }, p.larghi(f.ritorno)?);
        let ritorno: Vec<_> = if vera && n > 0 { self.punti(esito).map(|punto| (punto, (0..n).map(|_| self.g.var(0u32)).collect())).collect() } else { Vec::new() };
        self.incornicia(Chi::Funzione, c);
        let cornice = self.cornici.last_mut().unwrap();
        (cornice.esito, cornice.ritorno) = (esito, ritorno.clone());
        // Di solito si torna alla fine: lì non serve saltare.
        let (corpo, ultimo) = match nodi.split_last() {
            Some((Nodo::Salto(Salto::Torna(v)), prima)) => (prima, *v),
            _ => (&nodi[..], 0),
        };
        let arriva = self.lista(corpo)?;
        let mut valori: [Option<Valore<'a>>; 4] = Default::default();
        if n > 0 {
            if !arriva || ultimo == 0 {
                // In fondo non si arriva mai: il valore lo dà chi torna prima, se qualcuno torna.
                valori[0] = Some(Valore::Numeri(vec![self.g.k(0); n as usize]));
            } else if vera {
                self.torna(self.cornici.len() - 1, ultimo)?;
            } else {
                for punto in self.punti(esito) {
                    (self.corrente, self.punto, self.diverso) = (esito, punto, false);
                    let v = self.numeri(ultimo)?;
                    valori[punto] = (punto == 0 || self.diverso).then_some(Valore::Numeri(v));
                }
                self.punto = 0;
            }
        }
        let (c, _) = self.scornicia(arriva);
        self.chiudi(c.caselle);
        for (punto, var) in ritorno {
            valori[punto] = Some(Valore::Numeri(var.iter().map(|v| v.live()).collect()));
        }
        self.funzioni.pop();
        if n > 0 && esito != 0 {
            for (punto, v) in valori.into_iter().enumerate() {
                self.metti(esito, punto, v)?;
            }
        }
        Ok(())
    }
}
