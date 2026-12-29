//! Dai disegni ai lanci. Un [`Registro`] raccoglie i disegni e li divide in tratti; [`Motore`] ha le memorie di lavoro e i programmi
//! uguali per tutti, e manda i lanci a una scheda. Un registro non sa niente della scheda: si può mandare più volte.
use crate::immagini::blocchi;
use crate::miscela::Uscita;
use crate::programmi::{self as pr, Fase, Fila, Forma, Geometria, Linea, Modo, Salvati, Stampo, Tipo, SALVATE};
use alloc::{vec, vec::Vec};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Mem, Pipe, Point, Span, Work};
use haiku_gpu::typed::Shader;

/// Ciò che di un programma conta per chi divide i disegni.
#[derive(Clone, Copy)]
struct Tratti {
    /// Quante parole ha un angolo, e quante ne servono per una figura che entra.
    passo: u32,
    angoli: u32,
    crea: Option<Geometria>,
    uscite: usize,
    /// Quali valori scrive di ogni uscita, quattro bit l'una.
    maschere: u32,
    /// I suoi triangoli si colorano in ordine, mano a mano.
    ordine: bool,
    modo: Modo,
    /// Scrive in memoria: un pixel fuori dalla tela si noterebbe.
    scrive: bool,
    /// Quante parole di un vertice si salvano in ogni memoria, se si salva, e di che fila.
    salva: [[u32; SALVATE]; 2],
    /// Quale parola di una figura dice su che strato va, e quale in che riquadro (0 = nessuna).
    sceglie: [u32; 2],
}
/// Un programma dell'app, scritto nella nostra lingua.
pub struct Scritto {
    vertici: Shader,
    colori: Option<Shader>,
    /// Salva i vertici che ha creato un programma di geometria.
    copia: Option<Shader>,
    tratti: Tratti,
}
impl Scritto {
    /// Con un programma di geometria la forma di ciò che si disegna la dice lui.
    pub fn nuovo(app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Scritto {
        let crea = app.geometria();
        let modo = crea.map_or(modo, |e| Modo { forma: e.forma, vicini: false, ..modo });
        let ordine = uscite.iter().any(|u| u.miscela.is_some()) || app.scarta() || app.tardi() || modo.alfa || modo.esclusi != 0 || modo.linea.misurata() || modo.interi() && modo.lisci > 0;
        let maschere = uscite.iter().rev().fold(0, |m, u| m << 4 | u.maschera as u32 & 15);
        let colori = if ordine { Some(pr::mescola(app, uscite, modo)) } else { (maschere != 0).then(|| pr::colori(app, uscite, modo)) };
        let vertici = crea.map_or_else(|| pr::vertici(app, modo), |e| pr::geometria(app, modo, e));
        let copia = crea.filter(|_| modo.salva).map(|e| pr::copia(app, modo, e));
        let passo = pr::passo(app, modo);
        let sceglie = app.sceglie().map(|v| v.map_or(0, |v| 4 + v + if modo.ultimo && modo.forma == Forma::Linee { passo } else { 0 }));
        let Salvati { passi, file, .. } = app.salvati();
        let angoli = passo * modo.forma as u32 * crea.map_or(1, |e| e.posti() * e.file);
        let tratti = Tratti { passo, angoli, crea, uscite: uscite.len(), maschere, ordine, modo, scrive: app.scrive(), salva: [passi, file], sceglie };
        Scritto { vertici, colori, copia, tratti }
    }
    /// Colora in ordine: guarda lo stampo e conta i pixel da sé, e ne vuole una versione che lo sappia fare.
    pub fn ordine(&self) -> bool {
        self.tratti.ordine
    }
    pub fn traduci(&self, gpu: &mut dyn Gpu) -> Result<Programma, Error> {
        let mut p = Programma { vertici: pipeline(gpu, &self.vertici)?, colori: None, copia: None, tratti: self.tratti };
        let mut altri = || {
            p.colori = self.colori.as_ref().map(|c| pipeline(gpu, c)).transpose()?;
            p.copia = self.copia.as_ref().map(|c| pipeline(gpu, c)).transpose()?;
            Ok(())
        };
        match altri() {
            Ok(()) => Ok(p),
            Err(e) => {
                p.libera(gpu);
                Err(e)
            }
        }
    }
}
/// Lo stesso, tradotto per una scheda.
pub struct Programma {
    vertici: Pipe,
    /// Nessuno: scrive solo la profondità.
    colori: Option<Pipe>,
    copia: Option<Pipe>,
    tratti: Tratti,
}
impl Programma {
    pub fn nuovo(gpu: &mut dyn Gpu, app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Result<Programma, Error> {
        Scritto::nuovo(app, uscite, modo).traduci(gpu)
    }
    /// Vuole anche gli altri riquadri ([`Disegno::altri`])?
    pub fn riquadri(&self) -> bool {
        self.tratti.sceglie[1] != 0
    }
    /// Quanti campioni ha ogni pixel di ciò su cui sa disegnare, come in [`Tela::lisci`].
    pub fn lisci(&self) -> u8 {
        self.tratti.modo.lisci
    }
    /// Da chiamare quando la scheda ha finito di usarlo.
    pub fn libera(self, gpu: &mut dyn Gpu) {
        [Some(self.vertici), self.colori, self.copia].into_iter().flatten().for_each(|p| _ = gpu.drop_pipeline(p));
    }
}
fn pipeline(gpu: &mut dyn Gpu, s: &Shader) -> Result<Pipe, Error> {
    gpu.pipeline(s.code().map_err(|_| Error::Unsupported)?)
}

/// Dove si disegna: le immagini stanno nella memoria dell'app, a blocchi, dalla parola data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tela {
    pub larga: u32,
    pub alta: u32,
    /// Quante volte raddoppiano i campioni di un pixel ([`Modo::lisci`]): ognuno ha la sua immagine, una dopo l'altra.
    pub lisci: u8,
    pub colori: Vec<u32>,
    pub fondo: Option<u32>,
    /// Di quanti bit sono i passi della profondità ([`Modo::passi`]).
    pub passi: u8,
    /// Lo stampo: una parola per pixel.
    pub stampo: Option<u32>,
    /// Quanto sono grandi le immagini su cui si disegna ([`pr::FOGLI`]), se non quanto la tela.
    pub lati: [Option<[u32; 2]>; pr::FOGLI],
    /// Se sono tante, una sopra l'altra, quante: un programma può scegliere dove va ogni figura ([`Fase::sceglie`]), gli altri disegnano
    /// sulla prima. E quante parole dopo comincia la prossima di ogni colore, della profondità, dello stampo.
    pub strati: u32,
    pub passi_strati: [u32; 10],
}
/// Dove finisce ciò che si disegna.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Riquadro {
    /// Il rettangolo su cui finisce lo spazio dell'app (`x`, `y`, `larga`, `alta`, anche girato), fuori dal quale non si disegna, e le
    /// profondità del vicino e del lontano.
    pub dove: [f32; 4],
    pub limiti: [f32; 2],
    /// I pixel in cui si può disegnare: `x`, `y`, `larga`, `alta`.
    pub forbici: [u32; 4],
}

