//! Dai disegni ai lanci. Un [`Registro`] raccoglie i disegni e li divide in tratti; [`Motore`] ha le memorie di lavoro e i programmi
//! uguali per tutti, e manda i lanci a una scheda. Un registro non sa niente della scheda: si può mandare più volte.
use crate::immagini::blocchi;
use crate::miscela::Uscita;
use crate::programmi::{self as pr, Fase, Fila, Forma, Linea, Modo, Stampo, Tipo, SALVATE};
use alloc::{vec, vec::Vec};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Mem, Pipe, Point, Span, Work};
use haiku_gpu::typed::Shader;

/// Ciò che di un programma conta per chi divide i disegni.
#[derive(Clone, Copy)]
struct Tratti {
    valori: u32,
    uscite: usize,
    /// Quali valori scrive di ogni uscita, quattro bit l'una.
    maschere: u32,
    /// I suoi triangoli si colorano in ordine, mano a mano.
    ordine: bool,
    modo: Modo,
    /// Scrive in memoria: un pixel fuori dalla tela si noterebbe.
    scrive: bool,
    /// Quante parole di un vertice si salvano in ogni memoria, se si salva.
    salva: [u32; SALVATE],
}
/// Un programma dell'app, scritto nella nostra lingua.
pub struct Scritto {
    vertici: Shader,
    colori: Option<Shader>,
    tratti: Tratti,
}
impl Scritto {
    pub fn nuovo(app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Scritto {
        let ordine = uscite.iter().any(|u| u.miscela.is_some()) || app.scarta() || app.tardi() || modo.alfa || modo.esclusi != 0 || modo.linea.misurata() || modo.interi() && modo.lisci > 0;
        let maschere = uscite.iter().rev().fold(0, |m, u| m << 4 | u.maschera as u32 & 15);
        let colori = if ordine { Some(pr::mescola(app, uscite, modo)) } else { (maschere != 0).then(|| pr::colori(app, uscite, modo)) };
        Scritto { vertici: pr::vertici(app, modo), colori, tratti: Tratti { valori: app.valori(), uscite: uscite.len(), maschere, ordine, modo, scrive: app.scrive(), salva: app.salvati().passi } }
    }
    /// Colora in ordine: guarda lo stampo e conta i pixel da sé, e ne vuole una versione che lo sappia fare.
    pub fn ordine(&self) -> bool {
        self.tratti.ordine
    }
    pub fn traduci(&self, gpu: &mut dyn Gpu) -> Result<Programma, Error> {
        let vertici = pipeline(gpu, &self.vertici)?;
        let colori = self.colori.as_ref().map(|c| pipeline(gpu, c)).transpose().inspect_err(|_| _ = gpu.drop_pipeline(vertici))?;
        Ok(Programma { vertici, colori, tratti: self.tratti })
    }
}
/// Lo stesso, tradotto per una scheda.
pub struct Programma {
    vertici: Pipe,
    /// Nessuno: scrive solo la profondità.
    colori: Option<Pipe>,
    tratti: Tratti,
}
impl Programma {
    pub fn nuovo(gpu: &mut dyn Gpu, app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Result<Programma, Error> {
        Scritto::nuovo(app, uscite, modo).traduci(gpu)
    }
    /// Quanti campioni ha ogni pixel di ciò su cui sa disegnare, come in [`Tela::lisci`].
    pub fn lisci(&self) -> u8 {
        self.tratti.modo.lisci
    }
    /// Da chiamare quando la scheda ha finito di usarlo.
    pub fn libera(self, gpu: &mut dyn Gpu) {
        [Some(self.vertici), self.colori].into_iter().flatten().for_each(|p| _ = gpu.drop_pipeline(p));
    }
}
fn pipeline(gpu: &mut dyn Gpu, s: &Shader) -> Result<Pipe, Error> {
    gpu.pipeline(s.code().map_err(|_| Error::Unsupported)?)
}

/// Dove si disegna: le immagini stanno nella memoria dell'app, a blocchi, dalla parola data.
#[derive(Clone, Debug, Default)]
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
}

/// Un disegno.
#[derive(Clone, Debug, Default)]
pub struct Disegno {
    /// Triangoli, linee o punti di un'istanza ([`Fila::figure`]), e come si fanno dai vertici.
    pub figure: u32,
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
    /// Il rettangolo su cui finisce lo spazio dell'app (`x`, `y`, `larga`, `alta`, anche girato), fuori dal quale non si disegna, e le
    /// profondità del vicino e del lontano.
    pub vista: [f32; 4],
    pub limiti: [f32; 2],
    /// I pixel in cui si può disegnare: `x`, `y`, `larga`, `alta`.
    pub forbici: [u32; 4],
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

/// Dove si salvano i vertici ([`Modo::salva`]) e si contano le figure: parole della memoria dell'app, come le vuole [`pr::figure`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Salva {
    pub memorie: Option<u32>,
    pub salvate: Option<u32>,
    pub uscite: Option<u32>,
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
    Figure,
    Prepara { sottili: Option<Linea>, lisci: bool },
    Strada { gradini: bool },
    Vede(Modo),
    Suo(Pipe),
}
impl Quale {
    fn programma(self) -> Option<Shader> {
        Some(match self {
            Quale::Riparte => pr::riparte(),
            Quale::Riprese => pr::riprese(),
            Quale::Figure => pr::figure(),
            Quale::Prepara { sottili, lisci } => pr::triangoli(sottili, lisci),
            Quale::Strada { gradini } => pr::strada(gradini),
            Quale::Vede(m) => pr::visibile(m),
            Quale::Suo(_) => return None,
        })
    }
}

#[derive(Clone, Debug)]
enum Passo {
    Azzera(u32),
    Lancia { quale: Quale, params: Vec<u32>, zone: &'static [Zona], fili: u32 },
    Aspetta,
}

/// Quanto può essere grande un tratto: di più va più in fretta, di meno occupa meno memoria.
#[derive(Clone, Copy, Debug)]
pub struct Misure {
    pub triangoli: u32,
    /// Parole per i vertici già calcolati.
    pub angoli: u32,
}
impl Default for Misure {
    fn default() -> Self {
        Misure { triangoli: pr::TRATTO, angoli: 4 << 20 }
    }
}

/// Un pezzo di disegno: il programma dei vertici, dove sono le sue parole, quanti angoli e quanti triangoli.
struct Pezzo {
    vertici: Pipe,
    dove: u32,
    angoli: u32,
    triangoli: u32,
    /// Niente, se dove si disegna non c'è nemmeno un pixel.
    prepara: Option<Quale>,
    /// Una striscia a tratti: quante linee ha un'istanza, e dove si lascia la strada fatta al pezzo dopo.
    strada: Option<[u32; 2]>,
}
/// I disegni di un tratto ancora aperto.
#[derive(Default)]
struct Tratto {
    pezzi: Vec<Pezzo>,
    triangoli: u32,
    angoli: u32,
    programmi: Vec<Option<Pipe>>,
    maschere: u32,
    ordine: bool,
    stampo: bool,
    fisso: [f32; 4],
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
    figure: Vec<[u32; 12]>,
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

