//! Dati delle letture: il monolite copia solo nella pagina dell'app, con i suoi limiti.
use haiku_caps::Caps;
use haiku_mk::sandbox::{content_with_data, AppManifest, Call, Deny, Reply, Sandboxes, Source, DATA_BYTES};
use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};

/// Fonte di prova: un file con contenuto fisso.
struct Fs(Vec<u8>);
impl Source for Fs {
    fn read(&mut self, _app: u8, file: u32, out: &mut [u8]) -> Option<usize> {
        if file != 7 {
            return None;
        }
        let n = out.len().min(self.0.len());
        out[..n].copy_from_slice(&self.0[..n]);
        Some(n)
    }
}

fn setup() -> (Sandboxes<4>, Ledger<4>, Bus<4, 4>) {
    let r = |c, g, ram, v| Res { cpu_threads: c, gpu_pct: g, ram_kb: ram, vram_kb: v };
    let mut q = Ledger::<4>::new(r(8, 100, 1 << 20, 1 << 19), 10, Res::default());
    let mut bus = Bus::<4, 4>::new(4);
    let mut sb = Sandboxes::<4>::default();
    let m = AppManifest {
        name: "lettore",
        caps: Caps::FS_READ,
        min: r(1, 0, 4096, 0),
        max: r(8, 100, 1 << 20, 1 << 19),
    };
    sb.launch(&mut q, &mut bus, 1, &m).expect("avvio");
    (sb, q, bus)
}

#[test]
fn lettura_copia_nella_pagina_dell_app() {
    let (sb, _q, _bus) = setup();
    let mut fs = Fs(b"ciao mondo".to_vec());
    let mut page = vec![0u8; DATA_BYTES];
    let r = content_with_data(&sb, &mut fs, 1, Call::Read { file: 7, len: 64 }, &mut page);
    assert_eq!(r, Reply::Data(10));
    assert_eq!(&page[..10], b"ciao mondo");
    assert_eq!(page[10], 0, "oltre i dati la pagina non viene toccata");
}

#[test]
fn file_inesistente_e_errore_pulito() {
    let (sb, _q, _bus) = setup();
    let mut fs = Fs(b"x".to_vec());
    let mut page = vec![0u8; DATA_BYTES];
    let r = content_with_data(&sb, &mut fs, 1, Call::Read { file: 99, len: 8 }, &mut page);
    assert_eq!(r, Reply::Denied(Deny::BadCall));
}

#[test]
fn senza_permesso_nessuna_copia() {
    let (sb, _q, _bus) = setup();
    let mut fs = Fs(b"segreto".to_vec());
    let mut page = vec![0u8; DATA_BYTES];
    let r = content_with_data(&sb, &mut fs, 1, Call::Send { len: 10 }, &mut page);
    assert_eq!(r, Reply::Denied(Deny::NoPerm));
    assert!(page.iter().all(|&b| b == 0));
}

#[test]
fn pagina_piu_corta_del_limite_non_va_in_panico() {
    let (sb, _q, _bus) = setup();
    let mut fs = Fs(vec![1; 100]);
    let mut page = vec![0u8; 16];
    let r = content_with_data(&sb, &mut fs, 1, Call::Read { file: 7, len: 64 }, &mut page);
    assert_eq!(r, Reply::Denied(Deny::BadCall));
}

#[test]
fn codifica_data_round_trip() {
    assert_eq!(Reply::decode(&Reply::Data(4096).encode()), Some(Reply::Data(4096)));
}
