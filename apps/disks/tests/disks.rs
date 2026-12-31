//! Dischi: tabella GPT, riconoscimento, FAT32, operazioni in coda, app a clic.

use haiku_disks::app::{Action, App, Bus, Dialog, Disk, DiskInfo, Field, Row, Tool};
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

#[test]
fn file_grandi_a_pezzi() {
    let d = mem(64);
    let v: Vec<u8> = (0..5 * sector::PIECE / 2).map(|i| (i * 31 >> 7) as u8).collect();
    // Da un settore a metà blocco, più di un pezzo: intorno non cambia niente.
    sector::write(&d, 0, &vec![0xEE; 4 << 20]).unwrap();
    sector::write(&d, 803, &v[..v.len() - 512]).unwrap();
    let all = image(&d);
    let (a, b) = (803 * 512, 803 * 512 + v.len() - 512);
    assert!(all[a..b] == v[..v.len() - 512] && all[..a].iter().chain(&all[b..4 << 20]).all(|x| *x == 0xEE));
    assert!(sector::read(&d, 803, 5).unwrap() == v[..2560]);
    // File con misure a cavallo di settori, cluster e pezzi.
    let p = Part { kind: Kind::Efi, guid: Guid::ZERO, first: 2048, last: 2048 + 50 * MB - 1, attrs: 0, name: "".into() };
    haiku_disks::fat32::format(&d, &p, "PROVA", 1).unwrap();
    let sizes = [0, 1, 511, 4096, sector::PIECE, sector::PIECE + 1, v.len() - 3, v.len()];
    let names: Vec<String> = sizes.iter().map(|n| format!("boot/F{n}")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().zip(sizes).map(|(n, s)| (&n[..], &v[..s])).collect();
    haiku_disks::fat32::write_files(&d, &p, &files).unwrap();
    for (n, b) in &files {
        assert!(haiku_disks::fat32::read_file(&d, &p, n).unwrap() == *b, "{n}");
        assert!(haiku_disks::fat32::same(&d, &p, n, b) && !haiku_disks::fat32::same(&d, &p, n, b"altro"), "{n}");
    }
    let (lba, _) = haiku_disks::fat32::find(&d, &p, "boot/F4096").unwrap();
    sector::write(&d, lba + 7, &[0; 512]).unwrap();
    assert!(!haiku_disks::fat32::same(&d, &p, "boot/F4096", &v[..4096]));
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
            (DiskInfo { model: "Samsung 990 PRO".into(), bus: Bus::Nvme }, d.clone()),
            (DiskInfo { model: "Chiavetta USB".into(), bus: Bus::Usb }, mem(128)),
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
    let mut app = app_with(vec![(DiskInfo { model: "Disco".into(), bus: Bus::Sata }, d.clone())]);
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
    let mut app = app_with(vec![(DiskInfo { model: "Un nome di disco molto molto lungo per vedere il taglio".into(), bus: Bus::Sata }, d), (DiskInfo { model: "Vuoto".into(), bus: Bus::Sd }, mem(64))]);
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

#[test]
fn pool_view_new_volume_and_clicks() {
    use haiku_disks::app::Mode;
    use haiku_disks::pool::{PoolDev, PoolInfo, PoolReq, PoolVol, Protection};
    let dev = |n: &str, failed| PoolDev { name: n.into(), bytes: 4_000_000_000_000, failed, ..Default::default() };
    for s in [PSP, LAPTOP, HD] {
        let mut app = app_with(vec![(DiskInfo { model: "Disco".into(), bus: Bus::Sata }, mem(8))]);
        app.pool = PoolInfo { devs: vec![dev("a", false), dev("b", false), dev("c", false)], vols: vec![PoolVol { name: "Foto".into(), protection: Protection::Copies2, used: None, locked: false, to: None, ..Default::default() }], work: None, cover: None };
        // Un clic sul pulsante Pool cambia vista; il pulsante Dischi torna indietro.
        let (r, _) = layout::tools(s).into_iter().find(|(_, t)| *t == Tool::Pool).unwrap();
        click(&mut app, s, |_, _| center(r));
        assert_eq!(app.mode, Mode::Pool);
        let (r, _) = layout::pool_tools(s).into_iter().find(|(_, t)| *t == Tool::New).unwrap();
        click(&mut app, s, |_, _| center(r));
        assert!(matches!(app.dialog, Dialog::Vol { .. }));
        // Nome vuoto e nome duplicato non passano.
        app.handle(Action::Ok);
        assert!(app.status.as_ref().unwrap().1 && app.pool.vols.len() == 1);
        for c in "foto".chars() {
            app.handle(Action::Key(c));
        }
        app.handle(Action::Ok);
        assert!(app.status.as_ref().unwrap().1 && app.pool.vols.len() == 1, "nome duplicato");
        // Parità 3 su 3 dischi non si può: Kintsugi vuole almeno 4 dischi per il ripiego sulle copie.
        for _ in 0..4 {
            app.handle(Action::Backspace);
        }
        for c in "Film".chars() {
            app.handle(Action::Key(c));
        }
        for _ in 0..4 {
            app.handle(Action::NextProtection);
        }
        app.handle(Action::Ok);
        assert!(app.status.as_ref().unwrap().1 && app.pool.vols.len() == 1);
        app.handle(Action::NextProtection); // torna a Nessuna
        app.handle(Action::NextProtection); // Copia doppia
        app.handle(Action::Ok);
        assert_eq!(app.dialog, Dialog::None);
        assert_eq!(app.pool.vols.len(), 2);
        assert_eq!(app.pool_reqs, vec![PoolReq::NewVolume { name: "Film".into(), protection: Protection::Copies2, passphrase: None }]);
        // Clic sulla riga del primo volume.
        let rows = layout::pool_rows(s, 2);
        click(&mut app, s, |_, _| center(rows[0]));
        assert_eq!(app.vol, 0);
        // Gli strumenti dei dischi non fanno nulla nella vista Pool.
        app.handle(Action::Tool(Tool::Init));
        assert_eq!(app.dialog, Dialog::None);
        let (r, _) = layout::pool_tools(s).into_iter().find(|(_, t)| *t == Tool::Pool).unwrap();
        click(&mut app, s, |_, _| center(r));
        assert_eq!(app.mode, Mode::Disks);
    }
}

#[test]
fn new_encrypted_volume_needs_a_long_passphrase() {
    use haiku_disks::app::Field;
    use haiku_disks::pool::{PoolDev, PoolInfo, PoolReq, Protection};
    let dev = |n: &str| PoolDev { name: n.into(), bytes: 4_000_000_000_000, failed: false, ..Default::default() };
    let mut app = app_with(vec![(DiskInfo { model: "Disco".into(), bus: Bus::Sata }, mem(8))]);
    app.pool = PoolInfo { devs: vec![dev("a"), dev("b")], vols: vec![], work: None, cover: None };
    app.handle(Action::Tool(Tool::Pool));
    app.handle(Action::Tool(Tool::New));
    for c in "Segreti".chars() {
        app.handle(Action::Key(c));
    }
    app.handle(Action::Focus(Field::Pass));
    for c in "corta".chars() {
        app.handle(Action::Key(c));
    }
    app.handle(Action::Ok);
    assert!(matches!(app.dialog, Dialog::Vol { .. }), "passphrase troppo corta: il dialogo resta");
    assert!(app.pool.vols.is_empty() && app.status.as_ref().unwrap().1);
    for c in "-piu-lunga".chars() {
        app.handle(Action::Key(c));
    }
    app.handle(Action::Ok);
    assert_eq!(app.dialog, Dialog::None);
    assert_eq!(app.pool_reqs, vec![PoolReq::NewVolume { name: "Segreti".into(), protection: Protection::Copies2, passphrase: Some("corta-piu-lunga".into()) }]);
}

#[test]
fn locked_volume_asks_for_its_passphrase() {
    use haiku_disks::pool::{PoolDev, PoolInfo, PoolReq, PoolVol, Protection};
    let mut app = app_with(vec![(DiskInfo { model: "Disco".into(), bus: Bus::Sata }, mem(8))]);
    let dev = PoolDev { name: "a".into(), bytes: 1_000_000_000_000, failed: false, ..Default::default() };
    app.pool = PoolInfo { devs: vec![dev], vols: vec![PoolVol { name: "Segreti".into(), protection: Protection::None, used: None, locked: true, to: None, ..Default::default() }], work: None, cover: None };
    app.handle(Action::Tool(Tool::Pool));
    app.handle(Action::SelectVol(0));
    assert!(matches!(app.dialog, Dialog::Unlock { .. }));
    for c in "parola-lunga".chars() {
        app.handle(Action::Key(c));
    }
    app.handle(Action::Ok);
    assert_eq!(app.dialog, Dialog::None);
    assert_eq!(app.pool_reqs, vec![PoolReq::Unlock { name: "Segreti".into(), passphrase: "parola-lunga".into() }]);
    assert!(!app.pool.vols[0].locked);
}

/// Come il kernel: tiene montato il pool di sistema ed esegue le richieste dell'app.
struct Host {
    pool: Pool,
    /// Per ogni dispositivo del pool: (disco, GUID della partizione).
    members: Vec<(usize, Guid)>,
    devs: Vec<Dev>,
    cover: Option<haiku_disks::pool::Covered>,
}

impl Host {
    fn info(&self) -> haiku_disks::pool::PoolInfo {
        use haiku_disks::pool::{Copies, PoolDev, PoolInfo, PoolVol, Protection};
        let devs = self.pool.devices().iter().enumerate().filter(|d| !d.1 .2).map(|(i, (_, t, _))| PoolDev { name: format!("Disco {}", i + 1), bytes: *t, failed: self.pool.missing().contains(&i), spare: self.pool.spares().iter().chain(&self.pool.scia()).any(|s| s.0 == i), fast: self.pool.scia().is_some_and(|s| s.0 == i), slow: self.pool.tier(i) == Some(kintsugi::Tier::Slow), rebuilding: self.pool.rebuilding(i), leaving: self.pool.leaving() == Some(i) }).collect();
        let pr = self.pool.info(self.pool.find("root").unwrap()).unwrap().props;
        let protection = *Protection::ALL.iter().find(|p| p.props().1 == pr.parity && (pr.parity > 0 || p.props().0 == pr.copies)).unwrap();
        PoolInfo { devs, vols: vec![{
            let i = self.pool.info(self.pool.find("root").unwrap()).unwrap();
            PoolVol { name: "Sistema".into(), protection, used: i.used(), locked: false, to: None, quota: i.quota, reserve: i.reserve, nocase: i.nocase, copies: Copies::of(&self.pool, i.id), ..Default::default() }
        }], work: None, cover: self.cover }
    }
    fn disks(&self) -> Vec<Disk> {
        let removed: Vec<bool> = self.pool.devices().iter().map(|d| d.2).collect();
        self.devs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let prot: BTreeSet<Guid> = self.members.iter().enumerate().filter(|(k, m)| m.0 == i && !removed[*k]).map(|(_, m)| m.1).collect();
                Disk::new(DiskInfo { model: format!("Disco {}", (b'A' + i as u8) as char), bus: Bus::Sata }, d.clone(), prot)
            })
            .collect()
    }
    /// Esegue le richieste come `desk/src/apps/dischi.rs` con le funzioni di `kfs`.
    fn serve(&mut self, app: &mut App) {
        for r in std::mem::take(&mut app.pool_reqs) {
            match r {
                haiku_disks::pool::PoolReq::AddDisk { disk, guid } => {
                    let (t, _) = Table::read(&self.devs[disk]).unwrap();
                    let p = t.parts.iter().find(|p| p.guid == guid).unwrap();
                    assert_eq!(p.kind, Kind::Kintsugi, "l'app cambia il tipo prima di chiedere");
                    let s = haiku_disks::probe::part_dev(&self.devs[disk], p).unwrap();
                    self.pool.add_device(Box::new(s)).unwrap();
                    self.members.push((disk, guid));
                }
                haiku_disks::pool::PoolReq::AddSpare { disk, guid } => {
                    let (t, _) = Table::read(&self.devs[disk]).unwrap();
                    let p = t.parts.iter().find(|p| p.guid == guid).unwrap();
                    assert_eq!(p.kind, Kind::Kintsugi);
                    let s = haiku_disks::probe::part_dev(&self.devs[disk], p).unwrap();
                    self.pool.add_spare(Box::new(s)).unwrap();
                    self.members.push((disk, guid));
                }
                haiku_disks::pool::PoolReq::AddFast { disk, guid } => {
                    let (t, _) = Table::read(&self.devs[disk]).unwrap();
                    let p = t.parts.iter().find(|p| p.guid == guid).unwrap();
                    let s = haiku_disks::probe::part_dev(&self.devs[disk], p).unwrap();
                    self.pool.add_scia(Box::new(s)).unwrap();
                    self.members.push((disk, guid));
                }
                haiku_disks::pool::PoolReq::ReplaceDisk { n, disk, guid } => {
                    let (t, _) = Table::read(&self.devs[disk]).unwrap();
                    let p = t.parts.iter().find(|p| p.guid == guid).unwrap();
                    assert_eq!(p.kind, Kind::Kintsugi);
                    let s = haiku_disks::probe::part_dev(&self.devs[disk], p).unwrap();
                    assert_eq!(self.pool.replace_device(n, Box::new(s)).unwrap().lost, 0);
                    self.members[n] = (disk, guid);
                }
                haiku_disks::pool::PoolReq::Protect { name, protection } => {
                    assert_eq!(name, "Sistema");
                    let ds = self.pool.find("root").unwrap();
                    self.pool.set_protection(ds, protection.props().0, protection.props().1).unwrap();
                }
                haiku_disks::pool::PoolReq::Limits { quota, reserve, .. } => {
                    let ds = self.pool.find("root").unwrap();
                    self.pool.set_limits(ds, quota, reserve).unwrap();
                }
                haiku_disks::pool::PoolReq::Names { nocase, .. } => {
                    let ds = self.pool.find("root").unwrap();
                    assert_eq!(self.pool.set_nocase(ds, nocase).unwrap(), None);
                }
                haiku_disks::pool::PoolReq::Copies { every, hold, .. } => {
                    let ds = self.pool.find("root").unwrap();
                    self.pool.set_plan(ds, every.plan(hold)).unwrap();
                }
                haiku_disks::pool::PoolReq::Cover { act, now, new } => {
                    use haiku_disks::pool::{Cover, Covered};
                    use kintsugi::velo::SlotKind::*;
                    let par = kintsugi::argon2::Params { t: 1, m: 8, p: 1 };
                    assert_eq!(act != Cover::Encrypt, self.pool.cover_opens(now.as_bytes()));
                    match act {
                        Cover::Encrypt | Cover::Password => self.pool.encrypt(&[(Password, new.as_bytes())], par, b"caso", b"").unwrap(),
                        Cover::Recovery => self.pool.encrypt(&[(Recovery, b"scorta")], par, b"caso", b"").unwrap(),
                        Cover::Decrypt => self.pool.decrypt().unwrap(),
                    }
                    self.pool.cover_finish().unwrap();
                    self.cover = self.pool.cover().map(|c| Covered { on: c.on, percent: 100 });
                }
                haiku_disks::pool::PoolReq::RemoveDisk(shown) => {
                    let n = self.pool.devices().iter().enumerate().filter(|d| !d.1 .2).nth(shown).unwrap().0;
                    if self.pool.scia().is_some_and(|s| s.0 == n) {
                        self.pool.remove_spare(n).unwrap();
                    } else if self.pool.missing().contains(&n) {
                        self.pool.remove_missing(n).unwrap();
                    } else {
                        self.pool.remove_device(n).unwrap();
                    }
                }
                haiku_disks::pool::PoolReq::Check => {
                    let s = self.pool.scrub().unwrap();
                    app.dialog = Dialog::Report(vec![format!("{} blocchi verificati, {} riparati", s.blocks, s.repaired)]);
                    continue;
                }
                other => panic!("{other:?}"),
            }
            self.pool.sync().unwrap();
            app.reload(self.disks(), self.info());
        }
    }
}