/// Quanti riquadri può avere un disegno.
pub const RIQUADRI: usize = 16;
/// Un disegno.
#[derive(Clone, Debug, Default)]
pub struct Disegno {
    /// Quanti vertici ha un'istanza, e come se ne fanno triangoli, linee o punti.
    pub vertici: u32,
    pub fila: Fila,
    /// Come si disegna un triangolo: pieno, solo coi lati (`Linee`) o solo cogli angoli (`Punti`).
    pub riempi: Forma,
    /// Quanto è larga una linea, o un punto. 0 = lo dice l'ultimo numero che dà il programma dei vertici.
    pub largo: f32,
    pub istanze: u32,
    pub prima_istanza: u32,
    /// Il primo vertice, o quanto si somma a ogni indice.
    pub vertice: i32,
    /// Da che byte cominciano gli indici, di quanti byte sono (1, 2 o 4), e quanti ce ne sono: chi va oltre trova zero. Una striscia può
    /// ripartire da capo, dopo un indice con tutti i bit accesi.
    pub indici: Option<[u32; 3]>,
    pub riparte: bool,
    /// Da che parola della memoria dell'app cominciano le costanti.
    pub costanti: u32,
    pub riquadro: Riquadro,
    /// Gli altri, per i programmi che scelgono quale ([`Programma::riquadri`]): al più [`RIQUADRI`] in tutto.
    pub altri: Vec<Riquadro>,
    /// [`pr::facce`].
    pub facce: u32,
    /// Passa se la profondità è minore (1), uguale (2), maggiore (4), o più casi insieme; e se la scrive.
    pub passa: u32,
    pub scrive: bool,
    /// Di quanto si sposta la profondità di un triangolo: in passi dell'immagine, per quanto è inclinato, e al più quanto (0 = quanto vuole).
    pub spinta: [f32; 3],
    /// La profondità si ferma ai suoi limiti. E chi ne esce non si taglia.
    pub ferma: bool,
    pub intera: bool,
    /// Il tratteggio di una linea, per i programmi che lo fanno: sedici bit, e nei 16 alti quanti pixel dura ognuno.
    pub tratti: u32,
    /// Lo stampo di chi si vede davanti e di chi si vede da dietro.
    pub stampo: Option<[Stampo; 2]>,
    /// Il colore fisso delle mescolanze.
    pub fisso: [f32; 4],
    /// Un numero che arriva al programma dei vertici.
    pub numero: u32,
}

/// Dove si salvano i vertici ([`Modo::salva`]) e si contano le figure di ogni fila ([`Geometria::file`]): parole della memoria dell'app,
/// come le vuole [`pr::figure`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Salva {
    pub memorie: Option<u32>,
    pub salvate: [Option<u32>; SALVATE],
    pub uscite: [Option<u32>; SALVATE],
}

