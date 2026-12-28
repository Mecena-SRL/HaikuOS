//! Motore grafico NVIDIA (GR), dal Maxwell 2 alle Turing, senza I/O: quello che si calcola dai registri letti e le
//! sequenze da scrivere, portati da nouveau (`nvkm/engine/gr`, Copyright 2012 Red Hat Inc.,
//! licenza MIT, testo in `docs/linux-sources.md`). Il driver
//! (`gpudrv/src/nvidia/chip.rs`) fa le letture e le scritture; qui solo dati e conti, provati
//! sull'originale C.
#![no_std]

pub mod ctx;
pub mod init;
pub mod topo;