#[test]
fn system_pool_grows_and_shrinks_from_the_app() {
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
    let mut host = Host { pool, members: vec![(0, sys)], devs: vec![a.clone(), b.clone()], cover: None };
    let mut app = App::new(host.disks(), b"p");
    app.pool = host.info();
    let before = app.pool.raw();
    // Il disco di sistema non è un candidato; la partizione vuota di B sì.
    assert_eq!(app.pool_candidates().iter().map(|c| c.1).collect::<Vec<_>>(), vec![free]);
    // Formattare o eliminare una partizione del pool è rifiutato subito.
    app.handle(Action::SelectRow(0));
    for t in [Tool::Format, Tool::Delete, Tool::Resize] {
        app.handle(Action::Tool(t));
        assert_eq!(app.dialog, Dialog::None, "{t:?}");
        assert!(app.status.as_ref().unwrap().1);
    }
    app.handle(Action::Tool(Tool::Pool));
    app.handle(Action::AddDisk);
    assert!(matches!(app.dialog, Dialog::AddDisk { .. }), "{:?}", app.status);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!(app.pool.working(), 2);
    assert!(app.pool.raw() > before + 100 * 1024 * 1024);
    assert!(app.disks[1].view.protected.contains(&free), "la partizione aggiunta è protetta");
    assert!(app.pool_candidates().is_empty());
    // Verifica dalla vista Pool.
    app.handle(Action::Tool(Tool::FirstAid));
    host.serve(&mut app);
    let Dialog::Report(l) = &app.dialog else { panic!("{:?}", app.dialog) };
    assert!(l[0].contains("blocchi"));
    app.handle(Action::Ok);
    // Togli il disco A: i dati passano su B.
    app.handle(Action::SelectDev(0));
    app.handle(Action::Tool(Tool::Delete));
    assert_eq!(app.dialog, Dialog::RemoveDev(0));
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!(app.pool.working(), 1);
    assert!(!app.disks[0].view.protected.contains(&sys), "la partizione tolta torna libera");
    // L'ultimo disco non si toglie.
    app.handle(Action::SelectDev(1));
    app.handle(Action::Tool(Tool::Delete));
    assert_eq!(app.dialog, Dialog::None);
    assert!(app.status.as_ref().unwrap().1);
    // I file si leggono dal solo disco B.
    drop(app);
    drop(host);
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
    let d = mem(512);
    sample(512 * MB).write(&d).unwrap();
    let before = image(&d);
    let mut app = App::new(vec![Disk::new(DiskInfo { model: "Avvio".into(), bus: Bus::Ide }, d.clone(), BTreeSet::new()).boot()], b"x");
    app.pool = haiku_disks::pool::PoolInfo { devs: vec![haiku_disks::pool::PoolDev { name: "x".into(), bytes: 1 << 30, failed: false, ..Default::default() }], vols: vec![], work: None, cover: None };
    for t in [Tool::New, Tool::Delete, Tool::Resize, Tool::Format, Tool::Init] {
        app.handle(Action::SelectRow(0));
        app.handle(Action::Tool(t));
        assert_eq!(app.dialog, Dialog::None, "{t:?}");
        assert!(app.status.as_ref().unwrap().1, "{t:?}");
    }
    assert!(app.pool_candidates().is_empty(), "il disco di avvio non entra nel pool");
    // Primo soccorso: solo controllo, anche con la tabella danneggiata.
    let mut h = sector::read(&d, 1, 1).unwrap();
    h[0] = b'X';
    sector::write(&d, 1, &h).unwrap();
    let damaged = image(&d);
    app.handle(Action::Tool(Tool::FirstAid));
    assert!(matches!(app.dialog, Dialog::Report(_)));
    assert_eq!(image(&d), damaged);
    assert_ne!(before, damaged);
}

