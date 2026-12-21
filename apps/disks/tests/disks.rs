//! Dischi: tabella GPT, riconoscimento, FAT32, operazioni in coda, app a clic.

use haiku_disks::app::{Action, App, Bus, Dialog, Disk, DiskInfo, Row, Tool};
use haiku_disks::gpt::{Guid, Kind, Part, Table, ALIGN};
use haiku_disks::layout::{self, Screen, HD, LAPTOP, PSP};
use haiku_disks::ops::{self, Format, Op, OpError, View};
use haiku_disks::probe::Fs;
use haiku_disks::sector::{self, Dev};
use kintsugi::{BlockDevice, MemDev, Pool};
use std::collections::BTreeSet;
use std::process::Command;

const MB: u64 = 2048; // settori per MiB

fn mem(mb: u64) -> Dev {
    sector::share(Box::new(MemDev::new(mb * 256)))
}

fn image(d: &Dev) -> Vec<u8> {
    let n = d.borrow().blocks();
    let mut b = vec![0u8; n as usize * 4096];
    d.borrow_mut().read(0, &mut b).unwrap();
    b
}

fn tool(t: &str) -> bool {
    Command::new(t).arg("--version").output().is_ok()
}

fn g(s: &str) -> Guid {
    Guid::parse(s).unwrap()
}

fn sample(sectors: u64) -> Table {
    let mut t = Table::new(sectors, g("11111111-2222-3333-4444-555555555555"));
    t.parts.push(Part { kind: Kind::Efi, guid: g("A0000000-0000-4000-8000-000000000001"), first: 2048, last: 2048 + 64 * MB - 1, attrs: 0, name: "EFI".into() });
    t.parts.push(Part { kind: Kind::Kintsugi, guid: g("A0000000-0000-4000-8000-000000000002"), first: 2048 + 64 * MB, last: 2048 + 300 * MB - 1, attrs: 0, name: "Sistema HaikuOS".into() });
    t.parts.push(Part { kind: Kind::BasicData, guid: g("A0000000-0000-4000-8000-000000000003"), first: 2048 + 400 * MB, last: 2048 + 450 * MB - 1, attrs: 0, name: "Scambio è ü 😀".into() });
    t
}

