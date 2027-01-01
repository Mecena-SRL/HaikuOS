//! Una scheda video che dipinge l'elenco (docs/disegno.md). Gli stessi pezzi, le stesse tessere e gli stessi pixel del
//! processore: a ogni fotogramma la scheda riceve i comandi delle tessere cambiate, e una volta sola lettere, forme e immagini.
use crate::geom::{Color, Rect};
use crate::lista::{angolo, tessere, Lista, LATO};
use crate::programmi::{self as pr, inverso};
use crate::px::Px;
use crate::raster::{Casella, Mask};
use crate::tela::{velata, Angolo, Asta, Come, Cosa, Disegno, Griglia};
use alloc::{sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Mem, Pipe, Point, Span, Work};
use haiku_gpu::typed::Shader;

/// Come si aspetta un punto della scheda: chi chiama ha un orologio, e dopo un po' risponde `Lost`.
pub type Aspetta<'a> = &'a dyn Fn(&mut dyn Gpu, Point) -> Result<(), Error>;

/// Perché ci si è fermati: un errore, o niente se una memoria è cresciuta e l'elenco va riscritto.
type Ferma = Option<Error>;

/// Una memoria della scheda, a parole.
struct Zona {
    m: Mem,
    parole: u32,
    dove: Heap,
}

impl Zona {
    fn nuova(gpu: &mut dyn Gpu, dove: Heap, parole: u32) -> Result<Zona, Error> {
        Ok(Zona { m: gpu.alloc(parole as u64 * 4, dove)?, parole, dove })
    }

    /// Almeno `n` parole. Se cresce (o se è RAM e ne avanza troppa) cambia posto, e ciò che c'era si perde.
    fn almeno(&mut self, gpu: &mut dyn Gpu, n: u32) -> Result<(), Error> {
        let vuole = n.max(1 << 14).checked_next_power_of_two().filter(|n| *n < 1 << 30).ok_or(Error::NoSpace)?;
        if self.parole < vuole || self.dove == Heap::Shared && self.parole > 4 * vuole {
            let nuova = Zona::nuova(gpu, self.dove, vuole)?;
            gpu.free(core::mem::replace(self, nuova).m)?;
        }
        Ok(())
    }

    /// Le parole `da..da + n`.
    fn tratto(&self, da: u32, n: u32) -> Span {
        Span { mem: self.m, off: da as u64 * 4, len: n as u64 * 4 }
    }

    fn tutta(&self) -> Span {
        self.tratto(0, self.parole)
    }
}

/// Un posto di [`Posti`]: di chi è, le sue parole, e l'ultimo fotogramma a cui è servito.
struct Posto {
    nome: u64,
    da: u32,
    n: u32,
    giro: u32,
}

/// Una memoria divisa in posti. Quando non ce n'è più, lascia il suo chi non serve da più tempo.
struct Posti {
    z: Zona,
    /// In ordine di parola.
    v: Vec<Posto>,
}

impl Posti {
    fn trova(&mut self, nome: u64, giro: u32) -> Option<u32> {
        let p = self.v.iter_mut().find(|p| p.nome == nome)?;
        p.giro = giro;
        Some(p.da)
    }

    fn metti(&mut self, gpu: &mut dyn Gpu, nome: u64, n: u32, giro: u32) -> Result<u32, Ferma> {
        loop {
            let mut da = 0;
            let buco = self.v.iter().position(|p| {
                let basta = p.da - da >= n;
                da = if basta { da } else { p.da + p.n };
                basta
            });
            if buco.is_some() || self.z.parole - da >= n {
                self.v.insert(buco.unwrap_or(self.v.len()), Posto { nome, da, n, giro });
                return Ok(da);
            }
            match (0..self.v.len()).max_by_key(|&k| giro.wrapping_sub(self.v[k].giro)).filter(|&k| self.v[k].giro != giro) {
                Some(k) => drop(self.v.remove(k)),
                None => {
                    // Servono tutti adesso.
                    self.z.almeno(gpu, self.z.parole.saturating_add(n))?;
                    self.v.clear();
                    return Err(None);
                }
            }
        }
    }
}

/// Numeri mai usati: per le raccolte di forme e per le schede.
fn numero() -> u32 {
    static ULTIMO: AtomicU32 = AtomicU32::new(1);
    ULTIMO.fetch_add(1, Relaxed)
}

