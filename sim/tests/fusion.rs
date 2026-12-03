use haiku_alloc_sim::fusion::*;

fn cfg(vram: usize, ram: usize, zram_bytes: usize, ssd: usize, mode: Mode) -> Config {
    Config { vram_pages: vram, ram_pages: ram, zram_bytes, ssd_pages: ssd, mode, costs: Costs::DISCRETE, reserve_pages: 1, key: [7; 16] }
}

/// Contenuto riconoscibile e poco comprimibile per (regione, pagina, versione).
fn pattern(r: u32, p: usize, v: u32) -> [u8; PAGE] {
    let mut x = (r as u64) << 40 ^ (p as u64) << 16 ^ v as u64 ^ 0x9e37_79b9_7f4a_7c15;
    core::array::from_fn(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    })
}

/// Contenuto molto comprimibile (testo ripetuto).
fn soft(p: usize) -> [u8; PAGE] {
    core::array::from_fn(|i| b"haiku fusion "[(i + p) % 13])
}

#[test]
fn i_dati_non_si_perdono_mai_in_nessun_modo() {
    for mode in [Mode::Separate, Mode::Unified] {
        // Livelli minuscoli: ogni accesso sposta pagine tra VRAM, RAM, Zram e SSD.
        let mut f = Fusion::new(cfg(2, 3, 300, 40, mode));
        let pid = f.spawn("prova");
        let regions = [f.alloc(pid, tag("a"), 12).unwrap(), f.alloc(pid, tag("b"), 10).unwrap()];
        let mut model = std::collections::HashMap::new();
        let mut seed = 12345u64;
        for step in 0..3000u32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let r = (seed >> 33) as usize % 2;
            let p = (seed >> 40) as usize % if r == 0 { 12 } else { 10 };
            let acc = if seed >> 60 & 1 == 0 { Accessor::Cpu } else { Accessor::Gpu };
            let rid = regions[r];
            if seed >> 50 & 3 == 0 {
                let data = if seed >> 55 & 1 == 0 { pattern(r as u32, p, step) } else { soft(p) };
                f.write(rid, p, acc, 0, &data).unwrap();
                model.insert((r, p), data);
            } else {
                let mut out = [1u8; PAGE];
                f.read(rid, p, acc, &mut out).unwrap();
                assert_eq!(out, *model.get(&(r, p)).unwrap_or(&[0; PAGE]), "modo {mode:?} passo {step}");
            }
            if step % 97 == 0 {
                f.rebalance(8).unwrap();
            }
        }
        let s = f.stats();
        assert!(s.faults > 0 && s.migrations > 0, "{s:?}");
    }
}

#[test]
fn il_sistema_impara_dove_mettere_le_texture() {
    let mut f = Fusion::new(cfg(16, 16, 0, 64, Mode::Unified));
    let run = |f: &mut Fusion| {
        let before = f.stats().cost;
        let pid = f.spawn("editor-video");
        let doc = f.alloc(pid, tag("documento"), 8).unwrap();
        let tex = f.alloc(pid, tag("texture"), 8).unwrap();
        // Il programma prepara tutto dalla CPU (caricamento da disco), poi la GPU usa le texture.
        for p in 0..8 {
            f.write(doc, p, Accessor::Cpu, 0, &soft(p)).unwrap();
            f.write(tex, p, Accessor::Cpu, 0, &pattern(1, p, 0)).unwrap();
        }
        let mut out = [0; PAGE];
        for _ in 0..20 {
            for p in 0..8 {
                f.read(tex, p, Accessor::Gpu, &mut out).unwrap();
                f.read(doc, p, Accessor::Cpu, &mut out).unwrap();
            }
        }
        let tex_vram = f.residency(tex).unwrap()[Tier::Vram as usize];
        f.exit(pid).unwrap();
        (f.stats().cost - before, tex_vram)
    };
    let (first, tex_vram_1) = run(&mut f);
    let (second, tex_vram_2) = run(&mut f);
    // Prima volta: le texture nascono in RAM (le scrive la CPU) e la GPU le legge attraverso il bus.
    assert_eq!(tex_vram_1, 0);
    // Seconda volta: il profilo dice "texture = GPU", quindi nascono già in VRAM.
    assert_eq!(tex_vram_2, 8);
    assert!(second * 3 < first, "prima {first}, seconda {second}");
    let p = f.profile("editor-video", tag("texture")).unwrap();
    assert_eq!(p.runs, 2);
    assert!(p.chunks.iter().all(|c| c.gpu > c.cpu));
}