impl Salva {
    /// I parametri di [`pr::figure`], da quelli che cambiano: quante figure al più ha un'istanza, le istanze, dove sono i segni, l'ultimo
    /// indice, quanti ne servono prima, dove si lascia ciò che serve a chi salva.
    fn parametri(self, p: &Programma, fila: u32, [figure, istanze, segni, ultimo, servono, dove]: [u32; 6]) -> [u32; 14] {
        let [memorie, salvate, uscite] = [self.memorie, self.salvate[fila as usize], self.uscite[fila as usize]].map(|d| d.unwrap_or(!0));
        let [passi, file] = p.tratti.salva;
        let [a, b, c, d] = [0, 1, 2, 3].map(|k| if file[k] == fila { passi[k] } else { 0 });
        [figure, istanze, p.tratti.modo.forma as u32, segni, ultimo, servono, dove, memorie, salvate, uscite, a, b, c, d]
    }
}

/// Le memorie di un lancio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zona {
    App,
    Disegni,
    Angoli,
    Pronti,
    Maschere,
    Chi,
    Riprese,
}
const ZONE: usize = 6;

/// Un programma uguale per tutti, o uno dell'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quale {
    Riparte,
    Riprese,
    Figure { create: bool },
    Prepara { sottili: Option<Linea>, lisci: bool, sceglie: bool },
    Affina { lisci: bool },
    Strada { gradini: bool },
    Vede(Modo),
    Suo(Pipe),
}
impl Quale {
    fn programma(self) -> Option<Shader> {
        Some(match self {
            Quale::Riparte => pr::riparte(),
            Quale::Riprese => pr::riprese(),
            Quale::Figure { create } => pr::figure(create),
            Quale::Prepara { sottili, lisci, sceglie } => pr::triangoli(sottili, lisci, sceglie),
            Quale::Affina { lisci } => pr::affina(lisci),
            Quale::Strada { gradini } => pr::strada(gradini),
            Quale::Vede(m) => pr::visibile(m),
            Quale::Suo(_) => return None,
        })
    }
}

#[derive(Clone, Debug)]
enum Passo {
    Azzera(u32),
    /// `conto`: dove le maschere dicono quanti blocchi lanciare davvero.
    Lancia { quale: Quale, params: Vec<u32>, zone: &'static [Zona], fili: u32, conto: Option<u32> },
    Aspetta,
}

/// Quanto può essere grande un tratto: di più va più in fretta, di meno occupa meno memoria.
#[derive(Clone, Copy, Debug)]
pub struct Misure {
    pub triangoli: u32,
    /// Parole per i vertici già calcolati.
    pub angoli: u32,
    /// Pezzi per gli elenchi dei triangoli di ogni tessera ([`pr::PEZZO`]). Se non bastano si va più piano.
    pub pezzi: u32,
}
impl Default for Misure {
    fn default() -> Self {
        Misure { triangoli: pr::TRATTO, angoli: 4 << 20, pezzi: PEZZI }
    }
}

/// Un pezzo di disegno: il programma dei vertici, dove sono le sue parole, quanti fili ha, quante figure e quanti triangoli.
struct Pezzo {
    passata: usize,
    vertici: Pipe,
    dove: u32,
    fili: u32,
    figure: u32,
    triangoli: u32,
    /// Niente, se dove si disegna non c'è nemmeno un pixel. E se dice lui su quale strato: gli altri vanno sul primo.
    prepara: Option<Quale>,
    strati: bool,
    /// Una striscia a tratti: quante linee ha un'istanza, e dove si lascia la strada fatta al pezzo dopo ([`pr::strada`]).
    strada: Option<[u32; 2]>,
    /// Dopo un programma di geometria: i parametri di [`pr::figure`] per ogni fila, se serve sapere quante figure sono uscite, e chi le
    /// salva.
    create: Vec<[u32; 14]>,
    copia: Option<Pipe>,
}
/// Disegni di fila che si colorano insieme: tutti opachi, o in ordine con un programma solo.
struct Passata {
    programmi: Vec<Option<Pipe>>,
    maschere: u32,
    ordine: bool,
    stampo: bool,
    strati: bool,
    fisso: [f32; 4],
    conta: Option<u32>,
    /// Il suo primo triangolo.
    da: u32,
}
/// Quante ne può avere un tratto.
const PASSATE: u32 = 512;
/// Quante parole possono prendere al più, in un tratto, le maschere delle tessere, e le file di blocchi delle passate; e i pezzi di elenco.
const LAVORO: u32 = 8 << 20;
const PEZZI: u32 = (4 << 20) / pr::PEZZO;
/// I disegni di un tratto ancora aperto: i vertici e i triangoli si calcolano tutti insieme, poi viene una passata dopo l'altra.
#[derive(Default)]
struct Tratto {
    pezzi: Vec<Pezzo>,
    passate: Vec<Passata>,
    triangoli: u32,
    angoli: u32,
}

/// I disegni di una tela, già divisi in lanci.
pub struct Registro {
    tela: Tela,
    misure: Misure,
    disegni: Vec<u32>,
    passi: Vec<Passo>,
    /// Quante parole servono di ogni memoria di lavoro.
    parole: [u32; ZONE],
    tratto: Tratto,
    conta: Option<u32>,
    salva: Salva,
    /// Le strisce che ripartono, da guardare prima dei vertici: i parametri di [`pr::riparte`], e dall'ultimo quelli di [`pr::riprese`].
    riprese: Vec<[u32; 7]>,
    /// I parametri di [`pr::figure`], un disegno dopo l'altro.
    figure: Vec<[u32; 14]>,
}

impl Registro {
    pub fn nuovo(tela: Tela, misure: Misure) -> Registro {
        let fogli = tela.lati.map(|l| {
            let [larga, alta] = l.unwrap_or([tela.larga, tela.alta]);
            let (largo, alto) = blocchi(larga, alta);
            largo | alto << 16
        });
        Registro { tela, misure, disegni: fogli.to_vec(), passi: Vec::new(), parole: [0; ZONE], tratto: Tratto::default(), conta: None, salva: Salva::default(), riprese: Vec::new(), figure: Vec::new() }
    }
    fn largo(&self) -> u32 {
        self.tela.larga.div_ceil(8).max(2)
    }
    /// Quante tessere ha una riga, e quante sono.
    fn tessere(&self) -> (u32, u32) {
        let riga = self.largo().div_ceil(8);
        (riga, riga * self.tela.alta.div_ceil(64))
    }