/// Le maschere delle lettere e dei tracciati e gli angoli delle forme, a byte, uno dietro l'altro; piena, ricomincia.
struct Forme {
    z: Zona,
    raccolta: u32,
    /// Byte già sulla scheda, e quelli da portarci.
    piene: u32,
    nuove: Vec<u8>,
    nata: u32,
}

impl Forme {
    /// Da che byte comincia la forma di righe `righe`.
    fn di<'a>(&mut self, gpu: &mut dyn Gpu, giro: u32, c: &Casella, righe: impl Iterator<Item = &'a [u8]>) -> Result<u32, Ferma> {
        if let Some(da) = c.guarda(self.raccolta) {
            return Ok(da);
        }
        let da = self.piene + self.nuove.len() as u32;
        righe.for_each(|r| self.nuove.extend_from_slice(r));
        let parole = (self.piene as usize + self.nuove.len()).div_ceil(4) as u32;
        if parole > self.z.parole {
            // Non bastava nemmeno vuota, o si è riempita in fretta: più grande.
            if self.piene == 0 || giro.wrapping_sub(self.nata) < 64 && self.z.parole < 1 << 22 {
                self.z.almeno(gpu, parole.max(2 * self.z.parole))?;
            }
            self.vuota(giro);
            return Err(None);
        }
        c.segna(self.raccolta, da);
        Ok(da)
    }

    fn vuota(&mut self, giro: u32) {
        (self.raccolta, self.piene, self.nata) = (numero(), 0, giro);
        self.nuove.clear();
    }
}

/// Pixel da portare sulla scheda.
enum Pixel {
    Foto(Px),
    Vetro(Arc<Griglia>),
}

/// Un lancio: quale programma, i suoi parametri (chi dipinge ha quelli di tutti), i fili.
struct Lancio {
    quale: usize,
    p: [u32; 9],
    primo: u32,
    fili: u32,
}

/// Ciò che si scrive a ogni fotogramma.
#[derive(Default)]
struct Bozza {
    /// I comandi, uno dietro l'altro.
    elenco: Vec<u32>,
    /// Dove, prima voce, quante; o, se la voce è una sola e la copre tutta, dove e quale.
    tessere: Vec<[u32; 4]>,
    voci: Vec<u32>,
    /// Tessera e voce, nell'ordine dei disegni; quante ne ha ogni tessera, e chi la fa: se una sola la copre tutta, un programma per quelle.
    coppie: Vec<(u32, u32)>,
    quante: Vec<u32>,
    piane: Vec<usize>,
    lanci: Vec<Lancio>,
}

/// Lo schermo più largo o più alto: poi due coordinate non stanno in una parola.
const GRANDE: i32 = 32_000;

/// Una scheda video pronta a dipingere elenchi ([`Lista::dipingi_su`]), con la sua copia dello schermo.
pub struct Scheda {
    pub(crate) id: u32,
    programmi: [Pipe; 5],
    coda: usize,
    ultimo: Point,
    giro: u32,
    misura: (i32, i32),
    schermo: Zona,
    lista: Zona,
    andata: Zona,
    ritorno: Zona,
    angoli: Zona,
    forme: Forme,
    foto: Posti,
    vetri: Posti,
    /// Da portare: i pixel e la prima parola del loro posto.
    carichi: Vec<(Pixel, u32)>,
    /// I vetri sfocati in questo fotogramma: l'impronta, il numero, il posto e quante parole.
    fatti: Vec<(u64, usize, u32, u32)>,
    b: Bozza,
}

/// Due coordinate in una parola ([`pr::G`]).
fn due(x: i32, y: i32) -> u32 {
    (x as u32).wrapping_add((y as u32) << 16)
}

/// Il primo e l'ultimo pixel di `r`, che sta nello schermo.
fn lati(r: Rect) -> [u32; 2] {
    [due(r.x, r.y), due(r.r() - 1, r.b() - 1) | pr::G]
}

fn byte(v: &[u32]) -> &[u8] {
    // SAFETY: ogni parola sono quattro byte.
    unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 4) }
}

