//! Registrazione esplicita di un pass grafico nel buffer del chiamante. Il pass
//! è immutabile dopo la registrazione e tutte le sue risorse vengono validate
//! prima che un backend inizi a scrivere sugli attachment.
//!
//! Contratto Rust locale, non un formato su filo né un ABI di sistema. I riferimenti
//! restano prestati al chiamante: non sono handle GPU o un permesso d'accesso.

use crate::render::{CpuPass, Rgba8, Texture, Vertex, MAX_INV_W};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOp<T> {
    /// Conserva il contenuto dell'attachment.
    Load,
    /// Inizializza l'attachment prima dei draw.
    Clear(T),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassDesc {
    pub color: LoadOp<Rgba8>,
    pub depth: LoadOp<u16>,
}

impl PassDesc {
    /// Conserva colore e profondità.
    pub const LOAD: Self = Self {
        color: LoadOp::Load,
        depth: LoadOp::Load,
    };

    /// Inizializza entrambi gli attachment come `CpuPass::clear`.
    pub const fn clear(color: Rgba8) -> Self {
        Self {
            color: LoadOp::Clear(color),
            depth: LoadOp::Clear(u16::MAX),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Seleziona una texture dalla tabella del pass, a partire da zero.
    BindTexture(u16),
    /// Lista non indicizzata di triangoli; `count` deve essere un multiplo positivo di tre.
    Draw { first: u32, count: u32 },
    /// I pesi reciproci sono una vista parallela alla tabella di vertici.
    DrawPerspective { first: u32, count: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecorderFull;

/// Registratore senza allocazione. La capacità è esattamente quella del buffer del
/// chiamante; i comandi oltre capacità sono rifiutati senza cambiare quelli registrati.
pub struct Recorder<'a> {
    desc: PassDesc,
    storage: &'a mut [Command],
    len: usize,
}

impl<'a> Recorder<'a> {
    pub fn new(desc: PassDesc, storage: &'a mut [Command]) -> Self {
        Self {
            desc,
            storage,
            len: 0,
        }
    }

    pub fn push(&mut self, command: Command) -> Result<(), RecorderFull> {
        let slot = self.storage.get_mut(self.len).ok_or(RecorderFull)?;
        *slot = command;
        self.len += 1;
        Ok(())
    }

    pub fn finish(self) -> RenderPass<'a> {
        RenderPass::new(self.desc, &self.storage[..self.len])
    }
}

/// Pass registrato. È possibile registrarlo una volta e validarlo con tabelle di
/// risorse diverse, senza copiare né la lista dei comandi né le risorse.
pub struct RenderPass<'a> {
    desc: PassDesc,
    commands: &'a [Command],
}

#[derive(Clone, Copy)]
pub struct Bindings<'a> {
    pub vertices: &'a [Vertex],
    pub textures: &'a [Texture<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmitError {
    pub command: usize,
    pub kind: ErrorKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    TextureOutOfBounds,
    TextureNotBound,
    InvalidVertexCount,
    VertexRangeOutOfBounds,
    PerspectiveRangeOutOfBounds,
    InvalidPerspectiveWeight,
}

impl<'a> RenderPass<'a> {
    pub const fn new(desc: PassDesc, commands: &'a [Command]) -> Self {
        Self { desc, commands }
    }

    /// Controlla tutta la lista, in ordine. Il risultato mantiene prestati comandi,
    /// texture e vertici per evitare cambiamenti tra validazione e invio.
    pub fn validate<'b>(
        &self,
        resources: Bindings<'b>,
    ) -> Result<ValidatedPass<'a, 'b>, SubmitError> {
        self.validate_with_perspective(resources, &[])
    }

    /// Valida anche la vista parallela dei pesi di prospettiva, se usata.
    pub fn validate_with_perspective<'b>(
        &self,
        resources: Bindings<'b>,
        inv_w: &'b [u16],
    ) -> Result<ValidatedPass<'a, 'b>, SubmitError> {
        let mut bound = false;
        for (command, op) in self.commands.iter().enumerate() {
            let error = |kind| SubmitError { command, kind };
            match *op {
                Command::BindTexture(i) => {
                    if resources.textures.get(usize::from(i)).is_none() {
                        return Err(error(ErrorKind::TextureOutOfBounds));
                    }
                    bound = true;
                }
                Command::Draw { first, count } | Command::DrawPerspective { first, count } => {
                    if !bound {
                        return Err(error(ErrorKind::TextureNotBound));
                    }
                    if count == 0 || count % 3 != 0 {
                        return Err(error(ErrorKind::InvalidVertexCount));
                    }
                    if vertex_slice(resources.vertices, first, count).is_none() {
                        return Err(error(ErrorKind::VertexRangeOutOfBounds));
                    }
                    if matches!(op, Command::DrawPerspective { .. }) {
                        let weights = vertex_slice(inv_w, first, count)
                            .ok_or_else(|| error(ErrorKind::PerspectiveRangeOutOfBounds))?;
                        if weights.iter().any(|&v| v == 0 || v > MAX_INV_W) {
                            return Err(error(ErrorKind::InvalidPerspectiveWeight));
                        }
                    }
                }
            }
        }
        Ok(ValidatedPass {
            desc: self.desc,
            commands: self.commands,
            resources,
            inv_w,
        })
    }
}