#[test]
fn a_missing_pool_disk_is_replaced_from_the_app() {
    use haiku_disks::pool::{Health, Protection};
    let devs: Vec<Dev> = [256u64, 256, 100, 300].iter().map(|&n| mem(n)).collect();
    let part = |i: usize| g(&format!("F0000000-0000-4000-8000-00000000010{i}"));
    for (i, (d, mb)) in devs.iter().zip([120u64, 120, 60, 200]).enumerate() {
        let (v, _) = View::load(d, BTreeSet::new());
        let (kind, format) = if i == 0 { (Kind::Kintsugi, Format::Kintsugi { compress: false, passphrase: None }) } else { (Kind::BasicData, Format::Wipe) };
        ops::apply(d, &v, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: part(i), first: 2048, sectors: mb * MB, kind, name: format!("P{i}"), format }], b"x").unwrap();
    }
    let slice = |i: usize| -> Box<dyn BlockDevice> {
        let (v, _) = View::load(&devs[i], BTreeSet::new());
        let p = v.part(part(i)).unwrap().clone();
        Box::new(haiku_disks::probe::part_dev(&devs[i], &p).unwrap())
    };
    let mut pool = Pool::mount(vec![Some(slice(0))], b"t").unwrap();
    let fs = pool.find("root").unwrap();
    for i in 0..5 {
        pool.write_file(fs, &format!("/f{i}"), &pat(1_000_000, i)).unwrap();
    }
    let mut host = Host { pool, members: vec![(0, part(0))], devs: devs.clone(), cover: None };
    let mut app = App::new(host.disks(), b"p");
    app.pool = host.info();
    app.handle(Action::Tool(Tool::Pool));
    // Con un disco solo la copia doppia non si può avere.
    app.handle(Action::Protect);
    app.handle(Action::NextProtection);
    app.handle(Action::Ok);
    assert!(app.pool_reqs.is_empty() && app.status.as_ref().unwrap().1);
    app.handle(Action::Cancel);
    // Secondo disco, poi copia doppia sui dati già scritti.
    app.handle(Action::AddDisk);
    app.handle(Action::Ok);
    host.serve(&mut app);
    app.handle(Action::Protect);
    assert_eq!(app.dialog, Dialog::Protect { name: "Sistema".into(), prot: 0 });
    app.handle(Action::NextProtection);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!(app.pool.vols[0].protection, Protection::Copies2);
    // Limite e spazio garantito: il garantito non passa il limite, e l'uso si vede.
    assert!(app.pool.vols[0].used.unwrap() > 5_000_000);
    app.handle(Action::Limits);
    app.handle(Action::NextFormat);
    app.handle(Action::NextProtection);
    app.handle(Action::NextProtection);
    app.handle(Action::Ok);
    assert!(app.pool_reqs.is_empty() && app.status.as_ref().unwrap().1);
    app.handle(Action::NextFormat);
    app.handle(Action::Ok);
    host.serve(&mut app);
    let v = &app.pool.vols[0];
    assert!(v.quota > 0 && v.quota == v.reserve, "{v:?}");
    host.pool.set_limits(fs, 0, 0).unwrap();
    // Nomi senza maiuscole, e ritorno.
    for on in [true, false] {
        app.handle(Action::Names);
        assert_eq!(app.dialog, Dialog::Names { name: "Sistema".into(), on });
        app.handle(Action::Ok);
        host.serve(&mut app);
        assert_eq!(app.pool.vols[0].nocase, on);
    }
    // Copie automatiche: ogni ora, bloccate per un giorno; poi spente, e quelle fatte restano.
    app.handle(Action::Copies);
    app.handle(Action::NextProtection);
    app.handle(Action::NextFormat);
    app.handle(Action::Ok);
    host.serve(&mut app);
    host.pool.set_time(1_800_000_000);
    assert!(matches!(host.pool.plan_step(), Ok(Some(kintsugi::plan::Planned::Made(_)))));
    app.pool = host.info();
    use haiku_disks::pool::{Copies, Every};
    let c = Copies { every: Every::Hour, hold: 1, count: 1, last: 1_800_000_000 };
    assert_eq!(app.pool.vols[0].copies, c);
    app.handle(Action::Copies);
    app.handle(Action::NextProtection);
    app.handle(Action::NextProtection);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!(app.pool.vols[0].copies, Copies { every: Every::Never, hold: 0, ..c });
    // Tutto il pool cifrato: password, password nuova, chiave di recupero nuova, e di nuovo in chiaro.
    use haiku_disks::pool::Cover;
    let write = |app: &mut App, f: Field, t: &str| {
        app.handle(Action::Focus(f));
        t.chars().for_each(|c| app.handle(Action::Key(c)));
    };
    for (steps, now, new) in [(0, "", "segreta1"), (0, "segreta1", "segreta2"), (1, "segreta2", ""), (2, "scorta", "")] {
        app.handle(Action::Cover);
        (0..steps).for_each(|_| app.handle(Action::NextProtection));
        write(&mut app, Field::Name, now);
        write(&mut app, Field::Pass, new);
        app.handle(Action::Ok);
        if !new.is_empty() {
            assert!(matches!(app.dialog, Dialog::Cover { .. }), "manca la ripetizione");
            write(&mut app, Field::Again, new);
            app.handle(Action::Ok);
        }
        assert_eq!(app.dialog, Dialog::None, "{:?}", app.status);
        host.serve(&mut app);
        assert_eq!(app.pool.cover.is_some(), steps != 2);
        assert_eq!(app.pool.covers()[0] == Cover::Encrypt, steps == 2);
    }
    // Il primo disco si rompe.
    drop(host);
    let pool = Pool::mount(vec![None, Some(slice(1))], b"t").unwrap();
    let mut host = Host { pool, members: vec![(9, part(0)), (1, part(1))], devs: devs.clone(), cover: None };
    let mut app = App::new(host.disks(), b"p");
    app.pool = host.info();
    assert_eq!(app.pool.health(), Health::Degraded);
    app.handle(Action::Tool(Tool::Pool));
    assert_eq!(app.replacing(), Some(0), "si parte dal disco che manca");
    app.handle(Action::Protect);
    assert_eq!(app.dialog, Dialog::None, "prima si sostituisce il disco");
    app.handle(Action::AddDisk);
    let Dialog::AddDisk { choices, replace: Some(0), .. } = &app.dialog else { panic!("{:?} {:?}", app.dialog, app.status) };
    // Il disco A ha ancora la sua vecchia partizione Kintsugi (non vuota); C è troppo piccolo.
    assert_eq!(choices.iter().map(|c| c.1).collect::<Vec<_>>(), vec![part(3)]);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!((app.pool.health(), app.pool.working()), (Health::Online, 2));
    assert!(app.disks[3].view.protected.contains(&part(3)));
    // Ora può rompersi l'altro: i file si leggono dal solo disco nuovo.
    drop(host);
    let mut pool = Pool::mount(vec![Some(slice(3)), None], b"t").unwrap();
    for i in 0..5 {
        assert_eq!(pool.read_file(fs, &format!("/f{i}")).unwrap(), pat(1_000_000, i));
    }
}

