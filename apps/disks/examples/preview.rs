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
    // Chiavetta USB vergine.
    let usb = sector::share(Box::new(Sparse { blocks: 64 * GB / 8, data: BTreeMap::new(), rot: false }));
    let disks = vec![
        Disk::new(DiskInfo { model: "Samsung 990 PRO 1 TB".into(), bus: Bus::Nvme }, ssd, protected),
        Disk::new(DiskInfo { model: "WD Red Plus 4 TB".into(), bus: Bus::Sata }, hdd, BTreeSet::new()),
        Disk::new(DiskInfo { model: "Chiavetta USB 64 GB".into(), bus: Bus::Usb }, usb, BTreeSet::new()),
    ];
    let mut app = App::new(disks, b"anteprima");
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
    }
    // Vista Pool: quattro dischi da 4 TB, uno guasto, volumi con protezioni diverse.
    use haiku_disks::pool::{PoolDev, PoolInfo, PoolVol, Protection};
    let tb = 1_000_000_000_000u64;
    app.dialog = haiku_disks::app::Dialog::None;
    app.pool = PoolInfo {
        devs: ["WD Red 4 TB (1)", "WD Red 4 TB (2)", "WD Red 4 TB (3)", "WD Red 4 TB (4)"].iter().enumerate().map(|(i, n)| PoolDev { name: n.to_string(), bytes: 4 * tb, failed: i == 3 }).collect(),
        vols: vec![
            PoolVol { name: "Foto di famiglia".into(), protection: Protection::Parity(2), used: Some(640_000_000_000), locked: false },
            PoolVol { name: "Documenti".into(), protection: Protection::Copies3, used: Some(28_000_000_000), locked: false },
            PoolVol { name: "Film".into(), protection: Protection::Parity(1), used: Some(1_900_000_000_000), locked: false },
            PoolVol { name: "Cache".into(), protection: Protection::None, used: Some(12_000_000_000), locked: false },
        ],
    };
    for (tag, s) in [("480x272", PSP), ("1280x800", LAPTOP), ("1920x1080", HD)] {
        app.status = None;
        app.handle(Action::Tool(Tool::Pool));
        app.handle(Action::SelectVol(0));
        save(&app, s, &format!("{out}/pool_{tag}.ppm"));
        app.handle(Action::Tool(Tool::New));
        for c in "Backup".chars() {
            app.handle(Action::Key(c));
        }
        app.handle(Action::NextProtection);
        app.handle(Action::NextProtection);
        save(&app, s, &format!("{out}/pool_new_{tag}.ppm"));
        app.handle(Action::Cancel);
        app.handle(Action::Tool(Tool::Pool));
    }
    // «Installa HaikuOS»: stessi dischi (il primo è in uso dal sistema).
    use haiku_disks::wizard::{self, Act, Step, Wizard};
    let mut w = Wizard::new(std::mem::take(&mut app.disks));
    for (tag, s) in [("480x272", PSP), ("1920x1080", HD)] {
        for (name, step) in [("welcome", Step::Welcome), ("disk", Step::Disk), ("layout", Step::Layout), ("user", Step::User), ("confirm", Step::Confirm), ("work", Step::Work(2)), ("done", Step::Done)] {
            w.step = step;
            if name == "disk" { w.handle(Act::Pick(1)); }
            if name == "layout" { w.handle(Act::Layout(0)); }
            if name == "user" { w.user.name = "ivan".into(); w.user.password = "segreta".into(); }
            let mut img = Img { w: s.w, h: s.h, px: vec![0; (s.w * s.h) as usize] };
            wizard::draw(&mut img, &w, s);
            let mut f = std::fs::File::create(format!("{out}/install_{name}_{tag}.ppm")).unwrap();
            write!(f, "P6\n{} {}\n255\n", s.w, s.h).unwrap();
            for p in &img.px { f.write_all(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]).unwrap(); }
        }
    }
    // «Accanto» senza spazio libero: Windows da ridurre, con il cursore.
    {
        let pc = sector::share(Box::new(Sparse { blocks: 500 * GB / 8, data: BTreeMap::new(), rot: false }));
        let (v, _) = View::load(&pc, BTreeSet::new());
        let win = g("C1000000-0000-4000-8000-000000000001");
        ops::apply(&pc, &v, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: win, first: 2048, sectors: 499 * GB, kind: Kind::BasicData, name: "Windows".into(), format: Format::Wipe }], b"pc").unwrap();
        let mut d = Disk::new(DiskInfo { model: "Disco del PC 500 GB".into(), bus: Bus::Nvme }, pc, BTreeSet::new());
        d.view.vols.insert(win, haiku_disks::probe::Volume { fs: haiku_disks::probe::Fs::Ntfs, label: "C".into(), used: Some(120 << 30), pool: None });
        let mut w = Wizard::new(vec![d]);
        w.sel = Some(0);
        w.lay = Some(2);
        w.step = Step::Confirm;
        w.handle(Act::Take(-1));
        for (tag, s) in [("480x272", PSP), ("1920x1080", HD)] {
            let mut img = Img { w: s.w, h: s.h, px: vec![0; (s.w * s.h) as usize] };
            wizard::draw(&mut img, &w, s);
            let mut f = std::fs::File::create(format!("{out}/install_accanto_{tag}.ppm")).unwrap();
            write!(f, "P6\n{} {}\n255\n", s.w, s.h).unwrap();
            for p in &img.px { f.write_all(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]).unwrap(); }
        }
    }
}