impl Scheda {
    /// `da` è un punto già arrivato di una linea che resta di questa scheda.
    pub fn nuova(gpu: &mut dyn Gpu, da: Point) -> Result<Scheda, Error> {
        let coda = gpu.info().queues.iter().position(|q| q.has(Work::COPY.or(Work::COMPUTE))).ok_or(Error::Unsupported)?;
        let mut pronto = |p: &Shader| gpu.pipeline(p.code().map_err(Error::Program)?);
        let [a, b, c, d, e] = pr::programmi();
        let programmi = [pronto(&a)?, pronto(&b)?, pronto(&c)?, pronto(&d)?, pronto(&e)?];
        let mut zona = |dove, parole| Zona::nuova(gpu, dove, parole);
        let (qui, ram) = (Heap::Local, Heap::Shared);
        Ok(Scheda {
            id: numero(),
            programmi,
            coda,
            ultimo: da,
            giro: 0,
            misura: (0, 0),
            schermo: zona(qui, 1 << 14)?,
            lista: zona(qui, 1 << 16)?,
            andata: zona(ram, 1 << 16)?,
            ritorno: zona(ram, 1 << 14)?,
            angoli: zona(qui, 1 << 14)?,
            forme: Forme { z: zona(qui, 1 << 18)?, raccolta: numero(), piene: 0, nuove: Vec::new(), nata: 0 },
            foto: Posti { z: zona(qui, 1 << 18)?, v: Vec::new() },
            vetri: Posti { z: zona(qui, 1 << 16)?, v: Vec::new() },
            carichi: Vec::new(),
            fatti: Vec::new(),
            b: Bozza::default(),
        })
    }

    /// Rende tutto. Da chiamare quando la scheda ha finito.
    pub fn libera(self, gpu: &mut dyn Gpu) {
        let zone = [self.schermo, self.lista, self.andata, self.ritorno, self.angoli, self.forme.z, self.foto.z, self.vetri.z];
        zone.into_iter().for_each(|z| _ = gpu.free(z.m));
        self.programmi.into_iter().for_each(|p| _ = gpu.drop_pipeline(p));
    }

    /// Aspetta che l'ultimo fotogramma sia finito e dà a `l` i vetri che la scheda ha sfocato: da fare prima di scrivere il
    /// prossimo elenco, se no li sfoca da capo.
    pub fn consegna(&mut self, gpu: &mut dyn Gpu, aspetta: Aspetta, l: &mut Lista) -> Result<(), Error> {
        aspetta(gpu, self.ultimo)?;
        let (mut da, ram) = (0, gpu.map(self.ritorno.m).ok_or(Error::Unsupported)?);
        for (h, _, _, n) in self.fatti.drain(..) {
            let suoi = &ram[da..da + 4 * n as usize];
            da += suoi.len();
            if let Some(g) = l.vetri_prima.iter_mut().find(|v| v.0 == h).and_then(|v| Arc::get_mut(&mut v.1)) {
                g.px = suoi.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            }
        }
        Ok(())
    }

    fn forma(&mut self, gpu: &mut dyn Gpu, q: &Angolo) -> Result<u32, Ferma> {
        // Il lato destro è come il sinistro.
        let n = q.n as usize;
        self.forme.di(gpu, self.giro, &q.casella, q.a.chunks(2 * n + 1).map(|r| &r[..n + 1]))
    }

    fn immagine(&mut self, gpu: &mut dyn Gpu, px: &Px) -> Result<u32, Ferma> {
        if let Some(da) = self.foto.trova(px.ver(), self.giro) {
            return Ok(da);
        }
        let da = self.foto.metti(gpu, px.ver(), px.len() as u32, self.giro).inspect_err(|_| self.carichi.retain(|c| !matches!(c.0, Pixel::Foto(_))))?;
        self.carichi.push((Pixel::Foto(px.clone()), da));
        Ok(da)
    }

    /// Un posto per `n` celle; se la memoria cresce, quelle che c'erano vanno riportate.
    fn celle(&mut self, gpu: &mut dyn Gpu, nome: u64, n: u32) -> Result<u32, Ferma> {
        self.vetri.metti(gpu, nome, n, self.giro).inspect_err(|_| self.carichi.retain(|c| !matches!(c.0, Pixel::Vetro(_))))
    }