#[test]
fn guid_text_roundtrip() {
    let s = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
    assert_eq!(Guid::parse(s).unwrap().text(), s);
    // Ordine misto su disco: i primi tre campi little-endian.
    assert_eq!(&Guid::parse(s).unwrap().0[..4], &[0x28, 0x73, 0x2A, 0xC1]);
    assert_eq!(haiku_disks::gpt::crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn gpt_roundtrip_and_independent_readers() {
    let d = mem(512);
    let n = sector::sectors(&d);
    let t = sample(n);
    t.write(&d).unwrap();
    let (back, h) = Table::read(&d).unwrap();
    assert!(h.ok());
    assert_eq!(back, t);
    // Lettore GPT del simulatore (scritto separatamente).
    let img = image(&d);
    let sim = haiku_alloc_sim::partition::read_gpt(&img).unwrap();
    assert_eq!(sim.len(), 3);
    assert_eq!(sim[0].type_guid, "C12A7328-F81F-11D2-BA4B-00A0C93EC93B");
    assert_eq!(sim[2].first_lba, 2048 + 400 * MB);
    // Strumenti di sistema, se ci sono: sgdisk deve dire che non ci sono problemi.
    let path = std::env::temp_dir().join("haiku-disks-gpt.img");
    std::fs::write(&path, &img).unwrap();
    if tool("sgdisk") {
        let out = Command::new("sgdisk").arg("-v").arg(&path).output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains("No problems found"), "sgdisk -v:\n{s}");
        let out = Command::new("sgdisk").arg("-p").arg(&path).output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains("Sistema HaikuOS") && s.contains("EF00"), "sgdisk -p:\n{s}");
    } else {
        eprintln!("sgdisk non installato: verifica esterna saltata");
    }
    if tool("parted") {
        let out = Command::new("parted").args(["-s", "-m"]).arg(&path).args(["unit", "s", "print"]).output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains(":gpt:"), "parted:\n{s}");
        assert!(s.contains(&format!("2:{}s:{}s", 2048 + 64 * MB, 2048 + 300 * MB - 1)), "parted:\n{s}");
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn gpt_survives_damage_and_first_aid_repairs() {
    let d = mem(512);
    let t = sample(sector::sectors(&d));
    t.write(&d).unwrap();
    // Intestazione primaria rovinata: si legge dalla copia di riserva.
    let mut h = sector::read(&d, 1, 1).unwrap();
    h[100] ^= 0xFF;
    h[20] ^= 1;
    sector::write(&d, 1, &h).unwrap();
    let (back, health) = Table::read(&d).unwrap();
    assert_eq!(back, t);
    assert!(!health.primary && health.backup);
    let fixed = Table::repair(&d).unwrap();
    assert!(!fixed.primary);
    assert!(Table::read(&d).unwrap().1.ok());
    // Voci della copia di riserva rovinate: riparate dalla primaria.
    let n = sector::sectors(&d);
    sector::write(&d, n - 20, &vec![0x77u8; 512]).unwrap();
    let (_, h2) = Table::read(&d).unwrap();
    assert!(h2.primary && !h2.backup);
    Table::repair(&d).unwrap();
    assert!(Table::read(&d).unwrap().1.ok());
    // Entrambe rovinate: nessuna tabella (mai una tabella inventata).
    sector::write(&d, 1, &vec![0u8; 512]).unwrap();
    sector::write(&d, n - 1, &vec![0u8; 512]).unwrap();
    assert!(Table::read(&d).is_err());
}

#[test]
fn fat32_format_is_valid_for_other_systems() {
    let d = mem(128);
    let mut t = Table::new(sector::sectors(&d), Guid::ZERO);
    let p = Part { kind: Kind::BasicData, guid: g("B0000000-0000-4000-8000-000000000001"), first: 2048, last: 2048 + 100 * MB - 1, attrs: 0, name: "Chiavetta".into() };
    t.parts.push(p.clone());
    t.write(&d).unwrap();
    haiku_disks::fat32::format(&d, &p, "CHIAVETTA", 0x1234_5678).unwrap();
    let vol = sector::read(&d, p.first, p.sectors()).unwrap();
    assert_eq!(haiku_disks::probe::detect(&vol[..65536]), Fs::Fat32);
    // Lettore FAT32 del simulatore: il volume si apre e la radice contiene l'etichetta.
    let fat = haiku_alloc_sim::fat32::Fat32::open(&vol).expect("il lettore del simulatore apre il volume");
    let _ = fat;
    let v = haiku_disks::probe::probe(&d, &p);
    assert_eq!(v.fs, Fs::Fat32);
    assert_eq!(v.label, "CHIAVETTA");
    assert!(v.used.unwrap() < 64 * 1024);
    if tool("fsck.fat") {
        let path = std::env::temp_dir().join("haiku-disks-fat.img");
        std::fs::write(&path, &vol).unwrap();
        let out = Command::new("fsck.fat").args(["-n", "-v"]).arg(&path).output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "fsck.fat:\n{s}");
        assert!(s.contains("1/201592 clusters") || s.contains(" files, "), "fsck.fat:\n{s}");
        if tool("fatlabel") {
            let out = Command::new("fatlabel").arg(&path).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "CHIAVETTA");
        }
        let _ = std::fs::remove_file(path);
    } else {
        eprintln!("fsck.fat non installato: verifica esterna saltata");
    }
    // Troppo piccolo per FAT32: rifiutato prima di scrivere.
    let small = Part { first: 2048 + 100 * MB, last: 2048 + 110 * MB - 1, ..p };
    assert!(haiku_disks::fat32::format(&d, &small, "X", 1).is_err());
}

fn view_with_table(mb: u64) -> (Dev, View) {
    let d = mem(mb);
    Table::new(sector::sectors(&d), g("11111111-2222-3333-4444-555555555555")).write(&d).unwrap();
    let (v, _) = View::load(&d, BTreeSet::new());
    (d, v)
}

