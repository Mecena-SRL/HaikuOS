//! Fusion GPU (docs/fusion-gpu.md). Più dispositivi di calcolo diversi (GPU discrete di marche
//! diverse, GPU integrata, CPU) lavorano insieme **a livello di lavori**, non dentro un fotogramma.
//!
//! - `model`: dispositivo misurato, costo per unità, livelli (prestazioni, efficienza, supporto),
//!   divisione proporzionale di un lavoro, budget di potenza e di energia.
//! - `msg`: messaggi a coda fissa tra coordinatore e microkernel di risorsa, fence, lavoro di prova.
//! - `coord`: microkernel coordinatore sul contratto `haiku-mk`: sonda, pianifica, invia, ruba
//!   lavoro, recupera i guasti, impara con il `Tuner` di `haiku-profile`.
//! - `simdev`: dispositivi simulati (tre GPU e una CPU) per i test sull'host.
//!
//! Regole: solo interi, nessun heap, nessun I/O. Il monolite concede quote e permessi (`Grant`);
//! le scelte le fa il coordinatore. Tutti i numeri dei dispositivi simulati sono **da verificare**.
#![cfg_attr(not(test), no_std)]

pub mod coord;
pub mod model;
pub mod msg;
pub mod simdev;

pub use coord::{Coordinator, DevState, FusionError, Grant, Report, FUSION};
pub use model::{
    levels, plan, Cand, DevClass, DevId, DeviceSpec, Intent, Job, Level, Measure, Plan, PlanError, Strategy, MAX_DEV,
};
pub use msg::{range_sum, unit_value, Backend, Fence, FromDevice, ToDevice};

pub mod resize;
