#[path = "common/png.rs"]
mod png;
use haiku_desk::{art, geom::*, icons::*, paint::Painter, text::Fonts};

fn main() {
    let (w, h) = (1200, 700);
    let mut buf = vec![0xFF808080u32; w * h];
    let mut fonts = Fonts::new();
    let mut ic = Icons::new();
    let wp = art::wallpaper(w as i32, h as i32, 18 * 16);
    let mut p = Painter::new(&mut buf, w as i32, h as i32, w, 256, Some(&mut fonts));
    p.image(&wp, Rect::new(0, 0, w as i32, h as i32), 0);
    let apps = [AppIcon::Logo, AppIcon::Files, AppIcon::Photos, AppIcon::Music, AppIcon::Video, AppIcon::Terminal, AppIcon::Settings, AppIcon::Calculator, AppIcon::Editor, AppIcon::Launchpad, AppIcon::Trash, AppIcon::Preview, AppIcon::Browser, AppIcon::Clock, AppIcon::Calendar, AppIcon::Mail, AppIcon::Book, AppIcon::Chess, AppIcon::Documents, AppIcon::Fonts, AppIcon::Tools, AppIcon::Disks, AppIcon::Server, AppIcon::Package, AppIcon::Monitor, AppIcon::Punto, AppIcon::Folder, AppIcon::Doc, AppIcon::Image, AppIcon::Audio, AppIcon::Movie, AppIcon::Code, AppIcon::Archive, AppIcon::Disk];
    for (i, a) in apps.iter().enumerate() {
        let x = 20 + (i as i32 % 12) * 96;
        let y = 20 + (i as i32 / 12) * 100;
        draw_app(&mut p, &mut ic, *a, Rect::new(x, y, 80, 80));
    }
    let syms = [Sym::Back, Sym::Forward, Sym::Grid, Sym::List, Sym::Columns, Sym::Gallery, Sym::Search, Sym::Plus, Sym::Play, Sym::Pause, Sym::Next, Sym::Prev, Sym::Shuffle, Sym::Repeat, Sym::Volume, Sym::Wifi, Sym::Bluetooth, Sym::Battery, Sym::Moon, Sym::Sun, Sym::Control, Sym::Heart, Sym::HeartFull, Sym::Info, Sym::Rotate, Sym::Trash, Sym::Home, Sym::Desktop, Sym::Doc, Sym::Download, Sym::Photo, Sym::Music, Sym::Film, Sym::Clock, Sym::Disk, Sym::Tag, Sym::Folder, Sym::Share, Sym::Split, Sym::Tabs, Sym::Check, Sym::Bell, Sym::Airplane, Sym::Keyboard, Sym::User, Sym::Brush, Sym::Dock, Sym::Window, Sym::Spaces, Sym::Lock, Sym::Power, Sym::Star, Sym::Slideshow, Sym::Crop, Sym::Sliders, Sym::Fullscreen, Sym::Eye];
    p.frost(Rect::new(10, 230, 1180, 150), 16, rgba(0xF6F6F8, 160));
    for (i, s) in syms.iter().enumerate() {
        let x = 24 + (i as i32 % 29) * 40;
        let y = 250 + (i as i32 / 29) * 60;
        draw_sym(&mut p, &mut ic, *s, Rect::new(x, y, 22, 22), rgb(0x1D1D1F));
        draw_sym(&mut p, &mut ic, *s, Rect::new(x, y + 28, 14, 14), rgb(0x0A84FF));
    }
    p.shadow(Rect::new(40, 420, 500, 240), 12, 30, 10, rgba(0, 110));
    p.rrect(Rect::new(40, 420, 500, 240), 12, rgb(0xFFFFFF));
    p.text_b(60, 440, 22, "HaikuOS — Scrivania configurata", rgb(0x1D1D1F));
    p.text(60, 476, 13, "Àà èé ìò ù — «Più è semplice, più è sicuro.» 0123456789", rgb(0x6E6E73));
    p.text(60, 500, 13, "Medio: Finder, Dolphin, Nautilus", rgb(0x1D1D1F));
    let wd = p.text_w(13, "larghezza");
    p.text(60, 524, 13, &format!("larghezza misurata = {wd}"), rgb(0x0A84FF));
    p.text_ex(60, 550, 13, "fn main() { println!(\"ciao\"); }", rgb(0x1D1D1F), haiku_desk::text::Face::Mono, haiku_desk::text::Weight::Regular);
    for (i, s) in art::SCENES.iter().enumerate() {
        let b = art::photo(*s, i as u32, 140, 100, 0);
        p.image(&b, Rect::new(580 + (i as i32 % 4) * 150, 420 + (i as i32 / 4) * 115, 140, 100), 8);
    }
    let out = std::env::args().nth(1).unwrap_or("/tmp/icons.png".into());
    png::write(&out, w, h, &buf);
}
