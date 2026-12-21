//! Schermate dell'app Dischi a 480×272, 1280×800 e 1920×1080 (PPM, poi PNG con Pillow).
//! Uso: cargo run --release --example preview -- <cartella>
use haiku_disks::app::{Action, App, Bus, Disk, DiskInfo, Tool};
use haiku_disks::gpt::{Guid, Kind};
use haiku_disks::layout::{Screen, HD, LAPTOP, PSP};
use haiku_disks::ops::{self, Format, Op, View};
use haiku_disks::sector;
use haiku_gui::layout::Rect;
use haiku_gui::palette::ACCENTS;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, BS};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

/// Disco sparso: solo i blocchi scritti stanno in memoria (dischi da terabyte nelle anteprime).
struct Sparse {
    blocks: u64,
    data: BTreeMap<u64, Vec<u8>>,
    rot: bool,
}

impl BlockDevice for Sparse {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, c) in buf.chunks_mut(BS).enumerate() {
            match self.data.get(&(lba + i as u64)) {
                Some(b) => c.copy_from_slice(b),
                None => c.fill(0),
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, c) in buf.chunks(BS).enumerate() {
            self.data.insert(lba + i as u64, c.to_vec());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.rot
    }
}

const GB: u64 = 2048 * 1024;

/// Tema 0 del kernel (`x86/kernel/src/fb.rs`, THEMES[0]): le schermate sono quelle vere.
fn color(t: Tok) -> u32 {
    match t {
        Tok::T0 => 0x08_10_31,
        Tok::T1 => 0xFF_FF_FF,
        Tok::T2 => 0xFF_84_00,
        Tok::T3 => 0x00_A5_FF,
        Tok::A(k) => ACCENTS[k as usize % ACCENTS.len()],
    }
}

struct Img {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Canvas for Img {
    fn fill(&mut self, r: Rect, t: Tok) {
        for y in r.y.max(0)..(r.y + r.h).min(self.h) {
            for x in r.x.max(0)..(r.x + r.w).min(self.w) {
                self.px[(y * self.w + x) as usize] = color(t);
            }
        }
    }
    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        self.vtext(x, y, 16, s, t);
    }
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.w + x) as usize;
        let (s, d, a) = (color(t), self.px[i], a as u32);
        let ch = |sh: u32| {
            let (sv, dv) = ((s >> sh) & 255, (d >> sh) & 255);
            (((sv * a + dv * (255 - a) + 127) / 255) & 255) << sh
        };
        self.px[i] = ch(16) | ch(8) | ch(0);
    }
    fn rect_rounded(&mut self, r: Rect, radius: i32, t: Tok) {
        let rad = radius.min(r.w / 2).min(r.h / 2).max(0);
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let dx = (r.x + rad - x).max(x - (r.x + r.w - 1 - rad)).max(0);
                let dy = (r.y + rad - y).max(y - (r.y + r.h - 1 - rad)).max(0);
                if dx * dx + dy * dy <= rad * rad {
                    if x >= 0 && y >= 0 && x < self.w && y < self.h {
                        self.px[(y * self.w + x) as usize] = color(t);
                    }
                }
            }
        }
    }
    fn rounded(&self) -> bool {
        true
    }
}

fn save(app: &App, s: Screen, path: &str) {
    let mut img = Img { w: s.w, h: s.h, px: vec![0; (s.w * s.h) as usize] };
    haiku_disks::draw::draw(&mut img, app, s);
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{} {}\n255\n", s.w, s.h).unwrap();
    for p in &img.px {
        f.write_all(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]).unwrap();
    }
}

/// Pool di sistema finto per le anteprime (nel kernel è `kfs::Host`).
struct FakeHost(Vec<Guid>);

impl haiku_disks::pool::PoolHost for FakeHost {
    fn status(&mut self) -> Option<haiku_disks::pool::PoolStatus> {
        use haiku_disks::pool::{PoolDev, PoolStatus};
        let gib = 1u64 << 30;
        let devices = vec![
            PoolDev { name: "Samsung 990 PRO 1 TB · Sistema HaikuOS".into(), total: 4 * gib, free: gib, removed: false, fast: true },
            PoolDev { name: "WD Red Plus 4 TB · Archivio foto".into(), total: 32 * gib, free: 20 * gib, removed: false, fast: false },
        ];
        Some(PoolStatus { total: 36 * gib, free: 21 * gib, devices, datasets: vec!["root".into(), "foto".into()], txg: 4812 })
    }
    fn add(&mut self, _: sector::Dev, _: &haiku_disks::gpt::Part, _: String) -> Result<(), String> {
        Err("anteprima".into())
    }
    fn remove(&mut self, _: usize) -> Result<(), String> {
        Err("anteprima".into())
    }
    fn scrub(&mut self) -> Result<String, String> {
        Ok("9 412 blocchi verificati, 0 riparati, 0 persi".into())
    }
    fn trim(&mut self) -> Result<u64, String> {
        Ok(21 << 30)
    }
    fn members(&self) -> Vec<Guid> {
        self.0.clone()
    }
}