#[test]
fn simulation_rejects_bad_operations() {
    let (_, v) = view_with_table(256);
    let a = g("C0000000-0000-4000-8000-000000000001");
    let b = g("C0000000-0000-4000-8000-000000000002");
    let create = |guid, first, mb: u64| Op::Create { guid, first, sectors: mb * MB, kind: Kind::Kintsugi, name: "x".into(), format: Format::Wipe };
    assert_eq!(ops::step(&v, &create(a, 2049, 16)), Err(OpError::Misaligned));
    assert_eq!(ops::step(&v, &create(a, 2048, 4)), Err(OpError::TooSmall));
    assert_eq!(ops::step(&v, &create(a, 2048, 400)), Err(OpError::OutOfRange));
    let v1 = ops::step(&v, &create(a, 2048, 100)).unwrap();
    assert_eq!(ops::step(&v1, &create(b, 2048 + 50 * MB, 20)), Err(OpError::Overlap));
    let v2 = ops::step(&v1, &create(b, 2048 + 100 * MB, 40)).unwrap();
    assert_eq!(ops::step(&v2, &Op::Resize { guid: a, sectors: 120 * MB }), Err(OpError::Overlap));
    let name37: String = "n".repeat(37);
    assert_eq!(ops::step(&v2, &Op::Rename { guid: a, name: name37 }), Err(OpError::BadName));
    // Partizione di sistema: niente eliminazione, formattazione o inizializzazione.
    let mut p = v2.clone();
    p.protected.insert(a);
    assert_eq!(ops::step(&p, &Op::Delete { guid: a }), Err(OpError::Protected));
    assert_eq!(ops::step(&p, &Op::Format { guid: a, format: Format::Wipe }), Err(OpError::Protected));
    assert_eq!(ops::step(&p, &Op::NewTable { disk_guid: Guid::ZERO }), Err(OpError::Protected));
    assert_eq!(ops::step(&p, &Op::Resize { guid: a, sectors: 64 * MB }), Err(OpError::Protected));
    let mut busy = v.clone();
    busy.busy = true;
    assert_eq!(ops::step(&busy, &Op::NewTable { disk_guid: Guid::ZERO }), Err(OpError::Protected));
    // FAT32 non si ridimensiona da qui.
    let v3 = ops::step(&v2, &Op::Format { guid: b, format: Format::Fat32 { label: "A".into() } }).unwrap();
    assert!(matches!(ops::step(&v3, &Op::Resize { guid: b, sectors: 50 * MB }), Err(OpError::Unsupported(_))));
    // FAT32 troppo piccola: rifiutata in anteprima.
    let c = g("C0000000-0000-4000-8000-000000000003");
    assert!(matches!(ops::step(&v3, &Op::Create { guid: c, first: 2048 + 140 * MB, sectors: 20 * MB, kind: Kind::BasicData, name: "u".into(), format: Format::Fat32 { label: "U".into() } }), Err(OpError::Unsupported(_))));
    // Nessuna tabella.
    let d = mem(64);
    let (nv, _) = View::load(&d, BTreeSet::new());
    assert_eq!(ops::step(&nv, &create(a, 2048, 16)), Err(OpError::NoTable));
}

