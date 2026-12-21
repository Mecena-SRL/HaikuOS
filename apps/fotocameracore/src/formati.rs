//! Formati di ripresa: contenitore, codec video e audio, risoluzione, fotogrammi, rallentatore.
//! Tutto è predisposto; ciò che l'hardware (o il programma) non sa scrivere non si mostra
//! (`Capacita`). Le scelte restano sempre valide: cambiare una cosa aggiusta le altre (`aggiusta`).

/// Contenitore del file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contenitore {
    Mp4,
    Mov,
    Mxf,
    /// Matroska: aperto, per AV1, FFV1, APV.
    Mkv,
    /// Il nostro (`prisma::video::hkv`): l'unico che oggi sappiamo scrivere da soli.
    Hkv,
    /// AVI con MJPEG: il più semplice che ogni lettore apre; lo scriviamo noi (`avi.rs`).
    Avi,
}

/// Codec video. ProRes e DNxHR sono chiusi ma documentati (SMPTE RDD 36, VC-3); AV1, FFV1 e APV
/// sono aperti e senza diritti: AV1 per consegnare, FFV1 per archiviare senza perdite, APV come
/// ProRes aperto per il montaggio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    H264,
    H265,
    ProResLt,
    ProRes422,
    ProResHq,
    ProRes4444,
    DnxHr,
    Av1,
    Apv,
    Ffv1,
    Hkv,
    /// Una foto JPEG per fotogramma: pesante ma leggerissimo da scrivere (webcam, programma).
    Mjpeg,
}

/// Codec audio. `Pcm` è il «wave»: 16 o 24 bit interi, 32 a virgola mobile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audio {
    Pcm,
    Aac,
    Mp3,
    Flac,
    Opus,
}

pub const CONTENITORI: [Contenitore; 6] = [Contenitore::Mp4, Contenitore::Mov, Contenitore::Mxf, Contenitore::Mkv, Contenitore::Avi, Contenitore::Hkv];
pub const VIDEO: [Video; 12] = [Video::H264, Video::H265, Video::ProResLt, Video::ProRes422, Video::ProResHq, Video::ProRes4444, Video::DnxHr, Video::Av1, Video::Apv, Video::Ffv1, Video::Mjpeg, Video::Hkv];
pub const AUDIO: [Audio; 5] = [Audio::Pcm, Audio::Aac, Audio::Mp3, Audio::Flac, Audio::Opus];
/// Risoluzioni: SD (webcam), HD, Full HD, UHD, DCI 4K.
pub const RISOLUZIONI: [(u16, u16); 5] = [(640, 480), (1280, 720), (1920, 1080), (3840, 2160), (4096, 2160)];
/// Fotogrammi del progetto.
pub const FPS: [u16; 5] = [24, 25, 30, 50, 60];
/// Fotogrammi di ripresa oltre il progetto: rallentatore.
pub const FPS_LENTI: [u16; 4] = [100, 120, 200, 240];
pub const CAMPIONI: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
pub const BIT_AUDIO: [u8; 3] = [16, 24, 32];

impl Contenitore {
    pub fn nome(self) -> &'static str {
        ["MP4", "MOV", "MXF", "MKV", "HKV", "AVI"][self as usize]
    }
    pub fn estensione(self) -> &'static str {
        ["mp4", "mov", "mxf", "mkv", "hkv", "avi"][self as usize]
    }
    pub fn video(self, v: Video) -> bool {
        use Video::*;
        match self {
            Contenitore::Mp4 => matches!(v, H264 | H265 | Av1 | Apv),
            Contenitore::Mov => matches!(v, H264 | H265 | ProResLt | ProRes422 | ProResHq | ProRes4444 | DnxHr),
            Contenitore::Mxf => matches!(v, H264 | DnxHr | ProResLt | ProRes422 | ProResHq | ProRes4444 | Ffv1),
            Contenitore::Mkv => matches!(v, H264 | H265 | Av1 | Apv | Ffv1),
            Contenitore::Hkv => v == Hkv,
            Contenitore::Avi => v == Mjpeg,
        }
    }
    pub fn audio(self, a: Audio) -> bool {
        use Audio::*;
        match self {
            Contenitore::Mp4 => matches!(a, Aac | Mp3 | Opus | Flac),
            Contenitore::Mov => matches!(a, Pcm | Aac),
            Contenitore::Mxf | Contenitore::Hkv | Contenitore::Avi => a == Pcm,
            Contenitore::Mkv => true,
        }
    }
}