    /// Da qui in poi i pixel che passano si aggiungono a quella parola della memoria dell'app.
    pub fn conta(&mut self, dove: Option<u32>) {
        self.conta = dove;
    }

    /// Da qui in poi i vertici si salvano lì, coi programmi che lo fanno, e lì si contano le figure.
    pub fn salva(&mut self, salva: Salva) {
        self.salva = salva;
    }

    /// Parole nuove nella memoria dei segni, che restano fino in fondo.
    fn segni(&mut self, quante: u32) -> u32 {
        let segni = &mut self.parole[Zona::Riprese as usize - 1];
        *segni += quante;
        *segni - quante
    }

    pub fn disegna(&mut self, p: &Programma, d: &Disegno) {
        let riparte = d.indici.filter(|_| d.riparte && d.fila.lega());
        let figure = d.fila.figure(d.vertici, riparte.is_some());
        let (mut fatte, tutte) = (0u64, figure as u64 * d.istanze as u64);
        let (forma, crea, servono) = (p.tratti.modo.forma, p.tratti.crea, d.fila.vertici() - 1);
        debug_assert!(crea.is_some() || (forma, p.tratti.modo.vicini) == (d.fila.forma(), d.fila.vertici() > 3));
        if tutte == 0 {
            return;
        }
        // Di quanti triangoli è fatta una figura.
        let triangoli = crea.map_or(1, |e| e.posti()) * match (forma, d.riempi) {
            (Forma::Triangoli, Forma::Triangoli) => 1,
            (Forma::Triangoli, _) => 6,
            _ => 2,
        };
        let mut riprese = !0;
        if let Some([da, larghi, quanti]) = riparte {
            let gruppi = d.vertici.div_ceil(64);
            riprese = self.segni(gruppi * 4);
            self.riprese.push([da, larghi, quanti, d.vertici, riprese, gruppi, servono]);
        }
        let mut salva = !0;
        if self.salva != Salva::default() && crea.is_none() {
            salva = self.segni(pr::LASCIATE);
            self.figure.push(self.salva.parametri(p, 0, [figure, d.istanze, riprese, d.vertici - 1, servono, salva]));
        }
        debug_assert!(!p.tratti.modo.salva || self.salva.memorie.is_some());
        // Le linee di una striscia a tratti continuano il tratteggio di quella prima, anche se si disegna un pezzo per volta.
        let strada = (p.tratti.modo.linea.tratti && forma == Forma::Linee && (crea.is_some() || d.fila.lega())).then(|| [if crea.is_some() { 0 } else { figure }, self.segni(1)]);
        let tessere = self.tessere().1;
        let (al_piu, passate) = (self.misure.triangoli.min((LAVORO / tessere).max(2) * 32 - 32), (LAVORO / (tessere * 2 * pr::BLOCCO)).clamp(1, PASSATE));
        while fatte < tutte {
            let t = &self.tratto;
            // Dove si colora solo chi si vede alla fine, tutti devono scrivere gli stessi valori: gli altri resterebbero di chi c'era prima.
            let come = |u: &Passata| if p.tratti.ordine { u.programmi[0] == p.colori && u.fisso == d.fisso } else { u.maschere == p.tratti.maschere };
            let nuova = !t.passate.last().is_some_and(|u| u.ordine == p.tratti.ordine && u.conta == self.conta && come(u));
            let posto = (al_piu.saturating_sub(t.triangoli) / triangoli).min(self.misure.angoli.saturating_sub(t.angoli) / p.tratti.angoli);
            // In un tratto vuoto almeno una ci sta sempre.
            let posto = if t.pezzi.is_empty() { posto.max(1) } else { posto };
            // Il numero di un disegno sta in 16 bit.
            let pieno = t.pezzi.first().is_some_and(|q| self.disegni.len() - q.dove as usize > ((1 << 16) - RIQUADRI) * pr::DISEGNO as usize);
            if posto == 0 || pieno || nuova && t.passate.len() as u32 == passate {
                self.chiudi();
                continue;
            }
            if nuova {
                let p = &p.tratti;
                self.tratto.passate.push(Passata { programmi: vec![], maschere: p.maschere, ordine: p.ordine, stampo: false, strati: false, fisso: d.fisso, conta: self.conta, da: t.triangoli });
            }
            // L'angolo da cui si comincia sta in una parola: di istanze ne salta quante bastano.
            let salta = fatte / figure as u64;
            let da = (fatte - salta * figure as u64) as u32;
            let quante = (tutte - fatte).min(posto as u64).min((u32::MAX / 3 - da) as u64) as u32;
            self.aggiungi(p, d, [figure, salta as u32, da, quante, triangoli, riprese, salva], strada);
            fatte += quante as u64;
        }
    }

