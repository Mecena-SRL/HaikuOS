//! Dischi aperta mentre un disco si collega o si stacca (`CAMBI`): in un file a parte perché il
//! contatore è di tutto il processo e le altre prove di Dischi girano insieme.
use haiku_desk::app::{App, AppKind};
use haiku_desk::apps::dischi::{set_host, Dischi, Host, CAMBI};
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;
use haiku_disks::app::Dialog;
use std::sync::atomic::{AtomicBool, Ordering};

static TOLTO: AtomicBool = AtomicBool::new(false);

fn ospite() {
    set_host(Host { disks, pool: haiku_disks::demo::pool, new_volume: |_, _, _, _| true, unlock: |_, p| p == "segreto", add_disk: |_, _| Ok(()), add_spare: |_, _| Ok(()), add_fast: |_, _| Ok(()), replace_disk: |_, _, _| Ok("0 persi".into()), protect: |_, _, _| Ok(()), limits: |_, _, _| Ok(()), names: |_, _| Ok(()), copies: |_, _, _| Ok(()), remove_disk: |_| Ok(()), keep_disk: || Ok(()), check: || Ok("0 errori".into()), cover: |a, now, _| match a {
        haiku_disks::pool::Cover::Encrypt => Ok(Some("0123-4567-89AB-CDEF-GHJK-MNPQ".into())),
        _ if now != "segreta1" => Err("la password di adesso non è quella".into()),
        _ => Ok(None),
    } });
}

/// I dischi di prova; staccato il secondo, il terzo prende il suo posto nell'elenco.
fn disks() -> Vec<haiku_disks::app::Disk> {
    let mut v = haiku_disks::demo::disks();
    if TOLTO.load(Ordering::Relaxed) {
        v.remove(1);
    }
    v
}

fn dischi(d: &mut Desk, id: u32) -> &mut Dischi {
    unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Dischi) }
}

#[test]
fn la_conferma_non_passa_a_un_altro_disco() {
    ospite();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let id = d.open(AppKind::Disks, None);
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    d.frame(&mut buf, 1280);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    for (k, m) in [(Key::Tab, Mods::NONE), (Key::Char('n'), ctrl), (Key::Enter, Mods::NONE), (Key::Enter, ctrl)] {
        d.key(k, m);
        d.frame(&mut buf, 1280);
    }
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert_eq!((m.disk, m.pending(), m.dialog.clone()), (1, 1, Dialog::ConfirmApply));
    // Il disco si stacca mentre si legge la domanda; poi si preme Invio.
    TOLTO.store(true, Ordering::Relaxed);
    CAMBI.fetch_add(1, Ordering::Relaxed);
    d.key(Key::Enter, Mods::NONE);
    d.frame(&mut buf, 1280);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert_eq!((m.disks.len(), m.pending(), m.dialog.clone()), (2, 0, Dialog::None), "niente da applicare a chi ha preso il posto");
    assert!(m.status.as_ref().is_some_and(|s| s.1 && s.0.contains("cambiati")), "{:?}", m.status);
}
