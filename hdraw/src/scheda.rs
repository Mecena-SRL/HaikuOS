//! Una scheda video che dipinge l'elenco (docs/disegno.md). Gli stessi pezzi, le stesse tessere e gli stessi pixel del
//! processore: a ogni fotogramma la scheda riceve i comandi delle tessere cambiate, e una volta sola lettere, forme e immagini.
use crate::geom::{Color, Rect};
use crate::lista::{tessere, Lista, LATO};
use crate::programmi::{self as pr, inverso, lati};
use crate::px::{Bitmap, Px};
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
    comandi: Vec<[u32; 16]>,
    lettere: Vec<[u32; 4]>,
    /// Dove; la prima voce; quante, e dal bit 12 il passo del fondo; da dove comincia, o il suo colore se il passo è zero.
    tessere: Vec<[u32; 4]>,
    voci: Vec<u32>,
    /// Tessera e voce, nell'ordine dei disegni, e quante ne ha ogni tessera.
    coppie: Vec<(u32, u32)>,
    quante: Vec<u32>,
    lanci: Vec<Lancio>,
}

/// Una scheda video pronta a dipingere elenchi ([`Lista::dipingi_su`]), con la sua copia dello schermo.
pub struct Scheda {
    pub(crate) id: u32,
    programmi: [Pipe; 3],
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

fn byte(v: &[u32]) -> &[u8] {
    // SAFETY: ogni parola sono quattro byte.
    unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 4) }
}