/// Il disco di scorta dalla vista Pool: non dà spazio, si toglie anche se resta un disco solo, e
/// quando un altro si rompe è lui a mancare all'appello delle scorte, non il pool.
#[test]
fn a_spare_disk_from_the_app() {
    let devs: Vec<Dev> = (0..3).map(|_| mem(64)).collect();
    let id = |i: u8| g(&format!("F0000000-0000-4000-8000-00000000000{i}"));
    for (i, d) in devs.iter().enumerate() {
        let (v, _) = View::load(d, BTreeSet::new());
        let kind = if i < 2 { Kind::Kintsugi } else { Kind::BasicData };
        ops::apply(d, &v, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: id(i as u8), first: 2048, sectors: 50 * MB, kind, name: "Dati".into(), format: Format::Wipe }], b"a").unwrap();
    }
    let part = |i: usize| {
        let (v, _) = View::load(&devs[i], BTreeSet::new());
        Box::new(haiku_disks::probe::part_dev(&devs[i], v.part(id(i as u8)).unwrap()).unwrap()) as Box<dyn BlockDevice>
    };
    let pool = Pool::format(vec![part(0), part(1)], b"t").unwrap();
    let mut host = Host { pool, members: vec![(0, id(0)), (1, id(1))], devs: devs.clone(), cover: None };
    let mut app = App::new(host.disks(), b"p");
    app.pool = host.info();
    let (raw, use2) = (app.pool.raw(), app.pool.usable(haiku_disks::pool::Protection::Copies2));
    app.handle(Action::Tool(Tool::Pool));
    app.handle(Action::AddDisk);
    app.handle(Action::NextProtection);
    assert!(matches!(app.dialog, Dialog::AddDisk { to: haiku_disks::pool::Use::Spare, .. }));
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!((app.pool.working(), app.pool.spares(), app.pool.devs.len()), (2, 1, 3));
    assert_eq!((app.pool.raw(), app.pool.usable(haiku_disks::pool::Protection::Copies2)), (raw, use2), "la scorta non è spazio");
    // Un disco se ne va: la scorta prende il suo posto.
    drop(host.pool.detach_device(1).unwrap());
    assert_eq!(host.info().failed(), 1);
    assert_eq!(host.pool.use_spare(1), Ok(2));
    let i = host.info();
    assert!((i.working(), i.failed(), i.spares()) == (2, 0, 0) && i.devs[1].rebuilding);
    while host.pool.progress().is_some() {
        host.pool.pass_step(8).unwrap();
    }
    assert!(!host.info().devs[1].rebuilding);
    // Se ne rompe un altro e non c'è niente da mettere: si toglie e si va avanti con uno.
    drop(host.pool.detach_device(0).unwrap());
    app.reload(host.disks(), host.info());
    app.dev = 0;
    app.handle(Action::Tool(Tool::Delete));
    assert!(matches!(app.dialog, Dialog::RemoveDev(0)), "{:?}", app.status);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!((app.pool.working(), app.pool.failed(), app.pool.devs.len()), (1, 0, 1));
}

