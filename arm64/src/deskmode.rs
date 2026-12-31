//! La scrivania di HaikuOS su ARM64 (feature `desk`): lo stesso `haiku-desk` dell'x86-64,
//! disegnato sullo schermo del firmware o ramfb e comandato dal tablet virtio-input (tocco = puntatore
//! col pulsante sinistro) o da mouse, tastiere e schermi a tocco USB (`usbin.rs`). Non ci sono ancora
//! rete, disco o orologio vero: l'ora parte da una data fissa e avanza col timer. Provata in QEMU ARM64,
//! dove è lenta; su una macchina vera non è mai stata provata.
use crate::multitouch::Contact;
use crate::{fb, snd, timer, usbin, vinput};
use haiku_desk::input::Event;
use haiku_desk::{Desk, Time};

fn clock(secs: u64) -> Time {
    // 14/12/2026 09:00:00 più i secondi trascorsi (solo ore, minuti e secondi: il giorno non cambia).
    let t = 9 * 3600 + secs;
    Time { year: 2026, month: 12, day: 14 + (t / 86_400) as u32, hour: ((t / 3600) % 24) as u32, min: ((t / 60) % 60) as u32, sec: (t % 60) as u32 }
}

pub fn run(mut tablet: Option<vinput::VInput>) -> ! {
    let (w, h) = fb::size();
    haiku_desk::sysinfo::set(crate::sysinfo);
    haiku_desk::suono::set_apri(snd::open);
    haiku_desk::porte::set(&snd::PORTS);
    let mut usb = usbin::Usb::new();
    let (hosts, n) = usb.count();
    if hosts > 0 {
        kprintln!(&alloc::format!("[ok] USB: {hosts} controller xHCI, {n} dispositivi per la scrivania"));
    }
    if tablet.is_none() && n == 0 {
        kprintln!("[info] niente per comandare la scrivania: mouse e tastiera USB si possono collegare adesso");
    }
    let mut d = Desk::new(w as i32, h as i32, 256);
    d.set_time(clock(0));
    // Musica con un brano vero (`test-audio.sh`): 12 secondi di nota a 1 kHz, AAC a 44,1 kHz.
    #[cfg(feature = "audio-test")]
    let mut prova = {
        let b = include_bytes!("../../prisma/tests/data/nota.m4a");
        let f = d.fs.add(d.fs.downloads, "Collaudo.m4a", haiku_desk::fs::Kind::Office(b.to_vec()), b.len() as u64, 0);
        d.open_file(f);
        true
    };
    // Si dipinge in RAM: sullo schermo si vedrebbero i disegni a metà.
    let mut px = alloc::vec![0u32; w * h];
    let freq = timer::freq().max(1);
    let t0 = timer::count();
    let mut next = 0u32;
    let mut last_sec = u64::MAX;
    let mut moved = true;
    // Voce del lettore di schermo e suono delle app: l'uscita c'è solo finché serve.
    let mut voce: Option<snd::Out> = None;
    loop {
        crate::cpumk::organize();
        snd::poll();
        snd::volume(d.volume_uscita());
        if d.voce_attiva() {
            voce = voce.or_else(snd::Out::new);
            if let Some(c) = voce.as_mut() {
                c.pump(d.voce_da_capo(), |b| d.voce_pcm(b));
            }
        } else if voce.as_ref().is_some_and(|c| !c.busy()) {
            voce = None;
        }
        let _ = tablet.as_mut().map(|t| t.poll(&mut |c| {
            moved = true;
            match *c {
                Contact::Down { x, y, .. } => {
                    d.pointer(x, y);
                    d.event(Event::Button { left: true, right: false, middle: false });
                }
                Contact::Move { x, y, .. } => d.pointer(x, y),
                Contact::Up { .. } => d.event(Event::Button { left: false, right: false, middle: false }),
            }
        }));
        usb.poll(&mut |e| {
            moved = true;
            match e {
                usbin::Input::Event(e) => d.event(e),
                usbin::Input::Dito(e) => d.dito(e),
            }
        });
        let ticks = timer::count() - t0;
        let ms = (ticks.saturating_mul(1000) / freq) as u32;
        if ms < next {
            continue;
        }
        next = ms + 16;
        let sec = ticks / freq;
        if sec != last_sec {
            last_sec = sec;
            d.set_time(clock(sec));
        }
        let dirty = d.tick(ms);
        #[cfg(feature = "audio-test")]
        if prova && d.media.pos > 9_000 {
            prova = false;
            kprintln!(&alloc::format!("[ok] Musica: {} a {} ms", d.media.title, d.media.pos));
        }
        if dirty || moved {
            for r in d.frame(&mut px, w) {
                fb::show(&px, (r.x as usize, r.y as usize, r.w as usize, r.h as usize));
            }
            moved = false;
        }
    }
}
