//! Politica di avvio delle app, separata da driver, caricatore ELF e schedulazione.
//! Non interpreta istruzioni: seleziona un percorso pubblicato dal sistema.

use crate::sandbox::AppManifest;

/// Versione del contratto dell'app con HaikuOS, non del formato ELF.
pub const HAIKU_APP_ABI: u16 = 1;

/// ISA e modalità applicativa, non la scheda su cui gira il kernel.
/// Per esempio, un kernel AMD64 non implica che esista già un loader i686.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isa {
    Amd64,
    I686,
    Arm64,
    Armv7,
}

/// Sottoinsieme delle estensioni rilevanti per questo contratto.
/// Il backend dichiara quelle effettivamente abilitate anche dal sistema, non i soli bit CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features(u16);

impl Features {
    pub const NONE: Self = Self(0);
    pub const SSE2: Self = Self(1 << 0);
    pub const SSE3: Self = Self(1 << 1);
    pub const SSSE3: Self = Self(1 << 2);
    pub const SSE41: Self = Self(1 << 3);
    pub const SSE42: Self = Self(1 << 4);
    pub const AVX: Self = Self(1 << 5);
    pub const AVX2: Self = Self(1 << 6);
    pub const X86_AES: Self = Self(1 << 7);
    pub const ARM_NEON: Self = Self(1 << 8);
    pub const ARM_AES: Self = Self(1 << 9);
    pub const ARM_VFPV3: Self = Self(1 << 10);

    const X86_MASK: u16 = (1 << 8) - 1;
    const ARM64_MASK: u16 = Self::ARM_NEON.0 | Self::ARM_AES.0;
    const ARMV7_MASK: u16 = Self::ARM_NEON.0 | Self::ARM_VFPV3.0;

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn missing(self, required: Self) -> Self {
        Self(required.0 & !self.0)
    }
}

/// Profilo dichiarato da un'immagine, un percorso nativo o una CPU ospite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuProfile {
    isa: Isa,
    features: Features,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    WrongIsaFeatures,
}

impl CpuProfile {
    pub const fn new(isa: Isa, features: Features) -> Result<Self, ProfileError> {
        let mask = match isa {
            Isa::Amd64 | Isa::I686 => Features::X86_MASK,
            Isa::Arm64 => Features::ARM64_MASK,
            Isa::Armv7 => Features::ARMV7_MASK,
        };
        if features.0 & !mask != 0 {
            return Err(ProfileError::WrongIsaFeatures);
        }
        Ok(Self { isa, features })
    }

    pub const fn baseline(isa: Isa) -> Self {
        Self {
            isa,
            features: Features::NONE,
        }
    }

    pub const fn isa(self) -> Isa {
        self.isa
    }

    pub const fn features(self) -> Features {
        self.features
    }

    pub fn supports(self, required: Self) -> bool {
        self.isa == required.isa && self.features.contains(required.features)
    }
}

/// Variante di un'unica app. I byte dovranno ancora essere convalidati dal loader scelto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuImage<'a> {
    pub requires: CpuProfile,
    pub bytes: &'a [u8],
}

/// Tutte le varianti condividono esattamente lo stesso manifesto di sandbox.
pub struct Package<'a> {
    pub abi: u16,
    pub manifest: &'a AppManifest,
    pub images: &'a [CpuImage<'a>],
}

/// Voce di un registro **del sistema**, mai letta dal pacchetto.
/// La voce si pubblica soltanto quando il backend è realmente utilizzabile e isolato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestBackend {
    pub host: CpuProfile,
    pub guest: CpuProfile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Native,
    /// Indice nella lista di backend passata a `plan`.
    Guest {
        backend: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchPlan<'a> {
    route: Route,
    image: CpuImage<'a>,
    manifest: &'a AppManifest,
}

impl<'a> LaunchPlan<'a> {
    pub const fn route(self) -> Route {
        self.route
    }

    pub const fn image(self) -> CpuImage<'a> {
        self.image
    }

    /// Passare questo manifesto a `Sandboxes::launch` su entrambi i percorsi.
    pub const fn sandbox_manifest(self) -> &'a AppManifest {
        self.manifest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchError {
    BadAbi { found: u16 },
    NoImages,
    EmptyImage { index: usize },
    MissingNativeFeatures { missing: Features },
    NoGuestBackend { isa: Isa },
    MissingGuestFeatures { isa: Isa, missing: Features },
}

/// Preferisce sempre una variante nativa utilizzabile; a parità vale l'ordine del
/// pacchetto e poi quello del registro. Non alloca e non prenota alcuna quota.
/// `native` descrive un percorso disponibile (loader incluso) effettivamente attivo.
pub fn plan<'a>(
    package: &Package<'a>,
    native: CpuProfile,
    backends: &[GuestBackend],
) -> Result<LaunchPlan<'a>, LaunchError> {
    if package.abi != HAIKU_APP_ABI {
        return Err(LaunchError::BadAbi { found: package.abi });
    }
    let first = *package.images.first().ok_or(LaunchError::NoImages)?;
    for (index, image) in package.images.iter().enumerate() {
        if image.bytes.is_empty() {
            return Err(LaunchError::EmptyImage { index });
        }
    }

    let mut missing_native = None;
    for &image in package.images {
        if native.supports(image.requires) {
            return Ok(LaunchPlan {
                route: Route::Native,
                image,
                manifest: package.manifest,
            });
        }
        if native.isa == image.requires.isa && missing_native.is_none() {
            missing_native = Some(native.features.missing(image.requires.features));
        }
    }

    let mut missing_guest = None;
    for &image in package.images {
        for (index, backend) in backends.iter().enumerate() {
            if !native.supports(backend.host) || backend.guest.isa != image.requires.isa {
                continue;
            }
            if backend.guest.supports(image.requires) {
                return Ok(LaunchPlan {
                    route: Route::Guest { backend: index },
                    image,
                    manifest: package.manifest,
                });
            }
            if missing_guest.is_none() {
                missing_guest = Some(LaunchError::MissingGuestFeatures {
                    isa: image.requires.isa,
                    missing: backend.guest.features.missing(image.requires.features),
                });
            }
        }
    }
    if let Some(missing) = missing_native {
        Err(LaunchError::MissingNativeFeatures { missing })
    } else {
        Err(missing_guest.unwrap_or(LaunchError::NoGuestBackend {
            isa: first.requires.isa,
        }))
    }
}