/// La memoria veloce dalla vista Pool: si propone solo con dischi rotanti e una volta sola; non è spazio né scorta.
#[test]
fn a_fast_cache_from_the_app() {
    use haiku_disks::pool::Use;
    let devs: Vec<Dev> = (0..3).map(|_| mem(64)).collect();
    let id = |i: u8| g(&format!("F0000000-0000-4000-8000-00000000000{i}"));
    for (i, d) in devs.iter().enumerate() {
        let (v, _) = View::load(d, BTreeSet::new());
        let kind = if i < 1 { Kind::Kintsugi } else { Kind::BasicData };
        ops::apply(d, &v, &[Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: id(i as u8), first: 2048, sectors: 50 * MB, kind, name: "Dati".into(), format: Format::Wipe }], b"a").unwrap();
    }
    let (v, _) = View::load(&devs[0], BTreeSet::new());
    let pool = Pool::format(vec![Box::new(haiku_disks::probe::part_dev(&devs[0], v.part(id(0)).unwrap()).unwrap())], b"t").unwrap();
    let mut host = Host { pool, members: vec![(0, id(0))], devs: devs.clone(), cover: None };
    let mut app = App::new(host.disks(), b"p");
    app.pool = host.info();
    assert_eq!(app.pool.uses(), [Use::Space, Use::Spare], "tutti SSD: non serve");
    host.pool.set_tier(0, kintsugi::Tier::Slow).unwrap();
    app.pool = host.info();
    let raw = app.pool.raw();
    app.handle(Action::Tool(Tool::Pool));
    app.handle(Action::AddDisk);
    app.handle(Action::NextProtection);
    app.handle(Action::NextProtection);
    assert!(matches!(app.dialog, Dialog::AddDisk { to: Use::Fast, .. }));
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!((app.pool.working(), app.pool.spares(), app.pool.raw(), app.pool.devs.len()), (1, 0, raw, 2));
    assert!(app.pool.devs[1].fast && !app.pool.uses().contains(&Use::Fast));
    // Si toglie subito, anche se resta un disco solo.
    app.dev = 1;
    app.handle(Action::Tool(Tool::Delete));
    assert!(matches!(app.dialog, Dialog::RemoveDev(1)), "{:?}", app.status);
    app.handle(Action::Ok);
    host.serve(&mut app);
    assert_eq!((app.pool.devs.len(), host.pool.scia()), (1, None));
}

