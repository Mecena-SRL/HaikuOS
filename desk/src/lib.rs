//! Ambiente grafico di HaikuOS configurato dal configuratore (design/configurator):
//! compositore software RGBA, barra dei menu, dock, finestre, spazi, app di sistema.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

pub mod art;
pub mod banco;
pub mod brani;
pub mod art_gpu;
pub mod celle;
pub mod segni;
pub mod config;
pub use haiku_testo::diff;
pub mod icons;
pub mod input;
pub mod keyboard;
pub mod lang;
pub mod linux;
pub mod vie;
pub mod vpn;
pub mod wifi;
pub mod bluetooth;
pub mod vt;
pub mod net;
pub mod officina;
pub mod pacchetti;
pub mod paint;
pub mod perms;
pub mod player;
pub mod messaggi_dati;
pub mod password_dati;
pub mod setup;
pub mod sigilli;
pub mod sysinfo;
pub mod rcache;
pub mod text;
pub mod tastierino;
pub mod theme;
pub mod anteprima;
pub mod app;
pub mod archivi;
pub mod apps;
pub mod desk;
pub mod exe;
pub mod fs;
pub mod figure;
pub mod importa;
pub mod lato;
pub mod gruppo;
pub mod elenco;
pub mod stampa;
pub mod stile;
pub mod suono;
pub mod ui;
pub mod updates;
pub mod verbs;

pub use desk::{Desk, Overlay, Time};
pub use hdraw::{geom, raster};