    /// Il genere e il comando di `d`, che non è una lettera.
    fn comando(&mut self, gpu: &mut dyn Gpu, l: &Lista, d: &Disegno) -> Result<(u32, [u32; 16]), Ferma> {
        let (mut v, op) = ([0; 16], d.op);
        [v[1], v[2]] = lati(d.area);
        let tinta = |c: Color| velata(c, op);
        let (mut genere, mut tipo, mut r, mut piena, mut buco) = (pr::PITTA, 0, Rect::default(), true, Rect::default());
        match d.cosa {
            Cosa::Piena { r: q, c: [a, b], .. } if a == b => (genere, r, v[3]) = (pr::FORMA, q, tinta(a)),
            Cosa::Piena { r: q, c: [a, b], .. } => {
                let (m, s) = inverso(q.h.max(2) as u32);
                (tipo, r, v[3], v[4], v[9], v[10], v[11]) = (pr::SFUMA | s << 16, q, a, b, op, m, q.y as u32);
            }
            Cosa::Filo { r: q, rad, w, c } => (genere, r, v[3], piena, buco) = (pr::FORMA, q, tinta(c), false, q.inset(rad.max(w))),
            Cosa::Ombra { r: q, b, buco: k, c, .. } => (genere, r, v[3], piena, buco) = (pr::FORMA, q.inset(-b), tinta(c), false, k),
            Cosa::Segmento { a, d, rag, c } => {
                let t = Asta::di(d, rag);
                (genere, tipo, v[3], piena) = (pr::ALTRO, pr::ASTA, tinta(c), false);
                v[5..11].copy_from_slice(&[a.0 as u32, a.1 as u32, t.dx.to_bits(), t.dy.to_bits(), t.inv.to_bits(), t.e]);
            }
            Cosa::Immagine { ref b, r: q, come, .. } => {
                let (da, bw, bh, w, h) = (self.immagine(gpu, &b.px)?, b.w as u32, b.h as u32, q.w as u32, q.h as u32);
                (r, v[4]) = (q, op);
                if let Come::Da(x, y) = come {
                    (tipo, v[9], v[10]) = (pr::POSA, da.wrapping_sub((y as u32).wrapping_mul(bw)).wrapping_sub(x as u32), bw);
                } else {
                    if bw.max(bh) > 0xFFFF || (bw as u64 * w as u64).max(bh as u64 * h as u64) >= 1 << 25 {
                        return Err(Some(Error::Unsupported));
                    }
                    let ((mx, sx), (my, sy)) = (inverso(2 * w), inverso(2 * h));
                    (tipo, v[3]) = (pr::STIRA | sx << 16 | sy << 24, h);
                    v[9..16].copy_from_slice(&[da, bw | bh << 16, mx, my, q.x as u32, q.y as u32, w]);
                }
            }
            Cosa::Film { ref f, r: q, .. } => {
                let p = f.pieghe.as_ref().filter(|_| q.w.max(q.h) <= GRANDE).ok_or(Some(Error::Unsupported))?;
                let (da, pieghe) = (self.immagine(gpu, &f.px)?, self.immagine(gpu, &p.parole)?);
                if da >= 1 << 28 {
                    return Err(Some(Error::Unsupported));
                }
                (tipo, r, v[4]) = (pr::FILM, q, op);
                v[9..16].copy_from_slice(&[4 * da, due(f.w, f.h) | (p.k.lungo() as u32) << 31, pieghe, f.passo as u32, due(q.x + 32768, q.y + 32768), p.pesi[2] | p.pesi[3] << 16, due(q.w, q.h)]);
                v[3] = p.pesi[0] | p.pesi[1] << 16;
            }
            Cosa::Vetro { r: q, tinta, n, .. } => {
                let z = &l.vetri[n as usize];
                let (g, da) = (Griglia::vuota(z.vede, z.f), self.vetri.trova(z.h, self.giro));
                let da = match (da, &l.s.vetri[n as usize]) {
                    (Some(da), _) => da,
                    // L'ha sfocato il processore, o la memoria è cresciuta.
                    (_, Some(px)) => {
                        let da = self.celle(gpu, z.h, px.px.len() as u32)?;
                        self.carichi.push((Pixel::Vetro(px.clone()), da));
                        da
                    }
                    _ => return Err(Some(Error::Unsupported)),
                };
                let (m, s) = inverso(z.f as u32);
                (tipo, r, v[3], v[4]) = (pr::VETRO | s << 16, q, tinta, op);
                v[9..14].copy_from_slice(&[da, (g.w | g.h << 16) as u32, m, g.x as u32, g.y as u32]);
            }
            Cosa::Prendi { r: q, rad, da } => (genere, tipo, r, v[7], v[9]) = (pr::ALTRO, pr::PRENDI, q, rad as u32, da),
            Cosa::Rendi { r: q, da, .. } => (genere, tipo, r, v[9]) = (pr::ALTRO, pr::RENDI, q, da),
            Cosa::Maschera { .. } | Cosa::Scritta { .. } => {}
        }
        if let Some(q) = &d.q {
            (v[7], v[8]) = (q.n as u32, self.forma(gpu, q)?);
        }
        let schermo = Rect::new(0, 0, l.w, l.h);
        if tipo != pr::ASTA {
            if v[7] > GRANDE as u32 / 4 {
                return Err(Some(Error::Unsupported));
            }
            // Un lato fuori dallo schermo più di un angolo è come se fosse lì accanto: così le misure stanno in 16 bit.
            let r = r.intersect(&schermo.inset(-(v[7] as i32)));
            (v[5], v[6]) = (due(r.x, r.y), due(r.w - 1, r.h - 1));
        }
        if genere == pr::FORMA {
            // Chi non ha un buco ne ha uno dove non c'è nessun pixel.
            let buco = buco.intersect(&schermo);
            [v[9], v[10]] = if buco.is_empty() { [0x7FFF_7FFF, pr::G] } else { lati(buco) };
        }
        if piena {
            tipo |= pr::PIENA;
            if op == 255 && d.cosa.copre().is_some() && (genere == pr::FORMA || tipo & 255 == pr::POSA) {
                tipo |= pr::COPRE;
            }
            if op == 255 && tipo & 255 == pr::FILM {
                tipo |= pr::SCHERMO;
            }
        }
        v[0] = tipo;
        Ok((genere, v))
    }