impl Video {
    pub fn nome(self) -> &'static str {
        ["H.264", "H.265", "ProRes LT", "ProRes 422", "ProRes HQ", "ProRes 4444", "DNxHR HQ", "AV1", "APV", "FFV1", "HKV", "MJPEG"][self as usize]
    }
    /// Profondità che il codec sa portare: bit 0 = 8, bit 1 = 10, bit 2 = 12.
    fn bit(self) -> u8 {
        use Video::*;
        match self {
            H264 | Av1 | H265 => 0b011,
            ProResLt | ProRes422 | ProResHq | DnxHr => 0b010,
            ProRes4444 | Apv => 0b110,
            Ffv1 => 0b111,
            Hkv | Mjpeg => 0b001,
        }
    }
    pub fn profondita(self) -> impl Iterator<Item = u8> {
        let b = self.bit();
        [8u8, 10, 12].into_iter().enumerate().filter(move |&(i, _)| b >> i & 1 != 0).map(|(_, v)| v)
    }
    /// Bit per punto a 8 bit, in millesimi (stima per lo spazio rimasto: ProRes 422 a 1080p30 ≈ 147 Mbit/s).
    fn bpp(self) -> u64 {
        [300, 200, 1640, 2360, 3540, 5300, 3540, 140, 2400, 9000, 1000, 2000][self as usize]
    }
}

impl Audio {
    pub fn nome(self) -> &'static str {
        ["WAV (PCM)", "AAC", "MP3", "FLAC", "Opus"][self as usize]
    }
    /// I bit si scelgono solo per il PCM; gli altri hanno la loro qualità.
    pub fn ha_bit(self) -> bool {
        self == Audio::Pcm
    }
    pub fn campioni(self, hz: u32) -> bool {
        match self {
            Audio::Mp3 => hz <= 48_000,
            Audio::Opus => hz == 48_000,
            Audio::Aac => hz <= 96_000,
            _ => true,
        }
    }
}

/// Cosa sa fare questa macchina: il sensore (risoluzione e fotogrammi massimi), i codificatori
/// (dell'hardware o del programma) e il microfono. Si legge dal driver; ciò che manca non si mostra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacita {
    /// Per ogni risoluzione di `RISOLUZIONI`, i fotogrammi massimi (0 = non si può).
    pub fps_max: [u16; 5],
    /// Un bit per codec di `VIDEO`, per contenitore di `CONTENITORI`, per codec di `AUDIO`.
    pub video: u16,
    pub contenitori: u8,
    pub audio: u8,
    pub hz_max: u32,
    pub bit_max: u8,
    /// Filtro ND elettronico e diaframma regolabile (telefoni di solito no).
    pub nd: bool,
    pub iso: (u32, u32),
    /// Il sensore dà i dati grezzi (Bayer): foto RAW in DNG. Le webcam no.
    pub raw: bool,
}

impl Capacita {
    /// Ciò che il programma sa scrivere da solo, senza aiuto dell'hardware: AVI MJPEG, HKV e PCM.
    pub const PROGRAMMA: Capacita = Capacita { fps_max: [60, 60, 30, 0, 0], video: 1 << Video::Hkv as u8 | 1 << Video::Mjpeg as u8, contenitori: 1 << Contenitore::Hkv as u8 | 1 << Contenitore::Avi as u8, audio: 1, hz_max: 48_000, bit_max: 24, nd: false, iso: (100, 3200), raw: false };
    /// Un telefono moderno: 4K a 60, rallentatore a 240 in Full HD, H.264/H.265, AAC.
    pub const TELEFONO: Capacita = Capacita { fps_max: [240, 240, 240, 60, 0], video: 0b100_1000_0011, contenitori: 0b1_1011, audio: 0b11, hz_max: 48_000, bit_max: 24, nd: false, iso: (50, 6400), raw: true };
    /// Tutto: per le prove e per le macchine con codificatori completi.
    pub const TUTTO: Capacita = Capacita { fps_max: [240, 240, 240, 120, 60], video: 0xFFF, contenitori: 0x3F, audio: 0x1F, hz_max: 192_000, bit_max: 32, nd: true, iso: (100, 12800), raw: true };