#[test]
fn impara_anche_quali_parti_della_regione() {
    let mut f = Fusion::new(cfg(8, 8, 0, 32, Mode::Unified));
    let pid = f.spawn("gioco");
    let r = f.alloc(pid, tag("dati"), 8).unwrap();
    let mut out = [0; PAGE];
    for _ in 0..10 {
        for p in 0..4 {
            f.read(r, p, Accessor::Gpu, &mut out).unwrap(); // prima metà: mesh per la GPU
        }
        for p in 4..8 {
            f.read(r, p, Accessor::Cpu, &mut out).unwrap(); // seconda metà: logica di gioco
        }
    }
    f.exit(pid).unwrap();
    let pid = f.spawn("gioco");
    let r = f.alloc(pid, tag("dati"), 8).unwrap();
    for p in 0..8 {
        f.write(r, p, Accessor::Cpu, 0, &[1]).unwrap();
    }
    let tiers: Vec<_> = (0..8).map(|p| f.tier_of(r, p).unwrap().unwrap()).collect();
    assert_eq!(&tiers[..4], &[Tier::Vram; 4]);
    assert_eq!(&tiers[4..], &[Tier::Ram; 4]);
}

#[test]
fn modello_piu_grande_di_vram_piu_ram_gira_con_ssd() {
    // "LLM": 64 pagine di pesi, 4 di VRAM e 4 di RAM. Il resto vive su Zram e SSD.
    let mut f = Fusion::new(cfg(4, 4, 2048, 64, Mode::Unified));
    let pid = f.spawn("llm");
    let w = f.alloc(pid, tag("pesi"), 64).unwrap();
    for p in 0..64 {
        f.write(w, p, Accessor::Cpu, 0, &pattern(9, p, 0)).unwrap();
    }
    let mut out = [0; PAGE];
    for _pass in 0..2 {
        for p in 0..64 {
            f.read(w, p, Accessor::Gpu, &mut out).unwrap();
            assert_eq!(out, pattern(9, p, 0), "pagina {p}");
        }
    }
    let res = f.residency(w).unwrap();
    assert_eq!(res.iter().sum::<usize>(), 64);
    assert!(res[Tier::Ssd as usize] > 0, "{res:?}");
    assert!(res[Tier::Vram as usize] + res[Tier::Ram as usize] <= 8);
}

#[test]
fn separato_cpu_solo_ram_gpu_solo_vram() {
    let mut f = Fusion::new(cfg(4, 4, 0, 16, Mode::Separate));
    let pid = f.spawn("p");
    let r = f.alloc(pid, tag("x"), 2).unwrap();
    assert_eq!(f.write(r, 0, Accessor::Gpu, 0, &[5]).unwrap(), Tier::Vram);
    let mut out = [0; PAGE];
    // La CPU non tocca la VRAM: la pagina migra in RAM.
    assert_eq!(f.read(r, 0, Accessor::Cpu, &mut out).unwrap(), Tier::Ram);
    assert_eq!(out[0], 5);
    assert_eq!(f.read(r, 0, Accessor::Gpu, &mut out).unwrap(), Tier::Vram);
    assert_eq!(f.stats().faults, 2);
}

#[test]
fn unificato_usa_la_vram_libera_come_ram() {
    let mut f = Fusion::new(cfg(4, 2, 0, 16, Mode::Unified));
    let pid = f.spawn("p");
    let r = f.alloc(pid, tag("heap"), 6).unwrap();
    for p in 0..6 {
        f.write(r, p, Accessor::Cpu, 0, &pattern(0, p, 0)).unwrap();
    }
    // 2 pagine in RAM, 4 nella VRAM libera, niente su SSD.
    assert_eq!(f.residency(r).unwrap(), [4, 2, 0, 0, 0]);
    // In modo separato la stessa cosa manda pagine su SSD.
    let mut g = Fusion::new(cfg(4, 2, 0, 16, Mode::Separate));
    let pid = g.spawn("p");
    let r = g.alloc(pid, tag("heap"), 6).unwrap();
    for p in 0..6 {
        g.write(r, p, Accessor::Cpu, 0, &pattern(0, p, 0)).unwrap();
    }
    assert_eq!(g.residency(r).unwrap()[Tier::Ssd as usize], 4);
}

