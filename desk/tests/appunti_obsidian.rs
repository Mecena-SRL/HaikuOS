//! Una cartella di Obsidian in Documenti: Appunti la mostra senza riscriverla, e quel che cambia conserva la
//! forma del file (BOM, a capo di Windows). I file copiati ad app aperta si vedono subito.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::{Key, Mods};

const VAULT: [(&str, &str); 4] = [
    ("Casa.md", "\u{FEFF}---\r\ntags:\r\n  - casa\r\ncssclasses: larga\r\n---\r\n# Casa\r\n\r\n[[Lista|la lista]] %%privato%% ^a1\r\n"),
    ("Lista.md", "- [ ] pane\n\t- latte\n\n![[foto.png|300]]\n[^1]: nota"),
    ("Mappa.canvas", "{\"nodes\":[{\"id\":\"a\",\"type\":\"text\",\"text\":\"x\",\"x\":0,\"y\":0,\"width\":200,\"height\":90}],\n\"edges\":[]}"),
    ("Dentro/Sotto/Misto.md", "uno\r\ndue\ntre\n"),
];

#[test]
fn vault_intatto() {
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    let docs = d.fs.docs;
    // Solo la cartella di prova: gli esempi restano, ma in coda.
    let base = d.fs.mkdirs(docs, "Vault", 0);
    let put = |d: &mut haiku_desk::Desk, p: &str, t: &str| {
        let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
        let dir = d.fs.mkdirs(base, dir, 0);
        d.fs.add(dir, name, Kind::Text(t.into()), t.len() as u64, 0)
    };
    let files: Vec<_> = VAULT.iter().map(|v| put(&mut d, v.0, v.1)).collect();
    let text = |d: &haiku_desk::Desk, f| match &d.fs.node(f).kind {
        Kind::Text(t) => t.clone(),
        _ => panic!(),
    };
    let w = d.w as usize;
    let mut frame = vec![0u32; w * d.h as usize];
    let mut ids = Vec::new();
    // Si apre ogni file della raccolta.
    for &f in &files {
        let id = d.open(AppKind::Notes, Some(f));
        d.settle();
        d.frame(&mut frame, w);
        ids.push(id);
    }
    for (f, v) in files.iter().zip(VAULT) {
        assert_eq!(text(&d, *f), v.1, "{} riscritto solo aprendolo", v.0);
    }
    // Un file nuovo copiato ad app aperta, e uno riscritto da fuori.
    let nuovo = put(&mut d, "Nuovo.md", "# Nuovo\r\n");
    d.fs.node_mut(files[1]).kind = Kind::Text("riscritta\n".into());
    d.open(AppKind::Notes, Some(nuovo));
    d.settle();
    d.frame(&mut frame, w);
    for ch in " ok".chars() {
        d.key(Key::Char(ch), Mods::NONE);
    }
    assert_eq!(text(&d, nuovo), "# Nuovo ok\r\n");
    assert_eq!(text(&d, files[1]), "riscritta\n");
    assert_eq!(text(&d, files[0]), VAULT[0].1);
    // Rinomina dal menu (con la cartella): il file si sposta. Poi nel Cestino.
    d.menu_action(4000 + 13);
    for _ in "Nuovo".chars().chain("Vault/".chars()) {
        d.key(Key::Backspace, Mods::NONE);
    }
    for ch in "Vault/Dentro/Vecchio".chars() {
        d.key(Key::Char(ch), Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.fs.rel(base, nuovo).as_deref(), Some("Dentro/Vecchio.md"));
    d.menu_action(4000 + 14);
    assert_eq!(d.fs.node(nuovo).parent, d.fs.trash);
    d.frame(&mut frame, w);
}

#[test]
fn trova_e_fissa() {
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    let docs = d.fs.docs;
    let t = "uno due\n\nancora due\n";
    let f = d.fs.add(docs, "Prova.md", Kind::Text(t.into()), t.len() as u64, u32::MAX - 1);
    d.open(AppKind::Notes, None);
    d.settle();
    let w = d.w as usize;
    let mut frame = vec![0u32; w * d.h as usize];
    d.frame(&mut frame, w);
    let text = |d: &haiku_desk::Desk| match &d.fs.node(f).kind {
        Kind::Text(t) => t.clone(),
        _ => panic!(),
    };
    // È la più recente, quindi è aperta. Ctrl+F arriva all'app: «due» si sceglie e Canc lo toglierebbe.
    d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
    for ch in "due".chars() {
        d.key(Key::Char(ch), Mods::NONE);
    }
    assert_eq!(text(&d), t);
    // Il primo da dove si era; Invio passa al seguente (in tondo).
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Char('X'), Mods::NONE);
    assert_eq!(text(&d), "uno X\n\nancora due\n");
    d.menu_action(4000 + 15);
    assert_eq!(text(&d), "---\nfissata: true\n---\nuno X\n\nancora due\n");
    d.frame(&mut frame, w);
}