    pub fn ha_video(&self, v: Video) -> bool {
        self.video >> v as u8 & 1 != 0
    }
    pub fn ha_contenitore(&self, c: Contenitore) -> bool {
        self.contenitori >> c as u8 & 1 != 0
    }
    pub fn ha_audio(&self, a: Audio) -> bool {
        self.audio >> a as u8 & 1 != 0
    }
    pub fn fps_max(&self, ris: (u16, u16)) -> u16 {
        RISOLUZIONI.iter().position(|&r| r == ris).map_or(0, |i| self.fps_max[i])
    }
}

/// Le scelte di ripresa (MENU › Ripresa e Audio).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Impostazioni {
    pub contenitore: Contenitore,
    pub video: Video,
    pub bit: u8,
    pub ris: (u16, u16),
    /// Fotogrammi del progetto (come si riproduce).
    pub fps: u16,
    /// Fotogrammi di ripresa: uguali al progetto, o di più per il rallentatore.
    pub ripresa: u16,
    pub audio: Audio,
    pub hz: u32,
    pub bit_audio: u8,
    pub canali: u8,
    /// Una copia WAV a parte, accanto al video.
    pub wav_a_parte: bool,
}

impl Default for Impostazioni {
    fn default() -> Self {
        Impostazioni { contenitore: Contenitore::Mp4, video: Video::H265, bit: 10, ris: (3840, 2160), fps: 25, ripresa: 25, audio: Audio::Aac, hz: 48_000, bit_audio: 24, canali: 2, wav_a_parte: false }
    }
}

impl Impostazioni {
    /// Contenitori possibili qui (almeno un codec video e uno audio che l'hardware sa scrivere).
    pub fn contenitori(&self, c: &Capacita) -> impl Iterator<Item = Contenitore> + use<> {
        let c = *c;
        CONTENITORI.into_iter().filter(move |&k| c.ha_contenitore(k) && VIDEO.iter().any(|&v| c.ha_video(v) && k.video(v)) && AUDIO.iter().any(|&a| c.ha_audio(a) && k.audio(a)))
    }
    pub fn codec_video(&self, c: &Capacita) -> impl Iterator<Item = Video> + use<> {
        let (c, k) = (*c, self.contenitore);
        VIDEO.into_iter().filter(move |&v| c.ha_video(v) && k.video(v))
    }
    pub fn codec_audio(&self, c: &Capacita) -> impl Iterator<Item = Audio> + use<> {
        let (c, k) = (*c, self.contenitore);
        AUDIO.into_iter().filter(move |&a| c.ha_audio(a) && k.audio(a))
    }
    pub fn risoluzioni(&self, c: &Capacita) -> impl Iterator<Item = (u16, u16)> + use<> {
        let (c, f) = (*c, self.fps);
        RISOLUZIONI.into_iter().filter(move |&r| c.fps_max(r) >= f)
    }
    pub fn fotogrammi(&self, c: &Capacita) -> impl Iterator<Item = u16> + use<> {
        let m = c.fps_max(self.ris);
        FPS.into_iter().filter(move |&f| f <= m)
    }
    /// Fotogrammi di ripresa: quelli del progetto e, se il sensore ce la fa, il rallentatore.
    pub fn riprese(&self, c: &Capacita) -> impl Iterator<Item = u16> + use<> {
        let (m, f) = (c.fps_max(self.ris), self.fps);
        core::iter::once(f).chain(FPS_LENTI.into_iter().filter(move |&x| x <= m && x > f))
    }
    pub fn campionamenti(&self, c: &Capacita) -> impl Iterator<Item = u32> + use<> {
        let (m, a) = (c.hz_max, self.audio);
        CAMPIONI.into_iter().filter(move |&h| h <= m && a.campioni(h))
    }
    pub fn bit_audio(&self, c: &Capacita) -> impl Iterator<Item = u8> + use<> {
        let (m, pcm) = (c.bit_max, self.audio.ha_bit());
        BIT_AUDIO.into_iter().filter(move |&b| pcm && b <= m)
    }