    /// Scrive l'elenco per le tessere `sporche`.
    fn scrivi(&mut self, gpu: &mut dyn Gpu, l: &Lista, sporche: &[bool]) -> Result<(), Ferma> {
        if l.w.max(l.h) > GRANDE {
            return Err(Some(Error::Unsupported));
        }
        let b = &mut self.b;
        (b.elenco.clear(), b.tessere.clear(), b.voci.clear(), b.coppie.clear(), b.lanci.clear(), b.quante.clear(), b.piane.clear());
        b.quante.resize(sporche.len(), 0);
        b.piane.resize(sporche.len(), pr::DIPINGE);
        self.fatti.clear();
        // I posti di passaggio dell'altra volta. Durante un fotogramma non si liberano: ciò che si carica arriva prima di ogni lancio.
        self.vetri.v.retain(|p| p.nome != 0);
        for (vetro, quali, serve) in l.pezzi(sporche) {
            if let Some(n) = vetro {
                self.vetro(gpu, l, n)?;
            }
            let primo = serve.iter().min().map_or(0, |s| *s as usize).max(quali.start);
            for i in primo..quali.end {
                let d = &l.d[i];
                // Una voce in ogni sua tessera a cui serve; `false` se non serve a nessuna.
                let posa = |b: &mut Bozza, area: Rect, voce: u32, tocca: &dyn Fn(Rect) -> bool| {
                    let prima = b.coppie.len();
                    for (k, q) in tessere(l.tw, area) {
                        if serve[k] as usize <= i && tocca(q) {
                            b.coppie.push((k as u32, voce));
                            b.quante[k] += 1;
                            // Il primo che le serve la copre sempre.
                            b.piane[k] = if serve[k] as usize == i { pr::STENDE } else { pr::DIPINGE };
                        }
                    }
                    b.coppie.len() > prima
                };
                let una;
                let (lettere, y, base, obliquo) = match d.cosa {
                    Cosa::Scritta { da, n, y, base, obliquo, .. } => (&l.s.lettere[da as usize..][..n as usize], y, base, obliquo),
                    Cosa::Maschera { ref m, x, y, .. } => {
                        una = [(m.clone(), x)];
                        (&una[..], y, 0, 0)
                    }
                    ref cosa => {
                        let tocca = |q: Rect| {
                            let c = d.area.intersect(&q);
                            if let Cosa::Prendi { r, rad, .. } = cosa { angolo(&c, r, *rad) } else { cosa.tocca(&c) }
                        };
                        let (prima, qui) = (self.b.coppie.len(), self.b.elenco.len() as u32);
                        if posa(&mut self.b, d.area, qui, &tocca) {
                            let (genere, c) = self.comando(gpu, l, d)?;
                            self.b.elenco.extend_from_slice(&c);
                            let chi = if c[0] & pr::COPRE != 0 { pr::STENDE } else if c[0] & pr::SCHERMO != 0 { pr::PROIETTA } else { pr::DIPINGE };
                            for (k, v) in &mut self.b.coppie[prima..] {
                                *v |= genere;
                                let p = &mut self.b.piane[*k as usize];
                                *p = if *p == pr::DIPINGE { pr::DIPINGE } else { chi };
                            }
                        }
                        continue;
                    }
                };
                let (Cosa::Scritta { c, .. } | Cosa::Maschera { c, .. }) = d.cosa else { continue };
                for (m, x) in lettere {
                    let tutta = m.area(*x, y).intersect(&d.area);
                    // Corsivo: le righe che si spostano allo stesso modo insieme.
                    let sposta = |riga: i32| (base - riga) * obliquo / 1000;
                    let mut riga = tutta.y;
                    while riga < tutta.b() {
                        let s = sposta(riga);
                        let fine = if obliquo == 0 { tutta.b() } else { (riga..tutta.b()).find(|&v| sposta(v) != s).unwrap_or(tutta.b()) };
                        let r = Rect::new(tutta.x, riga, tutta.w, fine - riga).intersect(&m.area(x + s, y));
                        riga = fine;
                        let voce = pr::LETTERA | self.b.elenco.len() as u32;
                        if !r.is_empty() && posa(&mut self.b, r, voce, &|_| true) {
                            self.lettera(gpu, m, (x + s, y), r, velata(c, d.op))?;
                        }
                    }
                }
            }
            self.b.tessere(l.tw);
        }
        Ok(())
    }