    /// Da qui in poi i pixel che passano si aggiungono a quella parola della memoria dell'app.
    pub fn conta(&mut self, dove: Option<u32>) {
        if self.conta != dove {
            self.chiudi();
            self.conta = dove;
        }
    }

    /// Da qui in poi i vertici si salvano lì, coi programmi che lo fanno, e lì si contano le figure.
    pub fn salva(&mut self, salva: Salva) {
        self.salva = salva;
    }

    pub fn disegna(&mut self, p: &Programma, d: &Disegno) {
        let (mut fatte, tutte) = (0u64, d.figure as u64 * d.istanze as u64);
        let (passo, forma) = (4 + p.tratti.valori, p.tratti.modo.forma);
        debug_assert_eq!(forma, d.fila.forma());
        // Di quanti triangoli è fatta una figura.
        let triangoli = match (forma, d.riempi) {
            (Forma::Triangoli, Forma::Triangoli) => 1,
            (Forma::Triangoli, _) => 6,
            _ => 2,
        };
        let mut riprese = !0;
        if let (Some([da, larghi, quanti]), true) = (d.indici, d.riparte && d.fila.lega() && tutte > 0) {
            let (servono, segni) = (forma as u32 - 1, &mut self.parole[Zona::Riprese as usize - 1]);
            let (indici, gruppi) = (d.figure + servono, (d.figure + servono).div_ceil(64));
            riprese = *segni;
            *segni += gruppi * 4;
            self.riprese.push([da, larghi, quanti, indici, riprese, gruppi, servono]);
        }
        let mut salva = !0;
        if self.salva != Salva::default() && tutte > 0 {
            salva = self.parole[Zona::Riprese as usize - 1];
            self.parole[Zona::Riprese as usize - 1] += 2 + SALVATE as u32;
            let [memorie, salvate, uscite] = [self.salva.memorie, self.salva.salvate, self.salva.uscite].map(|d| d.unwrap_or(!0));
            let [a, b, c, e] = p.tratti.salva;
            self.figure.push([d.figure, d.istanze, forma as u32, riprese, salva, memorie, salvate, uscite, a, b, c, e]);
        }
        debug_assert!(!p.tratti.modo.salva || self.salva.memorie.is_some());
        // Le linee di una striscia a tratti continuano il tratteggio di quella prima, anche se si disegna un pezzo per volta.
        let strada = (p.tratti.modo.linea.tratti && d.fila == Fila::Spezzata).then_some([d.figure, self.parole[Zona::Riprese as usize - 1]]);
        self.parole[Zona::Riprese as usize - 1] += strada.is_some() as u32;
        while fatte < tutte {
            let t = &self.tratto;
            // Dove si colora solo chi si vede alla fine, tutti devono scrivere gli stessi valori: gli altri resterebbero di chi c'era prima.
            let diverso = || if p.tratti.ordine { t.programmi[0] != p.colori || t.fisso != d.fisso } else { t.maschere != p.tratti.maschere };
            let nuovo = !t.pezzi.is_empty() && (t.ordine != p.tratti.ordine || diverso());
            let posto = (self.misure.triangoli.saturating_sub(t.triangoli) / triangoli).min(self.misure.angoli.saturating_sub(t.angoli) / (forma as u32 * passo));
            // In un tratto vuoto almeno una ci sta sempre.
            let posto = if t.pezzi.is_empty() { posto.max(1) } else { posto };
            if nuovo || posto == 0 || t.pezzi.len() == 1 << 15 {
                self.chiudi();
                continue;
            }
            // L'angolo da cui si comincia sta in una parola: di istanze ne salta quante bastano.
            let salta = fatte / d.figure as u64;
            let da = (fatte - salta * d.figure as u64) as u32;
            let quante = (tutte - fatte).min(posto as u64).min((u32::MAX / 3 - da) as u64) as u32;
            self.aggiungi(p, d, [salta as u32, da, quante, triangoli, riprese, salva], strada);
            fatte += quante as u64;
        }
    }