    /// Riporta ogni scelta dentro ciò che si può: prima il contenitore, poi i codec, poi le misure.
    pub fn aggiusta(&mut self, c: &Capacita) {
        fn tieni<T: PartialEq + Copy>(v: &mut T, mut it: impl Iterator<Item = T>) {
            let first = it.next();
            if first != Some(*v) && !it.any(|x| x == *v) {
                if let Some(f) = first {
                    *v = f;
                }
            }
        }
        let it = self.contenitori(c);
        tieni(&mut self.contenitore, it);
        let it = self.codec_video(c);
        tieni(&mut self.video, it);
        tieni(&mut self.bit, self.video.profondita());
        let it = self.codec_audio(c);
        tieni(&mut self.audio, it);
        if !self.risoluzioni(c).any(|r| r == self.ris) {
            // La più grande che regge questi fotogrammi, se no la più piccola.
            self.ris = self.risoluzioni(c).last().unwrap_or(RISOLUZIONI[0]);
        }
        let it = self.fotogrammi(c);
        tieni(&mut self.fps, it);
        let it = self.riprese(c);
        tieni(&mut self.ripresa, it);
        if !self.campionamenti(c).any(|h| h == self.hz) {
            self.hz = self.campionamenti(c).find(|&h| h == 48_000).or_else(|| self.campionamenti(c).last()).unwrap_or(48_000);
        }
        if self.audio.ha_bit() && !self.bit_audio(c).any(|b| b == self.bit_audio) {
            self.bit_audio = self.bit_audio(c).last().unwrap_or(16);
        }
        self.canali = self.canali.clamp(1, 2);
    }

    /// Rallentatore: quante volte più lento (1 = tempo vero).
    pub fn lento(&self) -> u16 {
        (self.ripresa / self.fps.max(1)).max(1)
    }

    /// Bit al secondo, stimati: video (secondo i fotogrammi di ripresa) più audio.
    pub fn bitrate(&self) -> u64 {
        let px = self.ris.0 as u64 * self.ris.1 as u64 * self.ripresa as u64;
        let v = px * self.video.bpp() * self.bit as u64 / 8 / 1000;
        let pcm = self.hz as u64 * self.bit_audio as u64 * self.canali as u64;
        let a = match self.audio {
            Audio::Pcm => pcm,
            Audio::Flac => pcm * 6 / 10,
            Audio::Aac => 256_000,
            Audio::Mp3 => 320_000,
            Audio::Opus => 160_000,
        };
        v + a + if self.wav_a_parte { pcm } else { 0 }
    }

    /// Minuti di ripresa nello spazio libero (in byte).
    pub fn minuti(&self, libero: u64) -> u64 {
        libero * 8 / self.bitrate().max(1) / 60
    }

    /// Come si chiama in breve: «4K 25p H.265 10 bit».
    pub fn breve(&self) -> alloc::string::String {
        let r = match self.ris {
            (640, _) => "SD",
            (1280, _) => "HD",
            (1920, _) => "Full HD",
            (3840, _) => "UHD",
            _ => "4K DCI",
        };
        let lento = if self.lento() > 1 { alloc::format!(" ×{}", self.lento()) } else { alloc::string::String::new() };
        alloc::format!("{r} {}p{lento} · {} {} bit · {}", self.fps, self.video.nome(), self.bit, self.contenitore.nome())
    }
}

/// Otturatore in gradi (decimi) → secondi come «1/50».
pub fn tempo_da_angolo(decimi: u16, fps: u16) -> u32 {
    // t = angolo / 360 / fps → denominatore = 3600 * fps / decimi.
    (3600 * fps as u32 + decimi as u32 / 2) / decimi.max(1) as u32
}
