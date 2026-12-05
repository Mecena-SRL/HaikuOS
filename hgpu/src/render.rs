//! Primo pass di rasterizzazione di HaikuOS, con backend CPU di riferimento.
//!
//! Vertici già trasformati in coordinate schermo; disegno a triangoli, UV affini, texture
//! nearest e test di profondità. Colore e profondità sono buffer del chiamante. Il formato
//! non è un protocollo GPU: un backend hardware potrà esporre la stessa semantica senza
//! dover leggere i buffer della GPU sulla CPU.

/// Limite per lato delle superfici di questo backend.
pub const MAX_SIDE: u16 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// Lato nullo, oltre il limite, o superficie non rappresentabile in `usize`.
    InvalidSize,
    /// Il buffer non contiene tutti i pixel dichiarati.
    BufferTooSmall,
    /// Un peso reciproco prospettico è nullo o supera il limite del pass.
    PerspectiveWeight,
}

/// Pixel RGBA8: da meno a più significativo, rosso, verde, blu, alfa.
/// Alfa viene copiata senza blending.
pub type Rgba8 = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vertex {
    /// Coordinate schermo intere. Origine in alto a sinistra; x a destra, y in basso.
    pub x: i16,
    pub y: i16,
    /// Distanza normalizzata: più piccolo passa; `u16::MAX` è il valore di clear.
    pub z: u16,
    /// Coordinate texture normalizzate: 0 e 65535 sono i texel estremi.
    pub u: u16,
    pub v: u16,
}

/// Vertice già proiettato. `inv_w` rappresenta un multiplo comune di 1/w:
/// contano i rapporti tra i pesi, non l'unità. La proiezione e il clipping
/// omogeneo restano al chiamante. La profondità z è già quella di finestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerspectiveVertex {
    pub screen: Vertex,
    pub inv_w: u16,
}

/// Limite scelto perché pesi, attributi e arrotondamento entrino in u64
/// anche per i triangoli più grandi rappresentabili con coordinate i16.
pub const MAX_INV_W: u16 = 16_384;

fn len(width: u16, height: u16) -> Result<usize, RenderError> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(RenderError::InvalidSize);
    }
    (width as usize)
        .checked_mul(height as usize)
        .ok_or(RenderError::InvalidSize)
}

/// Texture RGBA8 a righe contigue; non possiede né copia i pixel.
pub struct Texture<'a> {
    width: u16,
    height: u16,
    texels: &'a [Rgba8],
}

impl<'a> Texture<'a> {
    pub fn new(width: u16, height: u16, texels: &'a [Rgba8]) -> Result<Self, RenderError> {
        let n = len(width, height)?;
        let texels = texels.get(..n).ok_or(RenderError::BufferTooSmall)?;
        Ok(Self {
            width,
            height,
            texels,
        })
    }

    pub const fn extent(&self) -> [u16; 2] {
        [self.width, self.height]
    }

    /// I soli texel della superficie dichiarata, senza l'eventuale coda del buffer.
    pub const fn texels(&self) -> &'a [Rgba8] {
        self.texels
    }

    fn sample(&self, u: u16, v: u16) -> Rgba8 {
        let nearest = |p: u16, size: u16| (u32::from(p) * u32::from(size - 1) + 32_767) / 65_535;
        let x = nearest(u, self.width) as usize;
        let y = nearest(v, self.height) as usize;
        self.texels[y * usize::from(self.width) + x]
    }
}

/// Superficie CPU di riferimento, RGBA8 + profondità a 16 bit, a righe contigue.
/// Non contiene memoria propria; lascia intatti eventuali elementi oltre width × height.
pub struct CpuPass<'a> {
    width: u16,
    height: u16,
    color: &'a mut [Rgba8],
    depth: &'a mut [u16],
}

impl<'a> CpuPass<'a> {
    pub fn new(
        width: u16,
        height: u16,
        color: &'a mut [Rgba8],
        depth: &'a mut [u16],
    ) -> Result<Self, RenderError> {
        let n = len(width, height)?;
        let color = color.get_mut(..n).ok_or(RenderError::BufferTooSmall)?;
        let depth = depth.get_mut(..n).ok_or(RenderError::BufferTooSmall)?;
        Ok(Self {
            width,
            height,
            color,
            depth,
        })
    }

    /// Svuota il colore e porta ogni pixel alla profondità più lontana.
    pub fn clear(&mut self, color: Rgba8) {
        self.clear_attachments(Some(color), Some(u16::MAX));
    }

    pub(crate) fn clear_attachments(&mut self, color: Option<Rgba8>, depth: Option<u16>) {
        if let Some(color) = color {
            self.color.fill(color);
        }
        if let Some(depth) = depth {
            self.depth.fill(depth);
        }
    }

    /// Campiona al centro del pixel, con regola top-left: due triangoli adiacenti non
    /// lasciano buchi o disegnano due volte il bordo comune. Entrambi i versi sono accettati.
    pub fn draw_triangle(&mut self, vertices: [Vertex; 3], texture: &Texture<'_>) {
        self.draw_inner::<false>(vertices, [1; 3], texture);
    }