    fn aggiungi(&mut self, p: &Programma, d: &Disegno, [salta, da, quante, triangoli, riprese, salva]: [u32; 6], strada: Option<[u32; 2]>) {
        let (t, passo, forma) = (&mut self.tratto, 4 + p.tratti.valori, p.tratti.modo.forma);
        let (angoli, triangoli, sottile) = (quante * forma as u32, quante * triangoli, triangoli > 1);
        let numero = t.programmi.iter().position(|c| *c == p.colori).unwrap_or(t.programmi.len());
        if numero == t.programmi.len() {
            t.programmi.push(p.colori);
        }
        (t.ordine, t.maschere, t.fisso) = (p.tratti.ordine, p.tratti.maschere, d.fisso);
        let dove = self.disegni.len();
        let primo = t.pezzi.first().map_or(dove as u32, |p| p.dove);
        self.disegni.resize(dove + pr::DISEGNO as usize, 0);
        let parole = &mut self.disegni[dove..];
        let mut metti = |k: u32, v: &[u32]| parole[k as usize..][..v.len()].copy_from_slice(v);
        metti(pr::TRIANGOLI, &[triangoli, passo, t.angoli, t.triangoli]);
        let tira = if forma == Forma::Linee || forma == Forma::Triangoli && d.riempi == Forma::Linee { pr::TIRA } else { 0 };
        metti(pr::VERTICI, &[angoli, forma as u32 | tira, d.largo.to_bits(), riprese]);
        let segni = &mut self.parole[Zona::Riprese as usize - 1];
        metti(pr::TRATTI, &[d.tratti, strada.map_or(!0, |_| *segni)]);
        *segni += strada.map_or(0, |_| quante);
        let ([x, y, w, h], [a, b]) = (d.vista, d.limiti);
        metti(pr::VISTA, &[w / 2.0, h / 2.0, b - a, x + w / 2.0, y + h / 2.0, a, a.min(b), a.max(b)].map(f32::to_bits));
        // Se le immagini finiscono con la tela si può colorare fin dove arrivano i loro blocchi: lì il bordo non si guarda pixel per pixel,
        // se nessuno se ne accorge.
        let preciso = p.tratti.scrive || self.conta.is_some();
        let lato = |k: usize, tutta: u32| {
            // Fuori dalla vista non si disegna: il primo pixel col centro dentro, e il primo che è già oltre.
            let pixel = |v: f32| ((v.clamp(0.0, 32767.0) * 256.0 + 0.5) as u32 + 127) >> 8;
            let (a, b) = (d.vista[k], d.vista[k] + d.vista[k + 2]);
            let da = d.forbici[k].max(pixel(a.min(b)));
            let fine = d.forbici[k].saturating_add(d.forbici[k + 2]).min(pixel(a.max(b))).min(tutta);
            (da.min(0x7FFF), if fine == tutta && !preciso && self.tela.lati.iter().flatten().all(|l| l[k] == tutta) { tutta.next_multiple_of(8) } else { fine })
        };
        let ((x0, x1), (y0, y1)) = (lato(0, self.tela.larga), lato(1, self.tela.alta));
        // Vuote: un rettangolo che finisce prima di cominciare.
        let (ultimo_x, ultimo_y) = (x1.saturating_sub(1), y1.saturating_sub(1));
        let vuote = x0 >= x1 || y0 >= y1;
        metti(pr::FORBICI, &[if vuote { 0x7FFF_7FFF } else { x0 | y0 << 16 }, ultimo_x | ultimo_y << 16 | pr::G]);
        let taglio = if (x0 | x1 | y0 | y1) % 8 != 0 { pr::TAGLIO } else { 0 };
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
        metti(pr::ISTANZA, &[d.figure * forma as u32, d.prima_istanza + salta, d.vertice as u32, indici, larghi, da * forma as u32, d.fila as u32, d.numero]);
        metti(pr::QUANTI, &[quanti, salva, salta]);
        debug_assert!(!p.tratti.ordine || p.tratti.modo.stampo >= stampo.is_some() && p.tratti.modo.conta == self.conta.is_some());
        debug_assert_eq!(p.tratti.modo.lisci, self.tela.lisci);
        let t = &mut self.tratto;
        t.stampo |= stampo.is_some();
        let prepara = (!vuote).then_some(Quale::Prepara { sottili: sottile.then_some(p.tratti.modo.linea), lisci: self.tela.lisci > 0 });
        t.pezzi.push(Pezzo { vertici: p.vertici, dove: dove as u32, angoli, triangoli, prepara, strada });
        t.triangoli += triangoli;
        t.angoli += angoli * passo;
        debug_assert!(p.tratti.uscite <= self.tela.colori.len());
    }
    /// Chiude il tratto: da qui in poi chi disegna vede ciò che è stato disegnato prima.
    pub fn chiudi(&mut self) {
        use Zona::*;
        if self.tratto.pezzi.is_empty() {
            return;
        }
        let t = core::mem::take(&mut self.tratto);
        let (largo, alto) = (self.largo(), self.tela.alta.div_ceil(8));
        let (riga, passo) = (largo.div_ceil(8), 1 + 64 * t.triangoli.div_ceil(pr::FINESTRA));
        let maschere = riga * alto.div_ceil(8) * passo;
        let pixel = largo * alto * 64;
        let servono = [self.disegni.len() as u32, t.angoli, t.triangoli * pr::TRI, maschere, pixel << self.tela.lisci];
        self.parole.iter_mut().zip(servono).for_each(|(a, b)| *a = b.max(*a));

        let riprese = core::mem::take(&mut self.riprese);
        if !riprese.is_empty() {
            self.passi.extend(riprese.iter().map(|r| Passo::Lancia { quale: Quale::Riparte, params: r[..5].to_vec(), zone: &[App, Riprese], fili: r[3] }));
            self.passi.push(Passo::Aspetta);
            self.passi.extend(riprese.iter().map(|r| Passo::Lancia { quale: Quale::Riprese, params: r[4..].to_vec(), zone: &[Riprese], fili: 1 }));
            self.passi.push(Passo::Aspetta);
        }
        for f in core::mem::take(&mut self.figure) {
            self.passi.extend([Passo::Lancia { quale: Quale::Figure, params: f.to_vec(), zone: &[App, Riprese], fili: 1 }, Passo::Aspetta]);
        }
        let mut lancia = |quale, params: Vec<u32>, zone, fili| self.passi.push(Passo::Lancia { quale, params, zone, fili });
        for p in &t.pezzi {
            lancia(Quale::Suo(p.vertici), vec![p.dove], &[App, Disegni, Angoli, App, Riprese], p.angoli);
        }
        if t.pezzi.iter().all(|p| p.prepara.is_none()) {
            return self.passi.push(Passo::Aspetta);
        }
        self.passi.extend([Passo::Azzera(maschere), Passo::Aspetta]);
        let mut lancia = |quale, params: Vec<u32>, zone, fili| self.passi.push(Passo::Lancia { quale, params, zone, fili });
        for (p, suoi) in t.pezzi.iter().filter_map(|p| Some((p, p.strada?))) {
            let gradini = matches!(p.prepara, Some(Quale::Prepara { sottili: Some(Linea { tipo: Tipo::Gradini, .. }), .. }));
            lancia(Quale::Strada { gradini }, vec![p.dove, suoi[0], suoi[1]], &[Disegni, Angoli, Riprese], 1);
        }
        if t.pezzi.iter().any(|p| p.strada.is_some()) {
            self.passi.push(Passo::Aspetta);
        }
        let mut lancia = |quale, params: Vec<u32>, zone, fili| self.passi.push(Passo::Lancia { quale, params, zone, fili });
        for (p, prepara) in t.pezzi.iter().filter_map(|p| Some((p, p.prepara?))) {
            lancia(prepara, vec![p.dove, riga, passo], &[Disegni, Angoli, Pronti, Maschere, Riprese], p.triangoli);
        }
        self.passi.push(Passo::Aspetta);
        let [m, s] = pr::inverso(largo);
        let [fondo, stampo, conta] = [self.tela.fondo, self.tela.stampo, self.conta].map(|d| d.unwrap_or(!0));
        let mut params = vec![largo, m, s, riga, passo, fondo];
        if !t.ordine {
            let modo = Modo { stampo: t.stampo, passi: self.tela.passi, conta: self.conta.is_some(), lisci: self.tela.lisci, ..Modo::default() };
            let params = [&params[..], &[stampo, conta, pixel, t.pezzi[0].dove]].concat();
            self.passi.push(Passo::Lancia { quale: Quale::Vede(modo), params, zone: &[Pronti, Maschere, Chi, App, Disegni], fili: pixel });
            self.passi.push(Passo::Aspetta);
        }
        params.insert(3, 0);
        params.extend((0..8).map(|k| self.tela.colori.get(k).copied().unwrap_or(0)));
        params.extend(t.fisso.map(f32::to_bits));
        params.extend([t.pezzi[0].dove, stampo, conta, pixel]);
        let zone: &'static [Zona] = if t.ordine { &[App, Disegni, Pronti, Angoli, Maschere, App] } else { &[App, Disegni, Pronti, Angoli, Chi, App] };
        for (k, p) in t.programmi.iter().enumerate().filter_map(|(k, p)| p.map(|p| (k, p))) {
            params[3] = k as u32 + 1;
            self.passi.push(Passo::Lancia { quale: Quale::Suo(p), params: params.clone(), zone, fili: pixel });
        }
        self.passi.push(Passo::Aspetta);
    }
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
                Passo::Lancia { quale, params, fili, .. } => {
                    let pipe = match quale {
                        Quale::Suo(p) => *p,
                        _ => self.fatti.iter().find(|f| f.0 == *quale).ok_or(Error::Unsupported)?.1,
                    };
                    Ok(Cmd::Dispatch { pipe, params, bufs, first: 0, threads: *fili })
                }
            })
            .collect::<Result<_, Error>>()?;
        gpu.submit(coda, &cmd, aspetta, segnala)
    }
}
