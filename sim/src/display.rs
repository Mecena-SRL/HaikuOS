//! Schermo del telefono nel simulatore: profilo verticale e orizzontale, memoria del framebuffer,
//! controllo dei bersagli touch. Il bersaglio minimo di 48 px è una stima **da verificare** sul
//! display reale. Nessun hardware. Regole: docs/phone.md (sezione 3).

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};

pub const DISPLAY_MANIFEST: Manifest = Manifest {
    name: "display-framebuffer-generic",
    kind: Kind::Gpu,
    archs: &[Arch::Arm64],
    required: false,
    bytes: 8 * 1024,
    queue_depth: 0,
    deps: &[Kind::Memory],
};

/// RGB565: due byte per pixel.
pub const BYTES_PER_PIXEL: usize = 2;
/// Lato minimo di un bersaglio touch, in pixel (**da verificare**).
pub const TOUCH_MIN_PX: u32 = 48;
/// Profilo del tablet orizzontale da 10 pollici (**da verificare**: dimensioni reali).
pub const TABLET_LANDSCAPE: Mode = Mode { width: 1280, height: 800, orientation: Orientation::Landscape };
/// Profilo del telefono verticale da 5 pollici (**da verificare**: dimensioni reali).
pub const PHONE_PORTRAIT: Mode = Mode { width: 480, height: 800, orientation: Orientation::Portrait };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
}

impl Mode {
    /// Memoria del framebuffer in byte.
    pub fn fb_bytes(&self) -> usize {
        self.width as usize * self.height as usize * BYTES_PER_PIXEL
    }

    /// Stesso schermo girato di 90 gradi: larghezza e altezza scambiate.
    pub fn rotated(&self) -> Mode {
        let orientation = match self.orientation {
            Orientation::Portrait => Orientation::Landscape,
            Orientation::Landscape => Orientation::Portrait,
        };
        Mode { width: self.height, height: self.width, orientation }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayError {
    /// Framebuffer più grande del budget di memoria assegnato.
    NoMemory,
    /// Bersaglio touch sotto il minimo.
    TargetTooSmall,
    /// Bersaglio fuori dallo schermo.
    OutOfScreen,
}

/// Controlla un bersaglio touch rispetto alla modalità attiva.
pub fn check_target(m: &Mode, t: Target) -> Result<(), DisplayError> {
    if t.w < TOUCH_MIN_PX || t.h < TOUCH_MIN_PX {
        return Err(DisplayError::TargetTooSmall);
    }
    if t.x + t.w > m.width || t.y + t.h > m.height {
        return Err(DisplayError::OutOfScreen);
    }
    Ok(())
}

pub struct Display {
    mode: Mode,
}

impl Display {
    /// Il framebuffer deve entrare nel budget di memoria assegnato dal monolite.
    pub fn new(mode: Mode, budget: usize) -> Result<Self, DisplayError> {
        if mode.fb_bytes() > budget {
            return Err(DisplayError::NoMemory);
        }
        Ok(Display { mode })
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Gira lo schermo. La memoria non cambia: stessi byte.
    pub fn rotate(&mut self) {
        self.mode = self.mode.rotated();
    }
}

impl Microkernel for Display {
    fn manifest(&self) -> Manifest {
        DISPLAY_MANIFEST
    }
    fn status(&self) -> Status {
        Status::Ready
    }
}