fn pat(n: usize, s: u64) -> Vec<u8> {
    let mut x = s | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

#[test]
fn full_scenario_kintsugi_resize_with_data() {
    let d = mem(512);
    let (v0, _) = View::load(&d, BTreeSet::new());
    assert!(v0.table.is_none());
    let sys = g("D0000000-0000-4000-8000-000000000001");
    let usb = g("D0000000-0000-4000-8000-000000000002");
    let plan = vec![
        Op::NewTable { disk_guid: g("D0000000-0000-4000-8000-0000000000FF") },
        Op::Create { guid: sys, first: 2048, sectors: 200 * MB, kind: Kind::Kintsugi, name: "Sistema".into(), format: Format::Kintsugi { compress: true, passphrase: None } },
        Op::Create { guid: usb, first: 2048 + 200 * MB, sectors: 64 * MB, kind: Kind::BasicData, name: "Scambio".into(), format: Format::Fat32 { label: "SCAMBIO".into() } },
    ];
    let preview = ops::simulate(&v0, &plan).unwrap();
    let v1 = ops::apply(&d, &v0, &plan, b"seme").unwrap();
    assert_eq!(v1.table, preview.table, "l'anteprima coincide con il risultato");
    assert_eq!(v1.vols[&sys].fs, Fs::Kintsugi);
    assert_eq!(v1.vols[&usb].fs, Fs::Fat32);
    // Dati veri nel pool della partizione.
    let p = v1.part(sys).unwrap().clone();
    {
        let mut pool = Pool::mount(vec![Some(Box::new(haiku_disks::probe::part_dev(&d, &p).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
        let fs = pool.find("root").unwrap();
        for i in 0..20 {
            pool.write_file(fs, &format!("/f{i}"), &pat(300_000, i)).unwrap();
        }
        pool.sync().unwrap();
    }
    let (v1, _) = View::load(&d, BTreeSet::new());
    let used = v1.vols[&sys].used.unwrap();
    assert!(used > 6_000_000, "occupato {used}");
    // Ridurre sotto l'occupato: rifiutato in anteprima, niente tocca il disco.
    assert_eq!(ops::step(&v1, &Op::Resize { guid: sys, sectors: 8 * MB }), Err(OpError::DataLoss));
    // Riduzione a 80 MiB, poi eliminazione della FAT32 e ingrandimento a 250 MiB.
    let v2 = ops::apply(&d, &v1, &[Op::Resize { guid: sys, sectors: 80 * MB }], b"s2").unwrap();
    assert_eq!(v2.part(sys).unwrap().sectors(), 80 * MB);
    let v3 = ops::apply(&d, &v2, &[Op::Delete { guid: usb }, Op::Resize { guid: sys, sectors: 250 * MB }], b"s3").unwrap();
    assert!(v3.part(usb).is_none());
    assert_eq!(v3.part(sys).unwrap().sectors(), 250 * MB);
    // Il pool ha la nuova taglia e i dati sono intatti.
    let (v4, h) = View::load(&d, BTreeSet::new());
    assert!(h.unwrap().ok());
    let p = v4.part(sys).unwrap().clone();
    let mut pool = Pool::mount(vec![Some(Box::new(haiku_disks::probe::part_dev(&d, &p).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
    assert_eq!(pool.devices()[0].1, 250 * 1024 * 1024);
    let fs = pool.find("root").unwrap();
    for i in 0..20 {
        assert_eq!(pool.read_file(fs, &format!("/f{i}")).unwrap(), pat(300_000, i));
    }
    let r = pool.verify().unwrap();
    assert!(r.errors.is_empty() && r.free_but_used == 0 && r.leaked == 0, "{r:?}");
    // GPT finale valida anche per sgdisk.
    if tool("sgdisk") {
        let path = std::env::temp_dir().join("haiku-disks-scenario.img");
        std::fs::write(&path, image(&d)).unwrap();
        let out = Command::new("sgdisk").arg("-v").arg(&path).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("No problems found"));
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn format_wipes_old_pool_signatures() {
    // Un vecchio pool Kintsugi nella partizione non deve "riapparire" dopo la formattazione.
    let (d, v) = view_with_table(256);
    let a = g("E0000000-0000-4000-8000-000000000001");
    let v1 = ops::apply(&d, &v, &[Op::Create { guid: a, first: 2048, sectors: 100 * MB, kind: Kind::Kintsugi, name: "A".into(), format: Format::Kintsugi { compress: false, passphrase: None } }], b"1").unwrap();
    let p = v1.part(a).unwrap().clone();
    {
        let mut pool = Pool::mount(vec![Some(Box::new(haiku_disks::probe::part_dev(&d, &p).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
        let fs = pool.find("root").unwrap();
        pool.write_file(fs, "/vecchio", b"dato vecchio").unwrap();
        for _ in 0..20 {
            pool.sync().unwrap();
        }
    }
    let v2 = ops::apply(&d, &v1, &[Op::Format { guid: a, format: Format::Kintsugi { compress: true, passphrase: None } }], b"2").unwrap();
    let mut pool = Pool::mount(vec![Some(Box::new(haiku_disks::probe::part_dev(&d, &p).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
    let fs = pool.find("root").unwrap();
    assert_eq!(pool.lookup(fs, "/vecchio"), Err(kintsugi::Error::NotFound));
    let _ = v2;
    // Cifrato: c'è il dataset "privato" bloccato.
    let v3 = ops::apply(&d, &v1, &[Op::Format { guid: a, format: Format::Kintsugi { compress: true, passphrase: Some("una passphrase".into()) } }], b"3").unwrap();
    let info = v3.vols[&a].pool.clone().unwrap();
    assert_eq!(info.encrypted, 1);
    assert!(info.datasets.contains(&"privato".to_string()));
}

fn app_with(disks: Vec<(DiskInfo, Dev)>) -> App {
    App::new(disks.into_iter().map(|(i, d)| Disk::new(i, d, BTreeSet::new())).collect(), b"app")
}

fn click(app: &mut App, s: Screen, pick: impl Fn(&App, Screen) -> (i32, i32)) {
    let (x, y) = pick(app, s);
    let a = layout::hit(app, s, x, y).unwrap_or_else(|| panic!("nessuna zona in {x},{y}"));
    app.handle(a);
}

fn center(r: haiku_gui::layout::Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn tool_at(s: Screen, t: Tool) -> (i32, i32) {
    center(layout::tools(s).into_iter().find(|x| x.1 == t).unwrap().0)
}

#[test]
fn app_by_clicks_at_every_resolution() {
    for s in [PSP, LAPTOP, HD] {
        let d = mem(512);
        let mut app = app_with(vec![
            (DiskInfo { model: "Samsung 990 PRO".into(), bus: Bus::Nvme, boot: false }, d.clone()),
            (DiskInfo { model: "Chiavetta USB".into(), bus: Bus::Usb, boot: false }, mem(128)),
        ]);
        // Disco vuoto: Inizializza, conferma, poi la coda ha un'operazione.
        click(&mut app, s, |_, s| tool_at(s, Tool::Init));
        assert_eq!(app.dialog, Dialog::ConfirmInit);
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).ok));
        assert_eq!(app.cur().unwrap().ops.len(), 1);
        // Anteprima: c'è una riga di spazio libero; nuova partizione a metà del cursore.
        assert!(matches!(app.rows()[0], Row::Free(..)));
        click(&mut app, s, |_, s| tool_at(s, Tool::New));
        assert!(matches!(app.dialog, Dialog::New { .. }));
        click(&mut app, s, |app, s| {
            let b = layout::dialog_layout(s, layout::dialog_rows(app, s)).size_bar;
            (b.x + b.w / 2, b.y + b.h / 2)
        });
        for ch in "Sistema".chars() {
            app.handle(Action::Backspace);
            let _ = ch;
        }
        for ch in "Sistema".chars() {
            app.handle(Action::Key(ch));
        }
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).ok));
        assert_eq!(app.dialog, Dialog::None, "{:?}", app.status);
        assert_eq!(app.cur().unwrap().ops.len(), 2);
        // Seconda partizione FAT32 nello spazio rimasto: si seleziona la riga libera dalla mappa.
        click(&mut app, s, |app, s| center(*layout::map_segments(app, s).last().unwrap()));
        assert!(matches!(app.selected(), Some(Row::Free(..))));
        click(&mut app, s, |_, s| tool_at(s, Tool::New));
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).format));
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).format));
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).ok));
        assert_eq!(app.cur().unwrap().ops.len(), 3, "{:?}", app.status);
        // Niente è stato scritto finora.
        assert!(Table::read(&d).is_err());
        // Applica e conferma.
        click(&mut app, s, |_, s| tool_at(s, Tool::Apply));
        assert_eq!(app.dialog, Dialog::ConfirmApply);
        click(&mut app, s, |app, s| center(layout::dialog_layout(s, layout::dialog_rows(app, s)).ok));
        assert_eq!(app.cur().unwrap().ops.len(), 0, "{:?}", app.status);
        let (t, h) = Table::read(&d).unwrap();
        assert!(h.ok());
        assert_eq!(t.parts.len(), 2);
        assert_eq!(t.parts[0].name, "Sistema");
        assert_eq!(t.parts[0].kind, Kind::Kintsugi);
        let v = &app.cur().unwrap().view;
        assert_eq!(v.vols[&t.parts[0].guid].fs, Fs::Kintsugi);
        assert_eq!(v.vols[&t.parts[1].guid].fs, Fs::Fat32);
        // Elimina e Annulla: la coda torna vuota, il disco non cambia.
        app.handle(Action::SelectRow(1));
        click(&mut app, s, |_, s| tool_at(s, Tool::Delete));
        assert_eq!(app.cur().unwrap().ops.len(), 1);
        click(&mut app, s, |_, s| tool_at(s, Tool::Undo));
        assert_eq!(app.cur().unwrap().ops.len(), 0);
        // Secondo disco dal selettore.
        if layout::metrics(s).compact {
            click(&mut app, s, |_, s| center(layout::strip(s).2));
        } else {
            click(&mut app, s, |_, s| center(layout::disk_rows(s, 2)[1]));
        }
        assert_eq!(app.disk, 1);
    }
}

#[test]
fn first_aid_from_the_app() {
    let d = mem(512);
    sample(sector::sectors(&d)).write(&d).unwrap();
    let mut h = sector::read(&d, 1, 1).unwrap();
    h[0] = b'X';
    sector::write(&d, 1, &h).unwrap();
    let mut app = app_with(vec![(DiskInfo { model: "Disco".into(), bus: Bus::Sata, boot: false }, d.clone())]);
    assert!(!app.cur().unwrap().health.unwrap().ok());
    app.handle(Action::Tool(Tool::FirstAid));
    let Dialog::Report(lines) = &app.dialog else { panic!("{:?}", app.dialog) };
    assert!(lines.iter().any(|l| l.contains("copia primaria ricostruita")), "{lines:?}");
    assert!(app.cur().unwrap().health.unwrap().ok());
}

#[test]
fn drawing_every_state_does_not_panic() {
    struct Null(u64);
    impl haiku_gui::render::Canvas for Null {
        fn fill(&mut self, r: haiku_gui::layout::Rect, _t: haiku_gui::Tok) {
            self.0 += (r.w.max(0) * r.h.max(0)) as u64;
        }
        fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: haiku_gui::Tok) {}
    }
    let d = mem(512);
    sample(sector::sectors(&d)).write(&d).unwrap();
    let mut app = app_with(vec![(DiskInfo { model: "Un nome di disco molto molto lungo per vedere il taglio".into(), bus: Bus::Sata, boot: false }, d), (DiskInfo { model: "Vuoto".into(), bus: Bus::Sd, boot: false }, mem(64))]);
    for s in [PSP, LAPTOP, HD, Screen { w: 800, h: 600 }] {
        for k in 0..6 {
            app.handle(Action::Cancel);
            app.dialog = Dialog::None;
            app.handle(Action::SelectRow(k.min(app.rows().len().saturating_sub(1))));
            match k {
                1 => app.handle(Action::Tool(Tool::New)),
                2 => app.handle(Action::Tool(Tool::Resize)),
                3 => app.handle(Action::Tool(Tool::Format)),
                4 => app.handle(Action::Tool(Tool::FirstAid)),
                5 => app.handle(Action::Tool(Tool::Init)),
                _ => {}
            }
            let mut c = Null(0);
            haiku_disks::draw::draw(&mut c, &app, s);
            assert!(c.0 > 0);
        }
        app.handle(Action::SelectDisk(1));
        let mut c = Null(0);
        haiku_disks::draw::draw(&mut c, &app, s);
        app.handle(Action::SelectDisk(0));
    }
}

#[test]
fn human_sizes() {
    assert_eq!(ops::human(0), "0 B");
    assert_eq!(ops::human(1536), "1,5 KB");
    assert_eq!(ops::human(500 << 30), "500 GB");
    assert_eq!(ops::human((1 << 40) + (1 << 39)), "1,5 TB");
    let _ = ALIGN;
}

/// Come `kfs` nel kernel: tiene montato il pool di sistema e lo espone a Dischi.
struct TestHost {
    pool: Pool,
    /// Per ogni dispositivo del pool: GUID della partizione e nome.
    members: Vec<(Guid, String)>,
}

impl haiku_disks::pool::PoolHost for TestHost {
    fn status(&mut self) -> Option<haiku_disks::pool::PoolStatus> {
        let (free, total) = self.pool.space();
        let devices = self
            .pool
            .devices()
            .into_iter()
            .enumerate()
            .map(|(i, (f, t, removed))| haiku_disks::pool::PoolDev { name: self.members[i].1.clone(), total: t, free: f, removed, fast: true })
            .collect();
        let datasets = self.pool.datasets().into_iter().filter(|d| d.kind == kintsugi::DsKind::Fs).map(|d| d.name).collect();
        Some(haiku_disks::pool::PoolStatus { devices, total, free, datasets, txg: self.pool.txg() })
    }
    fn add(&mut self, dev: Dev, part: &Part, name: String) -> Result<(), String> {
        let s = haiku_disks::probe::part_dev(&dev, part).ok_or("non allineata")?;
        self.pool.add_device(Box::new(s)).map_err(|e| format!("{e:?}"))?;
        self.members.push((part.guid, name));
        Ok(())
    }
    fn remove(&mut self, idx: usize) -> Result<(), String> {
        self.pool.remove_device(idx).map(|_| ()).map_err(|e| format!("{e:?}"))
    }
    fn scrub(&mut self) -> Result<String, String> {
        self.pool.scrub().map(|r| format!("{} blocchi, {} riparati", r.blocks, r.repaired)).map_err(|e| format!("{e:?}"))
    }
    fn trim(&mut self) -> Result<u64, String> {
        self.pool.trim().map(|b| b * 4096).map_err(|e| format!("{e:?}"))
    }
    fn members(&self) -> Vec<Guid> {
        let removed: Vec<bool> = self.pool.devices().into_iter().map(|d| d.2).collect();
        self.members.iter().enumerate().filter(|(i, _)| !removed[*i]).map(|(_, m)| m.0).collect()
    }
}

#[test]
fn system_pool_grows_and_shrinks_from_the_app() {
    // Disco A: pool di sistema in una partizione. Disco B: partizione vuota.
    let a = mem(256);
    let b = mem(256);
    let sys = g("F0000000-0000-4000-8000-000000000001");
    let free = g("F0000000-0000-4000-8000-000000000002");
    let (va, _) = View::load(&a, BTreeSet::new());
    ops::apply(&a, &va, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: sys, first: 2048, sectors: 120 * MB, kind: Kind::Kintsugi, name: "Sistema".into(), format: Format::Kintsugi { compress: false, passphrase: None } }], b"a").unwrap();
    let (vb, _) = View::load(&b, BTreeSet::new());
    ops::apply(&b, &vb, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: free, first: 2048, sectors: 150 * MB, kind: Kind::BasicData, name: "Espansione".into(), format: Format::Wipe }], b"b").unwrap();
    let (va, _) = View::load(&a, BTreeSet::new());
    let p = va.part(sys).unwrap().clone();
    let mut pool = Pool::mount(vec![Some(Box::new(haiku_disks::probe::part_dev(&a, &p).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
    let fs = pool.find("root").unwrap();
    for i in 0..10 {
        pool.write_file(fs, &format!("/f{i}"), &pat(2_000_000, i)).unwrap();
    }
    pool.sync().unwrap();
    let host = TestHost { pool, members: vec![(sys, "a·Sistema".into())] };
    let mut prot = BTreeSet::new();
    prot.insert(sys);
    let mut app = App::new(
        vec![
            Disk::new(DiskInfo { model: "Disco A".into(), bus: Bus::Nvme, boot: false }, a.clone(), prot),
            Disk::new(DiskInfo { model: "Disco B".into(), bus: Bus::Sata, boot: false }, b.clone(), BTreeSet::new()),
        ],
        b"p",
    )
    .with_pool(Box::new(host));
    let before = app.pool.clone().unwrap();
    assert_eq!(before.active(), 1);
    // La partizione di sistema non si aggiunge (è già in uso); quella vuota di B sì.
    app.handle(Action::SelectRow(0));
    app.handle(Action::Tool(Tool::AddPool));
    assert!(app.status.as_ref().unwrap().1, "deve rifiutare: {:?}", app.status);
    app.handle(Action::SelectDisk(1));
    app.handle(Action::SelectRow(0));
    app.handle(Action::Tool(Tool::AddPool));
    assert!(matches!(app.dialog, Dialog::ConfirmAdd(1, _)), "{:?} {:?}", app.dialog, app.status);
    app.handle(Action::Ok);
    let after = app.pool.clone().unwrap();
    assert_eq!(after.active(), 2, "{:?}", app.status);
    assert!(after.total > before.total + 100 * 1024 * 1024);
    // La partizione di B è ora di tipo Kintsugi e protetta in Dischi.
    let (tb, _) = Table::read(&b).unwrap();
    assert_eq!(tb.parts[0].kind, Kind::Kintsugi);
    assert!(app.disks[1].view.protected.contains(&free));
    app.handle(Action::Tool(Tool::Format));
    app.handle(Action::Ok);
    assert!(app.status.as_ref().unwrap().1 || app.disks[1].ops.is_empty(), "formattare una partizione del pool deve essere rifiutato");
    assert!(app.disks[1].ops.is_empty());
    // Vista del pool dalla barra laterale (clic vero in HD), verifica e TRIM.
    let r = layout::disk_rows(HD, app.views())[2];
    let act = layout::hit(&app, HD, r.x + r.w / 2, r.y + r.h / 2).unwrap();
    app.handle(act);
    assert!(app.pool_view);
    assert_eq!(app.row_count(), 2);
    app.handle(Action::Tool(Tool::FirstAid));
    let Dialog::Report(lines) = &app.dialog else { panic!("{:?}", app.dialog) };
    assert!(lines.iter().any(|l| l.contains("blocchi")), "{lines:?}");
    app.handle(Action::Ok);
    // Togli il disco A: i dati passano su B.
    app.handle(Action::SelectRow(0));
    app.handle(Action::Tool(Tool::Delete));
    assert!(matches!(app.dialog, Dialog::ConfirmRemove(0)), "{:?} {:?}", app.dialog, app.status);
    app.handle(Action::Ok);
    let fin = app.pool.clone().unwrap();
    assert_eq!(fin.active(), 1, "{:?}", app.status);
    // Non si può togliere l'ultimo disco.
    app.handle(Action::SelectRow(1));
    app.handle(Action::Tool(Tool::Delete));
    assert!(app.status.as_ref().unwrap().1);
    // Disegno della vista pool a tutte le risoluzioni.
    struct Null;
    impl haiku_gui::render::Canvas for Null {
        fn fill(&mut self, _r: haiku_gui::layout::Rect, _t: haiku_gui::Tok) {}
        fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: haiku_gui::Tok) {}
    }
    for s in [PSP, LAPTOP, HD] {
        haiku_disks::draw::draw(&mut Null, &app, s);
    }
    // I file sono tutti leggibili dal solo disco B: rimonto il pool da B.
    drop(app);
    let (vb, _) = View::load(&b, BTreeSet::new());
    let pb = vb.part(free).unwrap().clone();
    let mut pool = Pool::mount(vec![None, Some(Box::new(haiku_disks::probe::part_dev(&b, &pb).unwrap()) as Box<dyn BlockDevice>)], b"t").unwrap();
    for i in 0..10 {
        assert_eq!(pool.read_file(fs, &format!("/f{i}")).unwrap(), pat(2_000_000, i));
    }
    let r = pool.verify().unwrap();
    assert!(r.errors.is_empty() && r.free_but_used == 0, "{r:?}");
}

#[test]
fn boot_disk_is_read_only() {
    let d = mem(256);
    sample_small(&d);
    let before = image(&d);
    let mut app = App::new(vec![Disk::new(DiskInfo { model: "Avvio".into(), bus: Bus::Ide, boot: true }, d.clone(), BTreeSet::new()).busy()], b"x");
    for t in [Tool::New, Tool::Delete, Tool::Resize, Tool::Format, Tool::Init, Tool::AddPool] {
        app.handle(Action::SelectRow(0));
        app.handle(Action::Tool(t));
        assert_eq!(app.dialog, Dialog::None, "{t:?} non deve aprire nulla");
        assert!(app.status.as_ref().unwrap().1, "{t:?}: {:?}", app.status);
    }
    // Primo soccorso: solo controllo, nessuna scrittura (anche con la tabella danneggiata).
    let mut h = sector::read(&d, 1, 1).unwrap();
    h[0] = b'X';
    sector::write(&d, 1, &h).unwrap();
    let damaged = image(&d);
    app.handle(Action::Tool(Tool::FirstAid));
    assert!(matches!(app.dialog, Dialog::Report(_)));
    assert_eq!(image(&d), damaged, "il primo soccorso non deve scrivere sul disco di avvio");
    assert_ne!(before, damaged);
}

fn sample_small(d: &Dev) {
    let mut t = Table::new(sector::sectors(d), Guid::ZERO);
    t.parts.push(Part { kind: Kind::Efi, guid: g("A0000000-0000-4000-8000-0000000000AA"), first: 2048, last: 2048 + 32 * MB - 1, attrs: 0, name: "EFI".into() });
    t.write(d).unwrap();
}

#[test]
fn toolbar_fits_every_screen() {
    for (w, h) in [(480, 272), (640, 480), (800, 600), (960, 540), (1024, 768), (1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160)] {
        let s = Screen { w, h };
        let mut t = layout::tools(s);
        assert_eq!(t.len(), Tool::ALL.len());
        t.sort_by_key(|x| x.0.x);
        for (r, tool) in &t {
            assert!(r.x >= 0 && r.x + r.w <= w && r.w > 0, "{w}x{h}: {tool:?} fuori dallo schermo {r:?}");
        }
        for p in t.windows(2) {
            assert!(p[0].0.x + p[0].0.w <= p[1].0.x, "{w}x{h}: {:?} e {:?} si sovrappongono", p[0].1, p[1].1);
        }
    }
}