    /// Una lettera: il byte che andrebbe nel pixel (0, 0), dove si vede, il colore e quanto è larga la maschera.
    fn lettera(&mut self, gpu: &mut dyn Gpu, m: &Mask, (x, y): (i32, i32), r: Rect, c: Color) -> Result<(), Ferma> {
        let da = self.forme.di(gpu, self.giro, &m.casella, [&m.a[..]].into_iter())?;
        let da = da.wrapping_sub(((y + m.oy) as u32).wrapping_mul(m.w as u32)).wrapping_sub((x + m.ox) as u32);
        let [a, b] = lati(r);
        self.b.elenco.extend_from_slice(&[da, a, b, c, m.w as u32]);
        Ok(())
    }

    /// I lanci che sfocano il vetro `n` da ciò che c'è finora sullo schermo.
    fn vetro(&mut self, gpu: &mut dyn Gpu, l: &Lista, n: usize) -> Result<(), Ferma> {
        let z = &l.vetri[n];
        let g = Griglia::vuota(z.vede, z.f);
        let (w, h, celle) = (g.w as u32, g.h as u32, (g.w * g.h) as u32);
        if !(2..=32).contains(&z.f) {
            return Err(Some(Error::Unsupported));
        }
        let suo = match self.vetri.trova(z.h, self.giro) {
            Some(da) => da,
            None => self.celle(gpu, z.h, celle)?,
        };
        // Fra una passata e l'altra le celle stanno altrove.
        let altro = if z.passate > 0 { self.celle(gpu, 0, celle)? } else { suo };
        let fili = celle.next_multiple_of(64);
        let posto = |k: u32| if (z.passate - k) % 2 == 0 { suo } else { altro };
        let ([lw, lh], [x, y, f]) = ([l.w, l.h].map(|v| v as u32), [g.x, g.y, g.f].map(|v| v as u32));
        self.b.lanci.push(Lancio { quale: pr::CELLE, p: [lw, lh, lw, x, y, f, w, h, posto(0)], primo: 0, fili });
        self.b.lanci.extend((0..z.passate).map(|k| Lancio { quale: pr::SFOCA, p: [w, h, posto(k), posto(k + 1), 0, 0, 0, 0, 0], primo: 0, fili }));
        self.fatti.push((z.h, n, suo, celle));
        Ok(())
    }

