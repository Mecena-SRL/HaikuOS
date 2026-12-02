//! Driver GPU simulato dietro il canale: richieste dal monolite (ep 0), completamenti di ritorno.
use haiku_mk::bus::{Bus, BusError};
use haiku_mk::{Arch, Driver, Error, Kind, Manifest, Request};

const MONO: u8 = 0;
const GPU: u8 = 1;
const NET: u8 = 2;

const GPU_MANIFEST: Manifest = Manifest {
    name: "gpu-sim",
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 0,
    queue_depth: 8,
    deps: &[],
};

fn enc_req(r: Request) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[..8].copy_from_slice(&r.id.to_le_bytes());
    b[8..].copy_from_slice(&r.op.to_le_bytes());
    b
}

fn dec_req(b: &[u8]) -> Request {
    Request {
        id: u64::from_le_bytes(b[..8].try_into().unwrap()),
        op: u32::from_le_bytes(b[8..12].try_into().unwrap()),
    }
}

/// Un passo del driver GPU: legge dal canale, esegue, rimanda i completamenti al monolite.
fn gpu_tick(bus: &mut Bus<3, 8>, drv: &mut Driver) {
    while let Some(m) = bus.recv(GPU) {
        let _ = drv.submit(dec_req(m.payload()));
    }
    while drv.step() {}
    let done: Vec<_> = drv.take_completions().collect();
    for c in done {
        let mut out = [0u8; 13];
        out[..8].copy_from_slice(&c.id.to_le_bytes());
        match c.result {
            Ok(v) => {
                out[8] = 1;
                out[9..13].copy_from_slice(&v.to_le_bytes());
            }
            Err(_) => out[8] = 0,
        }
        bus.send(GPU, MONO, &out).unwrap();
    }
}

fn setup() -> (Bus<3, 8>, Driver) {
    let mut bus = Bus::<3, 8>::new(8);
    bus.allow(MONO, GPU).unwrap();
    bus.allow(GPU, MONO).unwrap();
    (bus, Driver::new(GPU_MANIFEST))
}

#[test]
fn richieste_e_risultati_tornano_al_monolite() {
    let (mut bus, mut drv) = setup();
    for id in 1..=3u64 {
        bus.send(MONO, GPU, &enc_req(Request { id, op: id as u32 * 10 })).unwrap();
    }
    gpu_tick(&mut bus, &mut drv);
    let mut got = Vec::new();
    while let Some(m) = bus.recv(MONO) {
        let p = m.payload();
        assert_eq!(p[8], 1);
        got.push((u64::from_le_bytes(p[..8].try_into().unwrap()), u32::from_le_bytes(p[9..13].try_into().unwrap())));
    }
    assert_eq!(got, vec![(1, 11), (2, 21), (3, 31)]);
}

#[test]
fn rete_non_puo_parlare_con_la_gpu() {
    let (mut bus, _drv) = setup();
    bus.allow(NET, MONO).unwrap();
    assert_eq!(bus.send(NET, GPU, &[0u8; 4]), Err(BusError::NotAllowed));
}

#[test]
fn gpu_ferma_il_monolite_se_ne_accorge() {
    let (mut bus, mut drv) = setup();
    bus.stop(GPU).unwrap();
    drv.stop();
    assert_eq!(bus.send(MONO, GPU, &enc_req(Request { id: 9, op: 0 })), Err(BusError::Stopped));
    // Il driver fermato non accetta richieste residue.
    assert_eq!(drv.submit(Request { id: 9, op: 0 }), Err(Error::Stopped));
}