    /// Le parole di un riquadro, da [`pr::VISTA`] e da [`pr::FORBICI`], [`pr::TAGLIO`] se il suo rettangolo finisce a metà di un blocco, e
    /// se non ha nemmeno un pixel.
    fn riquadro(&self, v: &Riquadro, preciso: bool) -> ([u32; 8], [u32; 2], u32, bool) {
        let ([x, y, w, h], [a, b]) = (v.dove, v.limiti);
        let vista = [w / 2.0, h / 2.0, b - a, x + w / 2.0, y + h / 2.0, a, a.min(b), a.max(b)].map(f32::to_bits);
        // Se le immagini finiscono con la tela si può colorare fin dove arrivano i loro blocchi: lì il bordo non si guarda pixel per pixel,
        // se nessuno se ne accorge.
        let lato = |k: usize, tutta: u32| {
            // Fuori da lì non si disegna: il primo pixel col centro dentro, e il primo che è già oltre.
            let pixel = |v: f32| ((v.clamp(0.0, 32767.0) * 256.0 + 0.5) as u32 + 127) >> 8;
            let (a, b) = (v.dove[k], v.dove[k] + v.dove[k + 2]);
            let da = v.forbici[k].max(pixel(a.min(b)));
            let fine = v.forbici[k].saturating_add(v.forbici[k + 2]).min(pixel(a.max(b))).min(tutta);
            (da.min(0x7FFF), if fine == tutta && !preciso && self.tela.lati.iter().flatten().all(|l| l[k] == tutta) { tutta.next_multiple_of(8) } else { fine })
        };
        let ((x0, x1), (y0, y1)) = (lato(0, self.tela.larga), lato(1, self.tela.alta));
        // Vuoto: un rettangolo che finisce prima di cominciare.
        let (ultimo_x, ultimo_y) = (x1.saturating_sub(1), y1.saturating_sub(1));
        let vuoto = x0 >= x1 || y0 >= y1;
        let taglio = if (x0 | x1 | y0 | y1) % 8 != 0 { pr::TAGLIO } else { 0 };
        (vista, [if vuoto { 0x7FFF_7FFF } else { x0 | y0 << 16 }, ultimo_x | ultimo_y << 16 | pr::G], taglio, vuoto)
    }