    /// Interpolazione prospettica delle UV, non della profondità di finestra.
    /// Tutti i pesi sono verificati prima di scrivere colore o profondità.
    pub fn draw_triangle_perspective(&mut self, vertices: [PerspectiveVertex; 3], texture: &Texture<'_>)
        -> Result<(), RenderError>
    {
        let w = vertices.map(|v| v.inv_w);
        if w.iter().any(|&v| v == 0 || v > MAX_INV_W) { return Err(RenderError::PerspectiveWeight); }
        self.draw_checked_perspective(vertices.map(|v| v.screen), w, texture);
        Ok(())
    }

    pub(crate) fn draw_checked_perspective(&mut self, screen: [Vertex; 3], w: [u16; 3], texture: &Texture<'_>) {
        if w[0] == w[1] && w[1] == w[2] {
            self.draw_triangle(screen, texture);
        } else {
            self.draw_inner::<true>(screen, w, texture);
        }
    }

    fn draw_inner<const PERSPECTIVE: bool>(&mut self, vertices: [Vertex; 3], mut inv_w: [u16; 3],
                                          texture: &Texture<'_>) {
        let [a, mut b, mut c] = vertices;
        let mut area = Edge::new(a, b).at(i64::from(c.x) * 2, i64::from(c.y) * 2);
        if area == 0 {
            return;
        }
        if area < 0 {
            core::mem::swap(&mut b, &mut c);
            if PERSPECTIVE { inv_w.swap(1, 2); }
            area = -area;
        }

        let min_x = i32::from(a.x.min(b.x).min(c.x)).max(0);
        let min_y = i32::from(a.y.min(b.y).min(c.y)).max(0);
        let max_x = i32::from(a.x.max(b.x).max(c.x)).min(i32::from(self.width));
        let max_y = i32::from(a.y.max(b.y).max(c.y)).min(i32::from(self.height));
        if min_x >= max_x || min_y >= max_y {
            return;
        }

        let edges = [Edge::new(b, c), Edge::new(c, a), Edge::new(a, b)];
        let sx = i64::from(min_x) * 2 + 1;
        let sy = i64::from(min_y) * 2 + 1;
        let mut row = edges.map(|edge| edge.at(sx, sy));
        let stride = usize::from(self.width);
        for y in min_y..max_y {
            let mut w = row;
            let mut idx = y as usize * stride + min_x as usize;
            for _x in min_x..max_x {
                if edges[0].contains(w[0]) && edges[1].contains(w[1]) && edges[2].contains(w[2]) {
                    // Coordinate di partenza i16; area e pesi × attributi u16 rientrano in i64.
                    let interp = |p: u16, q: u16, r: u16| {
                        ((w[0] * i64::from(p)
                            + w[1] * i64::from(q)
                            + w[2] * i64::from(r)
                            + area / 2)
                            / area) as u16
                    };
                    let z = interp(a.z, b.z, c.z);
                    if z < self.depth[idx] {
                        self.depth[idx] = z;
                        let (u, v) = if PERSPECTIVE {
                            // Ogni w[i] è non negativo e la somma è area < 2^34.
                            // 1/w <= 2^14; la somma pesata per un u16 e il
                            // margine di arrotondamento restano sotto 2^64.
                            let [wa, wb, wc] = core::array::from_fn(|i| w[i] as u64 * u64::from(inv_w[i]));
                            let denom = wa + wb + wc;
                            let attr = |x: u16, y: u16, z: u16| {
                                ((wa * u64::from(x) + wb * u64::from(y) + wc * u64::from(z) + denom / 2) / denom) as u16
                            };
                            (attr(a.u, b.u, c.u), attr(a.v, b.v, c.v))
                        } else {
                            (interp(a.u, b.u, c.u), interp(a.v, b.v, c.v))
                        };
                        self.color[idx] = texture.sample(u, v);
                    }
                }
                idx += 1;
                for i in 0..3 {
                    w[i] -= edges[i].dy * 2;
                }
            }
            for i in 0..3 {
                row[i] += edges[i].dx * 2;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    x: i64,
    y: i64,
    dx: i64,
    dy: i64,
    top_left: bool,
}

impl Edge {
    fn new(a: Vertex, b: Vertex) -> Self {
        let x = i64::from(a.x) * 2;
        let y = i64::from(a.y) * 2;
        let dx = i64::from(b.x) * 2 - x;
        let dy = i64::from(b.y) * 2 - y;
        Self {
            x,
            y,
            dx,
            dy,
            top_left: dy < 0 || (dy == 0 && dx > 0),
        }
    }

    fn at(self, x: i64, y: i64) -> i64 {
        self.dx * (y - self.y) - self.dy * (x - self.x)
    }

    fn contains(self, w: i64) -> bool {
        w > 0 || (w == 0 && self.top_left)
    }
}