    /// Porta sulla scheda ciò che `scrivi` ha preparato e la fa partire; poi le righe cambiate vanno in `uscita`.
    fn manda(&mut self, gpu: &mut dyn Gpu, aspetta: Aspetta, l: &Lista, zone: &[Rect], uscita: Option<Mem>) -> Result<(), Error> {
        let b = &mut self.b;
        let tessere = b.elenco.len() as u32;
        let voci = tessere + 4 * b.tessere.len() as u32;
        b.tessere.iter_mut().filter(|t| t[3] == 0).for_each(|t| t[1] += voci);
        let parole = voci + b.voci.len() as u32;
        self.lista.almeno(gpu, parole)?;
        self.angoli.almeno(gpu, l.s.angoli.len() as u32)?;
        let f = &mut self.forme;
        f.nuove.resize(f.nuove.len().next_multiple_of(4), 0);

        // Tutto di fila nella RAM che la scheda vede, e una copia per ogni tratto che va in un posto solo.
        let mut copie: Vec<(Span, u32)> = vec![(self.lista.tratto(0, parole), 0), (f.z.tratto(f.piene / 4, f.nuove.len() as u32 / 4), parole)];
        let mut da = parole + f.nuove.len() as u32 / 4;
        for (px, a) in &self.carichi {
            let (z, px) = match px {
                Pixel::Foto(px) => (&self.foto.z, &px[..]),
                Pixel::Vetro(g) => (&self.vetri.z, &g.px[..]),
            };
            let s = z.tratto(*a, px.len() as u32);
            match copie.last_mut().filter(|c| c.0.mem == s.mem && c.0.end() == s.off) {
                Some(c) => c.0.len += s.len,
                None => copie.push((s, da)),
            }
            da += px.len() as u32;
        }
        self.andata.almeno(gpu, da)?;
        let ram = gpu.map(self.andata.m).ok_or(Error::Unsupported)?;
        let carichi = self.carichi.iter().map(|c| match &c.0 {
            Pixel::Foto(px) => byte(px),
            Pixel::Vetro(g) => byte(&g.px),
        });
        [byte(&b.elenco), byte(b.tessere.as_flattened()), byte(&b.voci), &f.nuove].into_iter().chain(carichi).fold(0, |da, v| {
            ram[da..da + v.len()].copy_from_slice(v);
            da + v.len()
        });

        let (w, h) = (l.w as u32, l.h as u32);
        let tutti = [w, h, w, tessere];
        let [schermo, vetri] = [&self.schermo, &self.vetri.z].map(|z| z.tutta());
        let memorie = [schermo, self.lista.tutta(), f.z.tutta(), self.foto.z.tutta(), vetri, self.angoli.tutta()];
        let (due, una) = ([schermo, vetri], [vetri]);
        let dopo = |after, before| Cmd::Barrier { after, before };
        let andata = &self.andata;
        let mut c: Vec<Cmd> = copie.iter().filter(|c| c.0.len > 0).map(|&(dst, da)| Cmd::Copy { src: andata.tratto(da, (dst.len / 4) as u32), dst }).collect();
        c.push(dopo(Work::COPY, Work::COMPUTE));
        for t in &b.lanci {
            let (params, bufs) = [(&tutti[..], &memorie[..]), (&tutti[..], &memorie[..4]), (&t.p, &due), (&t.p[..4], &una), (&tutti[..], &memorie[..4])][t.quale];
            c.push(Cmd::Dispatch { pipe: self.programmi[t.quale], params, bufs, first: t.primo, threads: t.fili });
            c.push(dopo(Work::COMPUTE, Work::ALL));
        }
        let mut da = 0;
        self.ritorno.almeno(gpu, self.fatti.iter().map(|f| f.3).sum())?;
        for &(_, _, posto, n) in &self.fatti {
            c.push(Cmd::Copy { src: self.vetri.z.tratto(posto, n), dst: self.ritorno.tratto(da, n) });
            da += n;
        }
        if let Some(mem) = uscita {
            // Righe intere: per una scheda virtuale una copia sola costa meno di tante strette.
            let mut righe: Vec<_> = zone.iter().map(|z| (z.y as u32, z.b() as u32)).collect();
            righe.sort_unstable();
            let mut fatte = 0;
            for (y, b) in righe {
                let y = y.max(fatte);
                if y < b {
                    let src = self.schermo.tratto(y * w, (b - y) * w);
                    c.push(Cmd::Copy { src, dst: Span { mem, ..src } });
                    fatte = b;
                }
            }
        }
        c.push(dopo(Work::ALL, Work::ALL));
        invia(gpu, aspetta, self.coda, &mut self.ultimo, &c)?;
        f.piene += f.nuove.len() as u32;
        f.nuove.clear();
        self.carichi.clear();
        Ok(())
    }
}

/// Un invio, o due metà se è troppo lungo.
fn invia(gpu: &mut dyn Gpu, aspetta: Aspetta, coda: usize, ultimo: &mut Point, c: &[Cmd]) -> Result<(), Error> {
    let p = Point { value: ultimo.value + 1, ..*ultimo };
    let mut r = gpu.submit(coda, c, &[], p);
    if r == Err(Error::Busy) {
        aspetta(gpu, *ultimo)?;
        r = gpu.submit(coda, c, &[], p);
    }
    if r == Err(Error::NoSpace) && c.len() > 1 {
        let (prima, poi) = c.split_at(c.len() / 2);
        invia(gpu, aspetta, coda, ultimo, prima)?;
        return invia(gpu, aspetta, coda, ultimo, poi);
    }
    r?;
    *ultimo = p;
    Ok(())
}