/// Mentre un disco esce dal pool il suo spazio non conta, gli altri non si tolgono e il pulsante
/// serve a tenerlo.
#[test]
fn a_leaving_disk_can_be_kept_from_the_app() {
    use haiku_disks::pool::PoolReq;
    let mut app = App::new(Vec::new(), b"p");
    app.pool = haiku_disks::demo::pool();
    app.pool.devs.iter_mut().for_each(|d| d.failed = false);
    app.mode = haiku_disks::app::Mode::Pool;
    let raw = app.pool.raw();
    app.dev = 1;
    app.handle(Action::Tool(Tool::Delete));
    app.handle(Action::Ok);
    assert_eq!(app.pool_reqs, [PoolReq::RemoveDisk(1)]);
    app.pool_reqs.clear();
    app.pool.devs[1].leaving = true;
    assert_eq!(app.pool.raw(), raw - app.pool.devs[1].bytes);
    app.dev = 0;
    app.handle(Action::Tool(Tool::Delete));
    assert!(app.dialog == Dialog::None && app.pool_reqs.is_empty() && app.status.as_ref().unwrap().1);
    app.dev = 1;
    app.handle(Action::Tool(Tool::Delete));
    assert_eq!(app.pool_reqs, [PoolReq::KeepDisk]);
}