fn g(s: &str) -> Guid {
    Guid::parse(s).unwrap()
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    // SSD di sistema: EFI, Kintsugi di sistema (protetto), dati Windows, spazio libero.
    let ssd = sector::share(Box::new(Sparse { blocks: 1000 * GB / 8, data: BTreeMap::new(), rot: false }));
    let (v, _) = View::load(&ssd, BTreeSet::new());
    let sys = g("A1000000-0000-4000-8000-000000000002");
    let plan = [
        Op::NewTable { disk_guid: g("A1000000-0000-4000-8000-0000000000FF") },
        Op::Create { guid: g("A1000000-0000-4000-8000-000000000001"), first: 2048, sectors: 512 * 2048, kind: Kind::Efi, name: "EFI".into(), format: Format::Fat32 { label: "EFI".into() } },
        Op::Create { guid: sys, first: 2048 + 512 * 2048, sectors: 2 * GB, kind: Kind::Kintsugi, name: "Sistema HaikuOS".into(), format: Format::Kintsugi { compress: true, passphrase: None } },
        Op::Create { guid: g("A1000000-0000-4000-8000-000000000003"), first: 2048 + 512 * 2048 + 2 * GB, sectors: 300 * GB, kind: Kind::BasicData, name: "Windows".into(), format: Format::Wipe },
    ];
    ops::apply(&ssd, &v, &plan, b"anteprima").unwrap();
    // Contenuto finto "NTFS" per mostrare il riconoscimento.
    let mut ntfs = vec![0u8; 512];
    ntfs[3..11].copy_from_slice(b"NTFS    ");
    sector::write(&ssd, 2048 + 512 * 2048 + 2 * GB, &ntfs).unwrap();
    let mut protected = BTreeSet::new();
    protected.insert(sys);
    // HDD da 4 TB con un pool Kintsugi grande.
    let hdd = sector::share(Box::new(Sparse { blocks: 4000 * GB / 8, data: BTreeMap::new(), rot: true }));
    let (v, _) = View::load(&hdd, BTreeSet::new());
    ops::apply(&hdd, &v, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: g("B1000000-0000-4000-8000-000000000001"), first: 2048, sectors: 64 * GB, kind: Kind::Kintsugi, name: "Archivio foto".into(), format: Format::Kintsugi { compress: true, passphrase: None } }], b"hdd").unwrap();
    // Disco di avvio (IDE), in sola lettura.
    let boot = sector::share(Box::new(Sparse { blocks: 8 * 256, data: BTreeMap::new(), rot: false }));
    // Chiavetta USB vergine.
    let usb = sector::share(Box::new(Sparse { blocks: 64 * GB / 8, data: BTreeMap::new(), rot: false }));
    let disks = vec![
        Disk::new(DiskInfo { model: "Samsung 990 PRO 1 TB".into(), bus: Bus::Nvme, boot: false }, ssd, protected),
        Disk::new(DiskInfo { model: "WD Red Plus 4 TB".into(), bus: Bus::Sata, boot: false }, hdd, BTreeSet::new()),
        Disk::new(DiskInfo { model: "Chiavetta USB 64 GB".into(), bus: Bus::Usb, boot: false }, usb, BTreeSet::new()),
        Disk::new(DiskInfo { model: "Disco di avvio".into(), bus: Bus::Ide, boot: true }, boot, BTreeSet::new()).busy(),
    ];
    let host = FakeHost(vec![sys, g("B1000000-0000-4000-8000-000000000001")]);
    let mut app = App::new(disks, b"anteprima").with_pool(Box::new(host));
    for (tag, s) in [("480x272", PSP), ("1280x800", LAPTOP), ("1920x1080", HD)] {
        app.dialog = haiku_disks::app::Dialog::None;
        app.status = None;
        app.handle(Action::SelectDisk(0));
        app.handle(Action::SelectRow(1));
        save(&app, s, &format!("{out}/disks_{tag}.ppm"));
        // Operazioni in coda: nuova partizione nello spazio libero e ridimensionamento.
        app.handle(Action::SelectRow(3));
        app.handle(Action::Tool(Tool::New));
        app.handle(Action::SizeAt(400));
        for _ in 0..4 {
            app.handle(Action::Backspace);
        }
        for c in "Giochi".chars() {
            app.handle(Action::Key(c));
        }
        save(&app, s, &format!("{out}/disks_new_{tag}.ppm"));
        app.handle(Action::Ok);
        app.handle(Action::SelectRow(3));
        app.status = None;
        save(&app, s, &format!("{out}/disks_queue_{tag}.ppm"));
        app.handle(Action::Tool(Tool::Apply));
        save(&app, s, &format!("{out}/disks_confirm_{tag}.ppm"));
        app.dialog = haiku_disks::app::Dialog::None;
        app.handle(Action::Tool(Tool::Undo));
        app.handle(Action::SelectDisk(1));
        app.handle(Action::Tool(Tool::FirstAid));
        save(&app, s, &format!("{out}/disks_firstaid_{tag}.ppm"));
        app.dialog = haiku_disks::app::Dialog::None;
        app.handle(Action::SelectDisk(2));
        app.status = None;
        save(&app, s, &format!("{out}/disks_usb_{tag}.ppm"));
        app.handle(Action::SelectDisk(3));
        app.status = None;
        save(&app, s, &format!("{out}/disks_boot_{tag}.ppm"));
        app.handle(Action::SelectDisk(4));
        app.handle(Action::SelectRow(1));
        app.status = None;
        save(&app, s, &format!("{out}/disks_pool_{tag}.ppm"));
        app.handle(Action::SelectDisk(0));
    }
}