impl Bozza {
    /// Ordina per tessera le voci del pezzo, e le fa dipingere: chi ne ha troppe, in più lanci.
    fn tessere(&mut self, tw: i32) {
        let inizio = self.voci.len() as u32;
        let mut da = inizio;
        for q in &mut self.quante {
            (*q, da) = (da, da + *q);
        }
        self.voci.resize(da as usize, 0);
        for (k, v) in self.coppie.drain(..) {
            let q = &mut self.quante[k as usize];
            self.voci[*q as usize] = v;
            *q += 1;
        }
        // Ora `quante` dice dove finiscono. Prima le tessere piane, poi le altre.
        for lancio in 0.. {
            let mut finito = true;
            for quale in [pr::STENDE, pr::PROIETTA, pr::DIPINGE] {
                let (primo, mut da) = (self.tessere.len() as u32, inizio);
                for (k, (&fine, &piana)) in (0..).zip(self.quante.iter().zip(&self.piane)) {
                    let v = da + lancio * pr::VOCI;
                    if v < fine && piana == quale {
                        let piana = quale != pr::DIPINGE;
                        let voce = if piana { self.voci[v as usize] } else { v };
                        self.tessere.push([(k % tw as u32) << LATO | (k / tw as u32) << (LATO + 16), voce, (fine - v).min(pr::VOCI), piana as u32]);
                    }
                    da = fine;
                }
                let n = self.tessere.len() as u32 - primo;
                if n > 0 {
                    finito = false;
                    self.lanci.push(Lancio { quale, p: [0; 9], primo: primo << (2 * LATO), fili: n << (2 * LATO) });
                }
            }
            if finito {
                break;
            }
        }
        self.quante.fill(0);
        self.piane.fill(pr::DIPINGE);
    }
}

impl Lista {
    /// Le tessere che dipingerebbe `s`: le cambiate, e quelle che le mancano.
    fn sue(&self, s: &Scheda) -> Vec<bool> {
        let tutte = (self.scheda, s.misura) != (s.id, (self.w, self.h));
        self.sporche(|k| tutte || self.mancano[k])
    }

    /// Quante tessere dipingerebbe il processore, e quante la scheda `s`.
    pub fn quante(&self, s: &Scheda) -> [usize; 2] {
        [self.sporche(|_| false), self.sue(s)].map(|v| v.iter().filter(|s| **s).count())
    }

    /// Come [`Lista::dipingi`], ma i pixel li fa e li tiene la scheda `s`; le righe delle zone cambiate le copia anche in `uscita`,
    /// la RAM dove dipinge il processore, a righe larghe quanto lo schermo: si può cambiare pittore a ogni fotogramma. Parte e
    /// non aspetta: i pixel sono pronti quando lo è [`Scheda::consegna`].
    ///
    /// Un errore vuol dire che lo schermo è da rifare, col processore o di nuovo da qui: l'elenco resta.
    pub fn dipingi_su(&mut self, s: &mut Scheda, gpu: &mut dyn Gpu, aspetta: Aspetta, uscita: Option<Mem>) -> Result<Vec<Rect>, Error> {
        let mut prova = || {
            aspetta(gpu, s.ultimo)?;
            let zone = self.unisci(&self.sporche(|_| false));
            if !zone.is_empty() {
                let sporche = self.sue(s);
                s.schermo.almeno(gpu, (self.w * self.h) as u32)?;
                s.misura = (self.w, self.h);
                s.giro = s.giro.wrapping_add(1);
                while let Err(e) = s.scrivi(gpu, self, &sporche) {
                    e.map_or(Ok(()), Err)?;
                }
                s.manda(gpu, aspetta, self, &zone, uscita)?;
                (self.scheda, self.mancano) = (s.id, vec![false; sporche.len()]);
                for &(_, n, ..) in &s.fatti {
                    self.s.vetri[n] = Some(Arc::new(Griglia::vuota(self.vetri[n].vede, self.vetri[n].f)));
                }
            }
            Ok(zone)
        };
        let r = prova();
        if r.is_ok() {
            self.fine();
        } else {
            // Ciò che doveva partire non c'è: la prossima volta si riporta tutto.
            self.scheda = 0;
            self.dimentica();
            s.forme.vuota(s.giro);
            s.foto.v.clear();
            s.vetri.v.clear();
            s.carichi.clear();
            s.fatti.clear();
        }
        r
    }
}