#[test]
fn ribilanciamento_porta_le_pagine_gpu_in_vram_e_comprime_le_fredde() {
    let mut f = Fusion::new(cfg(4, 4, 4096, 16, Mode::Unified));
    let pid = f.spawn("p");
    let r = f.alloc(pid, tag("misto"), 4).unwrap();
    for p in 0..4 {
        f.write(r, p, Accessor::Cpu, 0, &soft(p)).unwrap(); // nascono in RAM
    }
    let mut out = [0; PAGE];
    for _ in 0..8 {
        f.read(r, 0, Accessor::Gpu, &mut out).unwrap();
    }
    f.rebalance(16).unwrap();
    assert_eq!(f.tier_of(r, 0).unwrap(), Some(Tier::Vram));
    // Riserva alta: le pagine mai più toccate scendono compresse in Zram.
    let mut g = Fusion::new(Config { reserve_pages: 4, ..cfg(0, 4, 4096, 16, Mode::Unified) });
    let pid = g.spawn("p");
    let r = g.alloc(pid, tag("cache"), 4).unwrap();
    for p in 0..4 {
        g.write(r, p, Accessor::Cpu, 0, &soft(p)).unwrap();
    }
    for _ in 0..=COLD_EPOCHS {
        g.rebalance(16).unwrap();
    }
    assert_eq!(g.residency(r).unwrap()[Tier::Zram as usize], 4);
    let s = g.stats();
    assert!(s.zram_bytes < 4 * PAGE / 2, "compressione debole: {s:?}");
    g.read(r, 2, Accessor::Cpu, &mut out).unwrap();
    assert_eq!(out, soft(2));
}

#[test]
fn pagine_a_zero_non_occupano_e_ammissione_onesta() {
    let mut f = Fusion::new(cfg(1, 1, 0, 2, Mode::Unified));
    let pid = f.spawn("p");
    let r = f.alloc(pid, tag("bss"), 4).unwrap();
    let mut out = [9; PAGE];
    f.read(r, 3, Accessor::Cpu, &mut out).unwrap();
    assert_eq!(out, [0; PAGE]);
    assert_eq!(f.residency(r).unwrap(), [0, 0, 0, 0, 4]);
    // Garantite 4 pagine (1+1+2): una quinta non viene promessa.
    assert_eq!(f.alloc(pid, tag("altro"), 1), Err(FusionError::NoSpace));
}

#[test]
fn profili_sopravvivono_al_riavvio_e_rifiutano_dati_alterati() {
    let mut f = Fusion::new(cfg(4, 4, 0, 8, Mode::Unified));
    let pid = f.spawn("browser");
    let r = f.alloc(pid, tag("tile"), 2).unwrap();
    let mut out = [0; PAGE];
    for _ in 0..5 {
        f.read(r, 0, Accessor::Gpu, &mut out).unwrap();
    }
    f.exit(pid).unwrap();
    let saved = f.export_profiles();
    let mut g = Fusion::new(cfg(4, 4, 0, 8, Mode::Unified));
    let mut bad = saved.clone();
    bad[10] ^= 1;
    assert_eq!(g.import_profiles(&bad), Err(FusionError::Corrupt));
    assert_eq!(g.import_profiles(&saved), Ok(1));
    assert_eq!(g.profile("browser", tag("tile")), f.profile("browser", tag("tile")));
}

#[test]
fn uscita_azzera_la_memoria_per_il_prossimo() {
    let mut f = Fusion::new(cfg(1, 1, 0, 2, Mode::Unified));
    let a = f.spawn("a");
    let r = f.alloc(a, tag("segreti"), 1).unwrap();
    f.write(r, 0, Accessor::Cpu, 0, &[0xAA; PAGE]).unwrap();
    f.exit(a).unwrap();
    assert_eq!(f.committed(), 0);
    let b = f.spawn("b");
    let r = f.alloc(b, tag("x"), 1).unwrap();
    f.write(r, 0, Accessor::Cpu, 0, &[1]).unwrap();
    let mut out = [0; PAGE];
    f.read(r, 0, Accessor::Cpu, &mut out).unwrap();
    assert!(out[1..].iter().all(|&b| b == 0));
}

#[test]
fn uma_nessun_costo_incrociato() {
    let mut f = Fusion::new(Config { costs: Costs::UMA, ..cfg(2, 2, 0, 4, Mode::Unified) });
    let pid = f.spawn("p");
    let r = f.alloc(pid, tag("x"), 1).unwrap();
    f.write(r, 0, Accessor::Cpu, 0, &[1]).unwrap();
    let c0 = f.stats().cost;
    let mut out = [0; PAGE];
    f.read(r, 0, Accessor::Gpu, &mut out).unwrap();
    assert_eq!(f.stats().cost - c0, 1);
}