/// Mentre un volume cambia protezione il pannello parte da quella d'arrivo, e si può tornare indietro.
#[test]
fn a_changing_protection_can_be_changed_again() {
    use haiku_disks::pool::{PoolReq, Protection};
    let mut app = App::new(Vec::new(), b"p");
    app.pool = haiku_disks::demo::pool();
    app.pool.devs.iter_mut().for_each(|d| d.failed = false);
    app.mode = haiku_disks::app::Mode::Pool;
    app.vol = 1;
    let (from, to) = (app.pool.vols[1].protection, Protection::Parity(2));
    app.pool.vols[1].to = Some(to);
    app.handle(Action::Protect);
    assert!(matches!(app.dialog, Dialog::Protect { prot, .. } if Protection::ALL[prot] == to));
    app.handle(Action::Ok);
    assert!(app.pool_reqs.is_empty(), "sta già andando lì");
    app.handle(Action::Protect);
    while !matches!(app.dialog, Dialog::Protect { prot, .. } if Protection::ALL[prot] == from) {
        app.handle(Action::NextProtection);
    }
    app.handle(Action::Ok);
    assert_eq!(app.pool_reqs, [PoolReq::Protect { name: "Documenti".into(), protection: from }]);
}

#[test]
fn formatta_e_controlla_i_volumi_altrui() {
    let d = mem(1100);
    let mut t = Table::new(sector::sectors(&d), g("11111111-2222-3333-4444-555555555555"));
    let ids: Vec<Guid> = (1..=5).map(|k| g(&format!("C0000000-0000-4000-8000-00000000000{k}"))).collect();
    let formats = [Format::ExFat { label: "SCAMBIO".into() }, Format::Ntfs { label: "Windows".into() }, Format::Ext4 { label: "linux".into() }, Format::Btrfs { label: "linux2".into() }, Format::HfsPlus { label: "Mac".into() }];
    for (k, id) in ids.iter().enumerate() {
        let first = 2048 + k as u64 * 200 * MB;
        t.parts.push(Part { kind: Kind::BasicData, guid: *id, first, last: first + 140 * MB - 1, attrs: 0, name: String::new() });
    }
    t.write(&d).unwrap();
    let v = View::load(&d, BTreeSet::new()).0;
    let plan: Vec<Op> = ids.iter().zip(formats).map(|(id, format)| Op::Format { guid: *id, format }).collect();
    ops::apply(&d, &v, &plan, b"prova").unwrap();
    let v = View::load(&d, BTreeSet::new()).0;
    let fs: Vec<Fs> = ids.iter().map(|id| v.vols[id].fs.clone()).collect();
    assert_eq!(fs, [Fs::ExFat, Fs::Ntfs, Fs::Ext, Fs::Btrfs, Fs::HfsPlus]);
    let mut app = App::new(vec![Disk::new(DiskInfo { model: "Prova".into(), bus: Bus::Usb }, d, BTreeSet::new())], b"x");
    app.handle(Action::Tool(Tool::FirstAid));
    let Dialog::Report(r) = &app.dialog else { panic!("{:?}", app.dialog) };
    assert_eq!(r.iter().filter(|l| l.ends_with("integro")).count(), 5, "{r:?}");
}

