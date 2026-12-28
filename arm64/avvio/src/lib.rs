//! Parte del caricatore UEFI che non tocca il firmware, provata sull'host: dalle tabelle ACPI al device
//! tree che il kernel ARM64 sa leggere (docs/arm64-avvio.md).
#![no_std]

extern crate alloc;

pub mod acpi;
pub mod fdt;