/// Usa addizione e conversioni controllate per mantenere la stessa semantica
/// sui target a 32 bit e su quelli a 64 bit, anche per input al limite.
fn vertex_slice<T>(vertices: &[T], first: u32, count: u32) -> Option<&[T]> {
    let end = usize::try_from(first.checked_add(count)?).ok()?;
    let first = usize::try_from(first).ok()?;
    vertices.get(first..end)
}

pub struct ValidatedPass<'a, 'b> {
    desc: PassDesc,
    commands: &'a [Command],
    resources: Bindings<'b>,
    inv_w: &'b [u16],
}

pub struct Draw<'a> {
    /// Multiplo positivo di tre vertici, in ordine di disegno.
    pub vertices: &'a [Vertex],
    /// None per il vecchio percorso affine.
    pub inv_w: Option<&'a [u16]>,
    pub texture: &'a Texture<'a>,
}

impl<'a, 'b> ValidatedPass<'a, 'b> {
    pub const fn desc(&self) -> PassDesc {
        self.desc
    }

    /// I backend ricevono le risorse già risolte e vedono i draw in ordine.
    pub fn draws(&self) -> impl Iterator<Item = Draw<'b>> + '_ {
        let mut texture = None;
        self.commands
            .iter()
            .filter_map(move |command| match *command {
                Command::BindTexture(i) => {
                    texture = Some(&self.resources.textures[usize::from(i)]);
                    None
                }
                Command::Draw { first, count } | Command::DrawPerspective { first, count } => {
                    Some(Draw {
                        vertices: vertex_slice(self.resources.vertices, first, count)
                            .expect("validated vertex range"),
                        inv_w: matches!(command, Command::DrawPerspective { .. }).then(|| {
                            vertex_slice(self.inv_w, first, count)
                                .expect("validated perspective range")
                        }),
                        texture: texture.expect("validated texture binding"),
                    })
                }
            })
    }
}

impl CpuPass<'_> {
    /// Invio sincrono del backend CPU. Ogni errore di validazione lascia sia
    /// il colore sia la profondità immutati, anche se il pass richiedeva un clear.
    pub fn submit(
        &mut self,
        pass: &RenderPass<'_>,
        resources: Bindings<'_>,
    ) -> Result<(), SubmitError> {
        self.execute(&pass.validate(resources)?);
        Ok(())
    }

    pub fn submit_with_perspective(
        &mut self,
        pass: &RenderPass<'_>,
        resources: Bindings<'_>,
        inv_w: &[u16],
    ) -> Result<(), SubmitError> {
        self.execute(&pass.validate_with_perspective(resources, inv_w)?);
        Ok(())
    }

    /// Esegue un pass già validato. Non alloca e non modifica le tabelle delle risorse.
    pub fn execute(&mut self, pass: &ValidatedPass<'_, '_>) {
        let desc = pass.desc();
        let as_option = |op| match op {
            LoadOp::Load => None,
            LoadOp::Clear(value) => Some(value),
        };
        // Colore e profondità hanno tipi diversi: i due LoadOp sono indipendenti.
        let depth = match desc.depth {
            LoadOp::Load => None,
            LoadOp::Clear(value) => Some(value),
        };
        self.clear_attachments(as_option(desc.color), depth);
        for draw in pass.draws() {
            if let Some(weights) = draw.inv_w {
                for (triangle, w) in draw.vertices.chunks_exact(3).zip(weights.chunks_exact(3)) {
                    self.draw_checked_perspective(
                        [triangle[0], triangle[1], triangle[2]],
                        [w[0], w[1], w[2]],
                        draw.texture,
                    );
                }
            } else {
                for triangle in draw.vertices.chunks_exact(3) {
                    self.draw_triangle([triangle[0], triangle[1], triangle[2]], draw.texture);
                }
            }
        }
    }
}
