//! Schermate dell'app Dischi a 480×272, 1280×800 e 1920×1080 (PPM, poi PNG con Pillow).
//! Uso: cargo run --release --example preview -- <cartella>
use haiku_disks::app::{Action, App, Bus, Disk, DiskInfo, Tool};
use haiku_disks::gpt::{Guid, Kind};
use haiku_disks::layout::{Screen, HD, LAPTOP, PSP};
use haiku_disks::ops::{self, Format, Op, View};
use haiku_gui::layout::Rect;
use haiku_gui::palette::ACCENTS;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;
use std::collections::BTreeSet;
use std::io::Write;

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
    let disks = haiku_disks::demo::disks();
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
    app.dialog = haiku_disks::app::Dialog::None;
    app.pool = haiku_disks::demo::pool();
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
    w.recupera = true;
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
        let pc = haiku_disks::demo::Sparse::dev(500 * GB * 512, false);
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