impl Scheda {
    /// `da` è un punto già arrivato di una linea che resta di questa scheda.
    pub fn nuova(gpu: &mut dyn Gpu, da: Point) -> Result<Scheda, Error> {
        let coda = gpu.info().queues.iter().position(|q| q.has(Work::COPY.or(Work::COMPUTE))).ok_or(Error::Unsupported)?;
        let mut pronto = |p: &Shader| gpu.pipeline(p.code().map_err(Error::Program)?);
        let [a, b, c] = pr::programmi();
        let programmi = [pronto(&a)?, pronto(&b)?, pronto(&c)?];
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

    fn immagine(&mut self, gpu: &mut dyn Gpu, b: &Bitmap) -> Result<u32, Ferma> {
        if let Some(da) = self.foto.trova(b.px.ver(), self.giro) {
            return Ok(da);
        }
        let da = self.foto.metti(gpu, b.px.ver(), (b.w * b.h) as u32, self.giro).inspect_err(|_| self.carichi.retain(|c| !matches!(c.0, Pixel::Foto(_))))?;
        self.carichi.push((Pixel::Foto(b.px.clone()), da));
        Ok(da)
    }

    /// Un posto per `n` celle; se la memoria cresce, quelle che c'erano vanno riportate.
    fn celle(&mut self, gpu: &mut dyn Gpu, nome: u64, n: u32) -> Result<u32, Ferma> {
        self.vetri.metti(gpu, nome, n, self.giro).inspect_err(|_| self.carichi.retain(|c| !matches!(c.0, Pixel::Vetro(_))))
    }

    /// Il comando per `d`, che non è una lettera.
    fn comando(&mut self, gpu: &mut dyn Gpu, l: &Lista, d: &Disegno) -> Result<[u32; 16], Ferma> {
        let (mut v, op) = ([0; 16], d.op);
        [v[1], v[2]] = lati(d.area);
        let tinta = |c: Color| velata(c, op);
        // Che cosa fa, il suo rettangolo, e il cuore: per chi ha un buco quello, per gli altri ciò che resta fra i quattro angoli.
        let (mut tipo, mut r, mut buco) = (pr::TINTA, Rect::default(), None);
        match d.cosa {
            Cosa::Piena { r: q, c: [a, b], .. } if a == b => (r, v[3]) = (q, tinta(a)),
            Cosa::Piena { r: q, c: [a, b], .. } => {
                let (m, s) = inverso(q.h.max(2) as u32);
                (tipo, r, v[3], v[12], v[13]) = (pr::SFUMA | s << 8, q, a, b, m);
            }
            Cosa::Filo { r: q, rad, w, c } => (r, v[3], buco) = (q, tinta(c), Some(q.inset(rad.max(w)))),
            Cosa::Ombra { r: q, b, buco: k, c, .. } => (r, v[3], buco) = (q.inset(-b), tinta(c), Some(k)),
            Cosa::Segmento { a, d, rag, c } => {
                let t = Asta::di(d, rag);
                (tipo, v[3]) = (pr::ASTA, tinta(c));
                v[6..12].copy_from_slice(&[a.0 as u32, a.1 as u32, t.dx.to_bits(), t.dy.to_bits(), t.inv.to_bits(), t.e]);
            }
            Cosa::Maschera { c, .. } | Cosa::Scritta { c, .. } => v[3] = tinta(c),
            Cosa::Immagine { ref b, r: q, come, .. } => {
                let (da, bw, bh, w, h) = (self.immagine(gpu, b)?, b.w as u32, b.h as u32, q.w as u32, q.h as u32);
                r = q;
                if let Come::Da(x, y) = come {
                    (tipo, v[12], v[13]) = (pr::POSA, da.wrapping_sub((y as u32).wrapping_mul(bw)).wrapping_sub(x as u32), bw);
                } else {
                    if bw.max(bh) > 0xFFFF || (bw as u64 * w as u64).max(bh as u64 * h as u64) >= 1 << 25 {
                        return Err(Some(Error::Unsupported));
                    }
                    let ((mx, sx), (my, sy)) = (inverso(2 * w), inverso(2 * h));
                    (tipo, v[12], v[13], v[14], v[15]) = (pr::STIRA | sx << 8 | sy << 13, da, bw | bh << 16, mx, my);
                }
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
                (tipo, r, v[3]) = (pr::VETRO | s << 8, q, tinta);
                // Comincia fuori dallo schermo al massimo di una cella, che non è più larga di 32.
                v[12..].copy_from_slice(&[da, (g.w | g.h << 16) as u32, m, (g.x + 128 | (g.y + 128) << 16) as u32]);
            }
            Cosa::Prendi { .. } | Cosa::Rendi { .. } => {}
        }
        if let Some(q) = &d.q {
            [v[4], v[5]] = lati(buco.unwrap_or(r.inset(q.n)).intersect(&Rect::new(0, 0, l.w, l.h)));
            v[6..10].copy_from_slice(&[r.x, r.y, r.w, r.h].map(|v| v as u32));
            (v[10], v[11]) = (self.forma(gpu, q)?, q.n as u32);
        }
        if buco.is_some() {
            tipo |= pr::BUCO;
        }
        if op == 255 && d.cosa.copre().is_some() {
            tipo |= pr::COPRE;
        }
        v[0] = tipo | op << 24;
        Ok(v)
    }

    /// Il comando per l'angolo di lato `n` di `r` a destra e in basso, o no, dei quattro messi via da `da` in poi: per chi li rende,
    /// con la forma `q`.
    fn angolo(&mut self, gpu: &mut dyn Gpu, vede: Rect, (r, n, da): (Rect, i32, u32), lato: [bool; 2], q: Option<&Angolo>) -> Result<[u32; 16], Ferma> {
        let mut v = [0; 16];
        [v[1], v[2]] = lati(vede);
        // Quanto manca al lato, da x e da y: la copertura cresce andando dentro, da qualunque parte si venga.
        let [(x, dx), (y, dy)] = [(lato[0], r.x, r.r()), (lato[1], r.y, r.b())].map(|(oltre, a, b)| if oltre { (b - 1, -1) } else { (-a, 1) });
        let suo = da as i32 + ((lato[0] as i32 + 2 * lato[1] as i32) * n + y) * n + x;
        v[6..9].copy_from_slice(&[suo, dx, dy * n].map(|v| v as u32));
        v[0] = pr::PRENDI;
        if let Some(q) = q {
            (v[0], v[9], v[10]) = (pr::RENDI, self.forma(gpu, q)?.wrapping_add((y * (n + 1) + x) as u32), (dy * (n + 1)) as u32);
        }
        Ok(v)
    }

    /// Scrive l'elenco per le tessere `sporche`.
    fn scrivi(&mut self, gpu: &mut dyn Gpu, l: &Lista, sporche: &[bool]) -> Result<(), Ferma> {
        let b = &mut self.b;
        (b.comandi.clear(), b.lettere.clear(), b.tessere.clear(), b.voci.clear(), b.coppie.clear(), b.lanci.clear(), b.quante.clear());
        b.quante.resize(sporche.len(), 0);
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
                        }
                    }
                    b.coppie.len() > prima
                };
                let numero = self.b.comandi.len() as u32;
                if numero > 0xFFF0 {
                    return Err(Some(Error::NoSpace));
                }
                let una;
                let (lettere, y, base, obliquo) = match d.cosa {
                    Cosa::Scritta { da, n, y, base, obliquo, .. } => (&l.s.lettere[da as usize..][..n as usize], y, base, obliquo),
                    Cosa::Maschera { ref m, x, y, .. } => {
                        una = [(m.clone(), x)];
                        (&una[..], y, 0, 0)
                    }
                    Cosa::Prendi { r, rad, da } | Cosa::Rendi { r, rad, da } => {
                        for lato in [[false, false], [true, false], [false, true], [true, true]] {
                            let (x, y) = (if lato[0] { r.r() - rad } else { r.x }, if lato[1] { r.b() - rad } else { r.y });
                            let vede = Rect::new(x, y, rad, rad).intersect(&d.area);
                            let numero = self.b.comandi.len() as u32;
                            if !vede.is_empty() && posa(&mut self.b, vede, numero, &|_| true) {
                                let c = self.angolo(gpu, vede, (r, rad, da), lato, d.q.as_deref())?;
                                self.b.comandi.push(c);
                            }
                        }
                        continue;
                    }
                    ref cosa => {
                        if posa(&mut self.b, d.area, numero, &|q| cosa.tocca(&d.area.intersect(&q))) {
                            let c = self.comando(gpu, l, d)?;
                            self.b.comandi.push(c);
                        }
                        continue;
                    }
                };
                let mut messe = false;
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
                        let voce = pr::LETTERA | self.b.lettere.len() as u32;
                        if !r.is_empty() && posa(&mut self.b, r, voce, &|_| true) {
                            messe = true;
                            self.lettera(gpu, m, (x + s, y), r, numero)?;
                        }
                    }
                }
                if messe {
                    let c = self.comando(gpu, l, d)?;
                    self.b.comandi.push(c);
                }
            }
            self.b.tessere(l);
        }
        Ok(())
    }

    /// Una lettera: il byte che andrebbe nel pixel (0, 0), dove si vede, il suo comando e quanto è larga la maschera.
    fn lettera(&mut self, gpu: &mut dyn Gpu, m: &Mask, (x, y): (i32, i32), r: Rect, comando: u32) -> Result<(), Ferma> {
        let da = self.forme.di(gpu, self.giro, &m.casella, [&m.a[..]].into_iter())?;
        let da = da.wrapping_sub(((y + m.oy) as u32).wrapping_mul(m.w as u32)).wrapping_sub((x + m.ox) as u32);
        let [h, v] = lati(r);
        self.b.lettere.push([da, h, v, comando | (m.w as u32) << 16]);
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
        let [comandi, lettere] = [b.comandi.as_flattened(), b.lettere.as_flattened()];
        let (nc, nl) = (comandi.len() as u32, lettere.len() as u32);
        let voci = nc + nl + 4 * b.tessere.len() as u32;
        b.tessere.iter_mut().for_each(|t| t[1] += voci);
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
        [byte(comandi), byte(lettere), byte(b.tessere.as_flattened()), byte(&b.voci), &f.nuove].into_iter().chain(carichi).fold(0, |da, v| {
            ram[da..da + v.len()].copy_from_slice(v);
            da + v.len()
        });

        let w = l.w as u32;
        let tutti = [w, lati(Rect::new(0, 0, l.w, l.h))[1], nc + nl, nc];
        let [schermo, vetri] = [&self.schermo, &self.vetri.z].map(|z| z.tutta());
        let memorie = [schermo, self.lista.tutta(), f.z.tutta(), self.foto.z.tutta(), vetri, self.angoli.tutta()];
        let (due, una) = ([schermo, vetri], [vetri]);
        let dopo = |after, before| Cmd::Barrier { after, before };
        let andata = &self.andata;
        let mut c: Vec<Cmd> = copie.iter().filter(|c| c.0.len > 0).map(|&(dst, da)| Cmd::Copy { src: andata.tratto(da, (dst.len / 4) as u32), dst }).collect();
        c.push(dopo(Work::COPY, Work::COMPUTE));
        for t in &b.lanci {
            let (params, bufs) = [(&tutti[..], &memorie[..]), (&t.p, &due), (&t.p[..4], &una)][t.quale];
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
    fn tessere(&mut self, l: &Lista) {
        let (inizio, tutto) = (self.voci.len() as u32, Rect::new(0, 0, l.w, l.h));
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
        // Ora `quante` dice dove finiscono.
        for lancio in 0.. {
            let (primo, mut da) = (self.tessere.len() as u32, inizio);
            for ((_, q), &fine) in tessere(l.tw, tutto).zip(&self.quante) {
                let v = da + lancio * pr::VOCI;
                if v < fine {
                    // La prima voce, se copre tutta la tessera con un colore o coi pixel di un'immagine, è il suo fondo.
                    let prima = self.comandi.get(self.voci[v as usize] as usize).filter(|c| c[0] & pr::COPRE != 0 && pr::liscio(q.intersect(&tutto), &c[1..3], &c[4..6]));
                    let fondo = prima.and_then(|c| match c[0] & 15 {
                        pr::TINTA => Some((0, c[3])),
                        pr::POSA if c[13] < pr::SOTTO => Some((c[13], c[12])),
                        _ => None,
                    });
                    let n = (fine - v).min(pr::VOCI);
                    self.tessere.push(match fondo {
                        Some((passo, a)) => [lati(q)[0], v + 1, n - 1 | passo << 12, a],
                        None => [lati(q)[0], v, n | pr::SOTTO << 12, 0],
                    });
                }
                da = fine;
            }
            let n = self.tessere.len() as u32 - primo;
            if n == 0 {
                break;
            }
            self.lanci.push(Lancio { quale: pr::DIPINGE, p: [0; 9], primo: primo << (2 * LATO), fili: n << (2 * LATO) });
        }
        self.quante.fill(0);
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
                if self.w.max(self.h) > pr::MISURA {
                    return Err(Error::Unsupported);
                }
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
