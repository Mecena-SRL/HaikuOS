use haiku_caps::Caps;
use haiku_mk::{
    bus::Bus,
    cpu_runtime::{
        plan, CpuImage, CpuProfile, Features, GuestBackend, Isa, LaunchError, Package,
        ProfileError, Route, HAIKU_APP_ABI,
    },
    ledger::{Ledger, Res},
    sandbox::{AppLayer, AppManifest, Call, Deny, Reply, Sandboxes},
};

static APP: AppManifest = AppManifest {
    name: "testo",
    caps: Caps::INPUT.union(Caps::FS_READ),
    min: Res {
        cpu_threads: 1,
        gpu_pct: 0,
        ram_kb: 64,
        vram_kb: 0,
    },
    max: Res {
        cpu_threads: 2,
        gpu_pct: 0,
        ram_kb: 256,
        vram_kb: 0,
    },
};

fn cpu(isa: Isa, features: Features) -> CpuProfile {
    CpuProfile::new(isa, features).unwrap()
}

fn package<'a>(images: &'a [CpuImage<'a>]) -> Package<'a> {
    Package {
        abi: HAIKU_APP_ABI,
        manifest: &APP,
        images,
    }
}

#[test]
fn selects_direct_execution_for_all_four_profiles() {
    for profile in [
        cpu(Isa::Amd64, Features::SSE2),
        cpu(Isa::I686, Features::SSE2),
        cpu(Isa::Arm64, Features::ARM_NEON),
        cpu(Isa::Armv7, Features::ARM_VFPV3),
    ] {
        let images = [CpuImage {
            requires: profile,
            bytes: b"app",
        }];
        let selected = plan(&package(&images), profile, &[]).unwrap();
        assert_eq!(selected.route(), Route::Native);
        assert!(core::ptr::eq(selected.sandbox_manifest(), &APP));
    }
}

#[test]
fn chooses_a_native_variant_before_an_earlier_guest_variant() {
    let host = cpu(Isa::Amd64, Features::SSE2);
    let guest = cpu(Isa::Arm64, Features::ARM_NEON);
    let images = [
        CpuImage {
            requires: guest,
            bytes: b"arm",
        },
        CpuImage {
            requires: host,
            bytes: b"x86",
        },
    ];
    let selected = plan(&package(&images), host, &[GuestBackend { host, guest }]).unwrap();
    assert_eq!(selected.route(), Route::Native);
    assert_eq!(selected.image().bytes, b"x86");
}

#[test]
fn same_isa_missing_feature_needs_a_capable_backend_or_a_lower_variant() {
    let host = cpu(Isa::Amd64, Features::SSE2);
    let guest = cpu(
        Isa::Amd64,
        Features::SSE2.union(Features::AVX).union(Features::AVX2),
    );
    let img = CpuImage {
        requires: guest,
        bytes: b"requires-avx2",
    };
    assert_eq!(
        plan(&package(&[img]), host, &[]),
        Err(LaunchError::MissingNativeFeatures {
            missing: Features::AVX.union(Features::AVX2)
        })
    );
    let images = [img];
    let selected = plan(&package(&images), host, &[GuestBackend { host, guest }]).unwrap();
    assert_eq!(selected.route(), Route::Guest { backend: 0 });
    let fallback = [
        img,
        CpuImage {
            requires: host,
            bytes: b"native-sse2",
        },
    ];
    assert_eq!(
        plan(&package(&fallback), host, &[GuestBackend { host, guest }])
            .unwrap()
            .image(),
        fallback[1]
    );
}

#[test]
fn guest_backend_must_cover_both_host_and_guest_requirements() {
    let host = cpu(Isa::Amd64, Features::SSE2);
    let guest = cpu(Isa::Armv7, Features::ARM_NEON);
    let images = [CpuImage {
        requires: guest,
        bytes: b"armv7",
    }];
    let registered_elsewhere = GuestBackend {
        host: CpuProfile::baseline(Isa::Arm64),
        guest,
    };
    assert_eq!(
        plan(&package(&images), host, &[registered_elsewhere]),
        Err(LaunchError::NoGuestBackend { isa: Isa::Armv7 })
    );
    let insufficient = GuestBackend {
        host,
        guest: CpuProfile::baseline(Isa::Armv7),
    };
    assert_eq!(
        plan(&package(&images), host, &[insufficient]),
        Err(LaunchError::MissingGuestFeatures {
            isa: Isa::Armv7,
            missing: Features::ARM_NEON
        })
    );
    let usable = GuestBackend { host, guest };
    assert_eq!(
        plan(
            &package(&images),
            host,
            &[registered_elsewhere, insufficient, usable]
        )
        .unwrap()
        .route(),
        Route::Guest { backend: 2 }
    );
}

#[test]
fn rejects_empty_or_unknown_package_metadata() {
    let host = CpuProfile::baseline(Isa::I686);
    assert_eq!(
        CpuProfile::new(Isa::Armv7, Features::AVX),
        Err(ProfileError::WrongIsaFeatures)
    );
    assert_eq!(plan(&package(&[]), host, &[]), Err(LaunchError::NoImages));
    assert_eq!(
        plan(
            &package(&[CpuImage {
                requires: host,
                bytes: b""
            }]),
            host,
            &[]
        ),
        Err(LaunchError::EmptyImage { index: 0 })
    );
    let pkg = Package {
        abi: HAIKU_APP_ABI + 1,
        ..package(&[])
    };
    assert_eq!(
        plan(&pkg, host, &[]),
        Err(LaunchError::BadAbi {
            found: HAIKU_APP_ABI + 1
        })
    );
}

#[test]
fn native_and_guest_enter_the_same_quota_and_permission_checks() {
    let guest = cpu(Isa::Arm64, Features::ARM_NEON);
    let host = cpu(Isa::Amd64, Features::SSE2);
    let images = [CpuImage {
        requires: guest,
        bytes: b"same-arm64-app",
    }];
    let registry = [GuestBackend { host, guest }];
    let pkg = package(&images);
    let native_plan = plan(&pkg, guest, &[]).unwrap();
    let guest_plan = plan(&pkg, host, &registry).unwrap();
    assert_eq!(guest_plan.route(), Route::Guest { backend: 0 });
    for selected in [native_plan, guest_plan] {
        let total = Res {
            cpu_threads: 4,
            gpu_pct: 100,
            ram_kb: 4096,
            vram_kb: 1024,
        };
        let mut ledger = Ledger::<4>::new(total, 10, Res::default());
        let mut bus = Bus::<4, 4>::new(4);
        let mut sandboxes = Sandboxes::<4>::default();
        let quota = sandboxes
            .launch(&mut ledger, &mut bus, 1, selected.sandbox_manifest())
            .unwrap();
        assert_eq!(quota, APP.min);
        assert_eq!(sandboxes.caps(1), Some(APP.caps));

        let mut app = AppLayer::new(1, quota);
        app.call(
            &mut bus,
            Call::Draw {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
        )
        .unwrap();
        assert_eq!(sandboxes.serve(&mut ledger, &mut bus), 1);
        assert_eq!(app.poll(&mut bus), Some(Reply::Denied(Deny::NoPerm)));

        app.call(&mut bus, Call::Want(total)).unwrap();
        assert_eq!(sandboxes.serve(&mut ledger, &mut bus), 1);
        assert_eq!(app.poll(&mut bus), Some(Reply::Granted(APP.max)));
    }
}