    fn aggiungi(&mut self, p: &Programma, d: &Disegno, [figure, salta, da, quante, triangoli, riprese, salva]: [u32; 7], strada: Option<[u32; 2]>) {
        let (passo, forma, crea) = (p.tratti.passo, p.tratti.modo.forma, p.tratti.crea);
        // Un filo per angolo, o per figura che entra in un programma di geometria.
        let (per, escono, triangoli) = (if crea.is_some() { 1 } else { forma as u32 }, quante * crea.map_or(1, |e| e.posti()), quante * triangoli);
        let riempi = if forma == Forma::Triangoli { d.riempi } else { forma };
        let suoi = strada.map_or(!0, |_| self.segni(escono));
        let (mut create, mut conti, mut salva) = (Vec::new(), !0, salva);
        if let Some(e) = crea.filter(|_| self.salva != Salva::default()) {
            (conti, salva) = (self.segni((quante + 1) * e.file), self.segni(pr::LASCIATE * e.file));
            create.extend((0..e.file).map(|k| self.salva.parametri(p, e.fila(k), [quante, 1, conti + (quante + 1) * k, 0, 0, salva + pr::LASCIATE * k])));
        }
        let preciso = p.tratti.scrive || self.conta.is_some();
        let (vista, forbici, taglio, mut vuoti) = self.riquadro(&d.riquadro, preciso);
        let altri = if p.riquadri() { &d.altri[..] } else { &[] };
        debug_assert!(altri.len() < RIQUADRI);
        let t = &mut self.tratto;
        let passata = t.passate.len() - 1;
        let programmi = &mut t.passate[passata].programmi;
        let numero = programmi.iter().position(|c| *c == p.colori).unwrap_or(programmi.len());
        if numero == programmi.len() {
            programmi.push(p.colori);
        }
        let dove = self.disegni.len();
        let primo = t.pezzi.first().map_or(dove as u32, |p| p.dove);
        self.disegni.resize(dove + pr::DISEGNO as usize, 0);
        let parole = &mut self.disegni[dove..];
        let mut metti = |k: u32, v: &[u32]| parole[k as usize..][..v.len()].copy_from_slice(v);
        metti(pr::TRIANGOLI, &[triangoli, passo, t.angoli, t.triangoli]);
        let tira = if riempi == Forma::Linee { pr::TIRA } else { 0 };
        metti(pr::VERTICI, &[quante * per, forma as u32 | tira, d.largo.to_bits(), riprese]);
        metti(pr::TRATTI, &[d.tratti, suoi]);
        metti(pr::VISTA, &vista);
        metti(pr::FORBICI, &forbici);
        let passa = if self.tela.fondo.is_some() { d.passa << pr::PASSA | if d.scrive { pr::SCRIVE } else { 0 } } else { 7 << pr::PASSA };
        let ([passi, inclinato, tetto], se) = (d.spinta, |c: bool, segno: u32| if c { segno } else { 0 });
        let stampo = d.stampo.filter(|_| self.tela.stampo.is_some());
        let altro = se(stampo.is_some(), pr::STAMPA) | se(d.ferma, pr::FERMA) | se(d.intera, pr::INTERA) | se(forma == Forma::Triangoli && [passi, inclinato] != [0.0; 2], pr::SPINGE);
        metti(pr::FACCE, &[d.facce, (dove as u32 - primo) / pr::DISEGNO | passa | taglio | altro, (numero as u32 + 1) << 16, d.costanti]);
        metti(pr::STAMPI, stampo.map(|s| s.map(|s| s.parole())).unwrap_or_default().as_flattened());
        // Fra gli interi i passi sono tutti uguali, nei float dipende da quanto si è lontani.
        let passi = if self.tela.passi > 0 { [passi / (1u32 << self.tela.passi) as f32, 0.0] } else { [0.0, passi] };
        let (meno, piu) = (if tetto < 0.0 { tetto } else { f32::NEG_INFINITY }, if tetto > 0.0 { tetto } else { f32::INFINITY });
        metti(pr::SPINTA, &[passi[0], passi[1], inclinato, meno, piu].map(f32::to_bits));
        let [indici, larghi, quanti] = d.indici.unwrap_or_default();
        metti(pr::ISTANZA, &[figure * per, d.prima_istanza + salta, d.vertice as u32, indici, larghi, da * per, d.fila as u32, d.numero]);
        metti(pr::QUANTI, &[quanti, salva, salta, conti]);
        let [strato, quale] = p.tratti.sceglie;
        // Se lo strato è uno solo vanno tutte lì.
        metti(pr::STRATO, &[if self.tela.strati > 1 { strato } else { 0 }, quale]);
        metti(pr::RIQUADRI, &[1 + altri.len() as u32]);
        for (k, v) in (1..).zip(altri) {
            let (vista, forbici, taglio, vuoto) = self.riquadro(v, preciso);
            self.disegni.extend_from_within(dove..dove + pr::DISEGNO as usize);
            let sue = &mut self.disegni[dove + k * pr::DISEGNO as usize..];
            sue[pr::VISTA as usize..][..8].copy_from_slice(&vista);
            sue[pr::FORBICI as usize..][..2].copy_from_slice(&forbici);
            sue[pr::SEGNI as usize] = (sue[pr::SEGNI as usize] & !pr::TAGLIO | taglio) + k as u32;
            vuoti &= vuoto;
        }
        debug_assert!(!p.tratti.ordine || p.tratti.modo.stampo >= stampo.is_some() && p.tratti.modo.conta == self.conta.is_some());
        debug_assert_eq!(p.tratti.modo.lisci, self.tela.lisci);
        let t = &mut self.tratto;
        let sottili = (riempi != Forma::Triangoli).then_some(p.tratti.modo.linea);
        let prepara = (!vuoti).then_some(Quale::Prepara { sottili, lisci: self.tela.lisci > 0, sceglie: p.tratti.sceglie != [0; 2] });
        let strati = p.tratti.sceglie[0] != 0;
        t.passate[passata].stampo |= stampo.is_some();
        t.passate[passata].strati |= strati;
        t.pezzi.push(Pezzo { passata, vertici: p.vertici, dove: dove as u32, fili: quante * per, figure: escono, triangoli, prepara, strati, strada, create, copia: p.copia });
        t.triangoli += triangoli;
        t.angoli += quante * p.tratti.angoli;
        debug_assert!(p.tratti.uscite <= self.tela.colori.len());
    }
    /// Chiude il tratto: da qui in poi chi disegna vede ciò che è stato disegnato prima.
    pub fn chiudi(&mut self) {
        use Zona::*;
        if self.tratto.pezzi.is_empty() {
            return;
        }
        let t = core::mem::take(&mut self.tratto);
        let ((riga, tessere), passate) = (self.tessere(), t.passate.len() as u32);
        let passo = 1 + t.triangoli.div_ceil(32);
        // Prima quanti pezzi di elenco si prendono; poi ciò che ogni passata conta, a multipli di 32 byte: le tessere, i blocchi, quali
        // tessere ci sono già. Poi le maschere. Fin qui si comincia da zero.
        let conto = (16 + tessere.div_ceil(32)).next_multiple_of(8);
        let base = 8 + passate * conto;
        // Poi le file di tessere, quelle di blocchi, e gli elenchi.
        let file = base + tessere * passo;
        let blocchi = file + passate * tessere;
        let primo = (blocchi + passate * tessere * 2 * pr::BLOCCO).div_ceil(pr::PEZZO);
        let quanti = |k: usize| t.passate.get(k + 1).map_or(t.triangoli, |p| p.da) - t.passate[k].da;
        let pezzi = (0..t.passate.len()).map(|k| tessere * quanti(k).div_ceil(32)).fold(0, u32::saturating_add).min(self.misure.pezzi);
        let pixel = tessere * 64 * 64;
        let servono = [self.disegni.len() as u32, t.angoli, t.triangoli * pr::TRI, (primo + pezzi) * pr::PEZZO, pixel << self.tela.lisci];
        self.parole.iter_mut().zip(servono).for_each(|(a, b)| *a = b.max(*a));

        let riprese = core::mem::take(&mut self.riprese);
        if !riprese.is_empty() {
            self.passi.extend(riprese.iter().map(|r| lancia(Quale::Riparte, r[..5].to_vec(), &[App, Riprese], r[3])));
            self.passi.push(Passo::Aspetta);
            self.passi.extend(riprese.iter().map(|r| lancia(Quale::Riprese, r[4..].to_vec(), &[Riprese], 1)));
            self.passi.push(Passo::Aspetta);
        }
        for f in core::mem::take(&mut self.figure) {
            self.passi.extend([lancia(Quale::Figure { create: false }, f.to_vec(), &[App, Riprese], 1), Passo::Aspetta]);
        }
        self.passi.extend(t.pezzi.iter().map(|p| lancia(Quale::Suo(p.vertici), vec![p.dove], &[App, Disegni, Angoli, App, Riprese], p.fili)));
        if t.pezzi.iter().any(|p| !p.create.is_empty()) {
            self.passi.push(Passo::Aspetta);
            for conta in t.pezzi.iter().flat_map(|p| &p.create) {
                self.passi.extend([lancia(Quale::Figure { create: true }, conta.to_vec(), &[App, Riprese], 1), Passo::Aspetta]);
            }
            let copia = |p: &Pezzo| Some(lancia(Quale::Suo(p.copia?), vec![p.dove], &[Disegni, Angoli, App, Riprese], p.figure * p.create.len() as u32));
            self.passi.extend(t.pezzi.iter().filter_map(copia));
        }
        if t.pezzi.iter().all(|p| p.prepara.is_none()) {
            return self.passi.push(Passo::Aspetta);
        }
        if t.pezzi.iter().any(|p| p.strada.is_some()) {
            self.passi.push(Passo::Aspetta);
        }
        for (p, suoi) in t.pezzi.iter().filter_map(|p| Some((p, p.strada?))) {
            let gradini = matches!(p.prepara, Some(Quale::Prepara { sottili: Some(Linea { tipo: Tipo::Gradini, .. }), .. }));
            let params = vec![p.dove, p.figure, suoi[0], suoi[1]];
            self.passi.push(lancia(Quale::Strada { gradini }, params, &[Disegni, Angoli, Riprese], 1));
        }
        // Uno strato per volta: tutti guardano le figure, e tengono le loro.
        let strati = if t.passate.iter().any(|p| p.strati) { self.tela.strati.max(1) } else { 1 };
        for strato in 0..strati {
            self.passi.extend([Passo::Azzera(file), Passo::Aspetta]);
            let conti = |k: usize| 8 + k as u32 * conto;
            for (p, prepara) in t.pezzi.iter().filter(|p| p.strati || strato == 0).filter_map(|p| Some((p, p.prepara?))) {
                let k = p.passata;
                self.passi.push(lancia(prepara, vec![p.dove, riga, passo, strato, base, conti(k), conti(k) + 16, file + k as u32 * tessere], &[Disegni, Angoli, Pronti, Maschere, Riprese], p.triangoli));
            }
            self.passi.push(Passo::Aspetta);
            let sue = || t.passate.iter().enumerate().filter(|(_, p)| p.strati || strato == 0);
            for (k, p) in sue() {
                let n = k as u32 * tessere;
                let params = vec![base, riga, passo, conti(k), file + n, conti(k) + 8, blocchi + n * 2 * pr::BLOCCO, p.da, p.da + quanti(k), primo, pezzi];
                self.passi.push(Passo::Lancia { quale: Quale::Affina { lisci: self.tela.lisci > 0 }, params, zone: &[Pronti, Maschere, Maschere], fili: tessere * pr::BLOCCO, conto: Some(conti(k)) });
            }
            self.passi.push(Passo::Aspetta);
            let qui = |k: usize, da: u32| da + strato * self.tela.passi_strati[k];
            let [fondo, stampo] = [(8, self.tela.fondo), (9, self.tela.stampo)].map(|(k, d)| d.map_or(!0, |d| qui(k, d)));
            let colori: [u32; 8] = core::array::from_fn(|k| self.tela.colori.get(k).map_or(0, |d| qui(k, *d)));
            for (k, p) in sue() {
                let dove = blocchi + k as u32 * tessere * 2 * pr::BLOCCO;
                let mut params = vec![base, riga, passo, conti(k) + 8, dove, p.da, p.da + quanti(k), fondo, stampo, p.conta.unwrap_or(!0), pixel, t.pezzi[0].dove];
                debug_assert_eq!(params.len(), pr::PASSATA);
                let passa = |quale, params: Vec<u32>, zone| Passo::Lancia { quale, params, zone, fili: pixel, conto: Some(conti(k) + 8) };
                if !p.ordine {
                    let modo = Modo { stampo: p.stampo, passi: self.tela.passi, conta: p.conta.is_some(), lisci: self.tela.lisci, ..Modo::default() };
                    self.passi.extend([passa(Quale::Vede(modo), params.clone(), &[Pronti, Maschere, Chi, App, Disegni]), Passo::Aspetta]);
                }
                params.push(0);
                params.extend(colori);
                params.extend(p.fisso.map(f32::to_bits));
                let zone: &'static [Zona] = if p.ordine { &[App, Disegni, Pronti, Angoli, Maschere, App] } else { &[App, Disegni, Pronti, Angoli, Chi, App, Maschere] };
                for (n, p) in (1..).zip(&p.programmi).filter_map(|(n, p)| Some((n, (*p)?))) {
                    params[pr::PASSATA] = n;
                    self.passi.push(passa(Quale::Suo(p), params.clone(), zone));
                }
                self.passi.push(Passo::Aspetta);
            }
        }
    }
}
fn lancia(quale: Quale, params: Vec<u32>, zone: &'static [Zona], fili: u32) -> Passo {
    Passo::Lancia { quale, params, zone, fili, conto: None }
}

/// Le memorie di lavoro su una scheda, e i programmi uguali per tutti, che nascono quando servono.
#[derive(Default)]
pub struct Motore {
    fatti: Vec<(Quale, Pipe)>,
    /// Memoria e parole, nell'ordine di [`Zona`] dopo quella dell'app.
    zone: [Option<(Mem, u32)>; ZONE],
}
impl Motore {
    /// Da chiamare quando la scheda ha finito.
    pub fn libera(self, gpu: &mut dyn Gpu) {
        self.fatti.into_iter().for_each(|p| _ = gpu.drop_pipeline(p.1));
        self.zone.into_iter().flatten().for_each(|z| _ = gpu.free(z.0));
    }