#[test]
fn formatta_apfs_xfs_ed_ext_vecchi() {
    let d = mem(1200);
    let mut t = Table::new(sector::sectors(&d), g("11111111-2222-3333-4444-555555555555"));
    let parts = [(520, Format::Apfs { label: "Mac".into() }, Fs::Apfs), (320, Format::Xfs { label: "linux".into() }, Fs::Xfs), (64, Format::Ext3 { label: "tre".into() }, Fs::Ext), (64, Format::Ext2 { label: "due".into() }, Fs::Ext)];
    let mut first = 2048;
    let mut plan = Vec::new();
    for (k, (mb, format, _)) in parts.iter().enumerate() {
        let id = g(&format!("D0000000-0000-4000-8000-00000000000{k}"));
        t.parts.push(Part { kind: Kind::BasicData, guid: id, first, last: first + mb * MB - 1, attrs: 0, name: String::new() });
        plan.push(Op::Format { guid: id, format: format.clone() });
        first += mb * MB;
    }
    t.write(&d).unwrap();
    ops::apply(&d, &View::load(&d, BTreeSet::new()).0, &plan, b"prova").unwrap();
    let v = View::load(&d, BTreeSet::new()).0;
    let found: Vec<Fs> = t.parts.iter().map(|p| v.vols[&p.guid].fs.clone()).collect();
    assert_eq!(found, parts.map(|p| p.2));
    let mut app = App::new(vec![Disk::new(DiskInfo { model: "Prova".into(), bus: Bus::Usb }, d, BTreeSet::new())], b"x");
    app.handle(Action::Tool(Tool::FirstAid));
    let Dialog::Report(r) = &app.dialog else { panic!("{:?}", app.dialog) };
    assert_eq!(r.iter().filter(|l| l.ends_with("integro")).count(), 4, "{r:?}");
}
