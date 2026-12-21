//! Primo lavoro multimediale pianificato con Fusion: resize nearest RGBA8 per fasce.
//!
//! Pure Rust, nessun heap e nessun I/O. Il driver fornisce misure e traffico per
//! dispositivo. Il piano non implica che un driver possa eseguire il lavoro:
//! si passano solo backend pronti, abilitati e compatibili con questa operazione.

use crate::model::{self, Cand, DevId, Intent, Job, Measure, PlanError, Strategy, MAX_DEV};
use crate::Grant;

/// Limite del formato di indirizzamento byte dei buffer del backend TGSI.
const MAX_PIXELS: u32 = u32::MAX / 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSize {
    width: u16,
    height: u16,
}

impl FrameSize {
    pub fn new(width: u16, height: u16) -> Result<Self, ResizeError> {
        let n = u32::from(width) * u32::from(height);
        if n == 0 || n > MAX_PIXELS || usize::try_from(n).is_err() {
            return Err(ResizeError::Dimensions);
        }
        Ok(Self { width, height })
    }

    pub const fn width(self) -> u16 { self.width }
    pub const fn height(self) -> u16 { self.height }
    pub fn pixels(self) -> usize { usize::from(self.width) * usize::from(self.height) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resize {
    pub src: FrameSize,
    pub dst: FrameSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeError {
    Dimensions,
    Rows,
    BufferSize,
    Profile,
    Plan(PlanError),
    Deadline { estimated_ns: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Traffic {
    /// Upload/download del buffer intero per questo backend; zero se già locale.
    pub fixed_bytes: u64,
    /// Byte marginali per fascia, espressi per riga in uscita.
    pub bytes_per_row: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: DevId,
    /// Misura relativa al resize di una riga, non alla sonda splitmix.
    pub measure: Measure,
    pub copy_engine: bool,
    pub traffic: Traffic,
    /// Attesa stimata per lavori già in coda, separata dall'avvio di questo lavoro.
    pub queued_ns: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub intent: Intent,
    pub strategy: Strategy,
    pub min_rows: u16,
    pub energy_cap_uj: u64,
    /// Tempo massimo stimato, non garanzia real-time.
    pub deadline_ns: Option<u64>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            intent: Intent::Fast,
            strategy: Strategy::All,
            min_rows: 1,
            energy_cap_uj: 0,
            deadline_ns: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stripe {
    pub device: DevId,
    pub from_row: u16,
    pub to_row: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizePlan {
    estimate: model::Plan,
    stripes: [Stripe; MAX_DEV],
}

impl ResizePlan {
    pub fn estimate(&self) -> &model::Plan { &self.estimate }

    pub fn stripes(&self) -> &[Stripe] {
        &self.stripes[..self.estimate.devices]
    }
}

impl Resize {
    pub fn plan(
        self,
        profiles: &[Profile],
        grant: Grant,
        options: Options,
    ) -> Result<ResizePlan, ResizeError> {
        let mut candidates = [Cand { id: 0, unit_ps: 0, launch_ns: 0, power_mw: 0 }; MAX_DEV];
        let (mut seen, mut count) = (0u8, 0usize);
        for p in profiles {
            if p.id >= MAX_DEV || p.measure.ps_per_unit == 0 || seen & (1 << p.id) != 0 {
                return Err(ResizeError::Profile);
            }
            seen |= 1 << p.id;
            if grant.devices & (1 << p.id) == 0 {
                continue;
            }
            // L'upload iniziale deve finire prima che parta il lavoro. Solo il
            // traffico per riga può sovrapporsi al calcolo via motore di copia.
            let fixed_ns = p.measure.xfer_ps(p.traffic.fixed_bytes).div_ceil(1000);
            candidates[count] = Cand {
                id: p.id,
                unit_ps: p.measure.unit_ps(p.traffic.bytes_per_row, p.copy_engine),
                launch_ns: p.queued_ns.saturating_add(p.measure.launch_ns).saturating_add(fixed_ns),
                power_mw: p.measure.power_mw,
            };
            count += 1;
        }
        let job = Job {
            units: u64::from(self.dst.height),
            min_part: u64::from(options.min_rows.max(1)),
            intent: options.intent,
            energy_cap_uj: options.energy_cap_uj,
            ..Job::new(u64::from(self.dst.height), 0)
        };
        let estimate = model::plan(&candidates[..count], &job, options.strategy, grant.power_cap_mw)
            .map_err(ResizeError::Plan)?;
        if let Some(deadline) = options.deadline_ns {
            if estimate.est_ns > deadline {
                return Err(ResizeError::Deadline { estimated_ns: estimate.est_ns });
            }
        }
        let mut stripes = [Stripe { device: 0, from_row: 0, to_row: 0 }; MAX_DEV];
        let mut from_row = 0u16;
        for (i, &id) in estimate.order[..estimate.devices].iter().enumerate() {
            let to_row = from_row + estimate.share[id] as u16;
            stripes[i] = Stripe { device: id, from_row, to_row };
            from_row = to_row;
        }
        debug_assert_eq!(from_row, self.dst.height);
        Ok(ResizePlan { estimate, stripes })
    }

    /// Backend CPU di riferimento. Input e output sono parole RGBA8, file di
    /// pixel in righe contigue; l'output inizia dalla prima riga della fascia.
    /// La divisione orizzontale è sostituita da un accumulatore intero.
    pub fn cpu(self, src: &[u32], dst_stripe: &mut [u32], from: u16, to: u16) -> Result<(), ResizeError> {
        if from >= to || to > self.dst.height {
            return Err(ResizeError::Rows);
        }
        let sw = usize::from(self.src.width);
        let dw = usize::from(self.dst.width);
        if src.len() != self.src.pixels() || dst_stripe.len() != dw * usize::from(to - from) {
            return Err(ResizeError::BufferSize);
        }
        if self.src == self.dst {
            dst_stripe.copy_from_slice(&src[usize::from(from) * sw..usize::from(to) * sw]);
            return Ok(());
        }
        let sw32 = u32::from(self.src.width);
        let dw32 = u32::from(self.dst.width);
        let (step, tail) = (sw32 / dw32, sw32 % dw32);
        for (y, dst) in (from..to).zip(dst_stripe.chunks_exact_mut(dw)) {
            let source_y = u32::from(y) * u32::from(self.src.height) / u32::from(self.dst.height);
            let start = source_y as usize * sw;
            let source = &src[start..start + sw];
            if tail == 0 {
                // Rapporto intero (es. 4K→1080p): niente fase né divisioni nel ciclo caldo.
                for (out, pixel) in dst.iter_mut().zip(source.iter().step_by(step as usize)) {
                    *out = *pixel;
                }
                continue;
            }
            let (mut x, mut phase) = (0u32, 0u32);
            for out in dst {
                *out = source[x as usize];
                phase += tail;
                let carry = u32::from(phase >= dw32);
                phase -= carry * dw32;
                x += step + carry;
            }
        }
        Ok(())
    }
}