    /// Manda un registro, già chiuso. La scheda deve aver finito quello di prima: le memorie di lavoro sono le stesse.
    pub fn manda(&mut self, gpu: &mut dyn Gpu, r: &Registro, app: Span, coda: usize, aspetta: &[Point], segnala: Point) -> Result<(), Error> {
        for (k, (z, &n)) in self.zone.iter_mut().zip(&r.parole).enumerate() {
            if z.is_none_or(|z| z.1 < n) {
                if let Some(z) = z.take() {
                    gpu.free(z.0)?;
                }
                let n = n.next_power_of_two().max(1024);
                *z = Some((gpu.alloc(n as u64 * 4, if k == 0 { Heap::Shared } else { Heap::Local })?, n));
            }
        }
        for p in &r.passi {
            let Passo::Lancia { quale, .. } = p else { continue };
            if self.fatti.iter().all(|f| f.0 != *quale) {
                if let Some(s) = quale.programma() {
                    self.fatti.push((*quale, pipeline(gpu, &s)?));
                }
            }
        }
        let zona = |z: Zona| match z {
            Zona::App => app,
            _ => self.zone[z as usize - 1].map(|(mem, n)| Span { mem, off: 0, len: n as u64 * 4 }).unwrap_or(app),
        };
        let disegni = gpu.map(zona(Zona::Disegni).mem).ok_or(Error::Unsupported)?;
        disegni.chunks_exact_mut(4).zip(&r.disegni).for_each(|(b, v)| b.copy_from_slice(&v.to_le_bytes()));
        let bufs: Vec<Vec<Span>> = r.passi.iter().map(|p| if let Passo::Lancia { zone, .. } = p { zone.iter().map(|z| zona(*z)).collect() } else { Vec::new() }).collect();
        let tutto = Work::COMPUTE.or(Work::COPY);
        let cmd: Vec<Cmd> = r
            .passi
            .iter()
            .zip(&bufs)
            .map(|(p, bufs)| match p {
                Passo::Azzera(n) => Ok(Cmd::Fill { dst: Span { len: *n as u64 * 4, ..zona(Zona::Maschere) }, value: 0 }),
                Passo::Aspetta => Ok(Cmd::Barrier { after: tutto, before: tutto }),
                Passo::Lancia { quale, params, fili, conto, .. } => {
                    let pipe = match quale {
                        Quale::Suo(p) => *p,
                        _ => self.fatti.iter().find(|f| f.0 == *quale).ok_or(Error::Unsupported)?.1,
                    };
                    Ok(match conto {
                        Some(da) => Cmd::DispatchUpTo { pipe, params, bufs, threads: *fili, count: Span { off: *da as u64 * 4, len: 12, ..zona(Zona::Maschere) } },
                        None => Cmd::Dispatch { pipe, params, bufs, first: 0, threads: *fili },
                    })
                }
            })
            .collect::<Result<_, Error>>()?;
        gpu.submit(coda, &cmd, aspetta, segnala)
    }
}
