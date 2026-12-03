// Compositore: risultato uguale al pittore di riferimento, occlusione, danno, fusione delle copie.
use haiku_gui::compose::{compose, corner_inset, run, scene, Layer, Op, Ops, Surface, BPP};
use haiku_gui::layout::Rect;

const W: i32 = 64;
const H: i32 = 40;
const SHADE_RGB: [u8; 4] = [0x10, 0x21, 0x39, 0xFF];

/// VRAM: schermo, sfondo, riga d'ombra, poi le superfici delle finestre.
struct Scene {
    vram: Vec<u8>,
    screen: Surface,
    bg: Surface,
    shade: usize,
    next: usize,
}

impl Scene {
    fn new() -> Scene {
        let screen = Surface { base: 0, w: W, h: H };
        let bg = Surface { base: screen.size(), w: W, h: H };
        let shade = bg.base + bg.size();
        let next = shade + W as usize * BPP;
        let mut s = Scene { vram: vec![0; next], screen, bg, shade, next };
        // Sfondo a gradiente, riga d'ombra di colore pieno.
        for y in 0..H {
            for x in 0..W {
                s.put(bg, x, y, [x as u8 * 3, y as u8 * 5, 100, 255]);
            }
        }
        for x in 0..W as usize {
            s.vram[shade + x * BPP..shade + x * BPP + BPP].copy_from_slice(&SHADE_RGB);
        }
        s
    }

    fn surface(&mut self, w: i32, h: i32, seed: u8) -> Surface {
        let surf = Surface { base: self.next, w, h };
        self.next += surf.size();
        self.vram.resize(self.next, 0);
        for y in 0..h {
            for x in 0..w {
                self.put(surf, x, y, [seed, seed.wrapping_add(x as u8), seed ^ y as u8, 255]);
            }
        }
        surf
    }

    fn put(&mut self, s: Surface, x: i32, y: i32, px: [u8; 4]) {
        let o = s.base + y as usize * s.pitch() + x as usize * BPP;
        self.vram[o..o + BPP].copy_from_slice(&px);
    }

    fn get(&self, s: Surface, x: i32, y: i32) -> [u8; 4] {
        let o = s.base + y as usize * s.pitch() + x as usize * BPP;
        self.vram[o..o + BPP].try_into().unwrap()
    }

    /// Pittore di riferimento: pixel per pixel, dal fondo alla cima, senza occlusione.
    fn reference(&self, layers: &[Layer]) -> Vec<[u8; 4]> {
        let blend = |s: u8, d: u8, a: u8| ((s as u32 * a as u32 + d as u32 * (255 - a as u32) + 127) / 255) as u8;
        let mut out: Vec<[u8; 4]> = (0..W * H).map(|i| self.get(self.bg, i % W, i / W)).collect();
        for l in layers {
            let (d, sa) = l.shadow;
            for y in 0..H {
                for x in 0..W {
                    let p = &mut out[(y * W + x) as usize];
                    let (sx, sy) = (x - l.x - d, y - l.y - d);
                    if sa > 0 && d > 0 && sx >= 0 && sy >= 0 && sx < l.surf.w && sy < l.surf.h && inside(l, sx, sy) {
                        for c in 0..4 {
                            p[c] = blend(SHADE_RGB[c], p[c], sa);
                        }
                    }
                }
            }
            for y in 0..H {
                for x in 0..W {
                    let (lx, ly) = (x - l.x, y - l.y);
                    if lx >= 0 && ly >= 0 && lx < l.surf.w && ly < l.surf.h && inside(l, lx, ly) {
                        let s = self.get(l.surf, lx, ly);
                        let p = &mut out[(y * W + x) as usize];
                        for c in 0..4 {
                            p[c] = blend(s[c], p[c], l.alpha);
                        }
                    }
                }
            }
        }
        out
    }

    fn screen_px(&self) -> Vec<[u8; 4]> {
        (0..W * H).map(|i| self.get(self.screen, i % W, i / W)).collect()
    }
}

/// Pixel (x, y) della superficie dentro gli angoli arrotondati.
fn inside(l: &Layer, x: i32, y: i32) -> bool {
    let k = corner_inset(y, l.surf.h, l.radius);
    x >= k && x < l.surf.w - k
}

fn full() -> Rect {
    Rect::new(0, 0, W, H)
}

#[test]
fn matches_reference_with_shadows_overlap_and_fade() {
    let mut s = Scene::new();
    let a = s.surface(30, 20, 40);
    let b = s.surface(24, 16, 200);
    let c = s.surface(20, 10, 90);
    let layers = [
        Layer { surf: a, x: 4, y: 6, alpha: 255, shadow: (2, 96), radius: 0 },
        Layer { surf: b, x: 20, y: 12, alpha: 255, shadow: (2, 96), radius: 0 },
        // In dissolvenza (apertura) e in parte fuori dallo schermo.
        Layer { surf: c, x: 50, y: 34, alpha: 128, shadow: (0, 0), radius: 0 },
    ];
    let mut ops = Ops::<2048>::new();
    compose(s.screen, s.bg, s.shade, &layers, full(), &mut ops).unwrap();
    assert!(run(ops.as_slice(), &mut s.vram));
    assert_eq!(s.screen_px(), s.reference(&layers));
    assert!(ops.stats.blend_bytes > 0 && ops.stats.copy_bytes > 0);
}

#[test]
fn hidden_window_emits_nothing() {
    let mut s = Scene::new();
    let small = s.surface(10, 10, 1);
    let big = s.surface(30, 30, 2);
    let layers = [
        Layer { surf: small, x: 10, y: 10, alpha: 255, shadow: (0, 0), radius: 0 },
        Layer { surf: big, x: 5, y: 5, alpha: 255, shadow: (0, 0), radius: 0 },
    ];
    let mut ops = Ops::<2048>::new();
    compose(s.screen, s.bg, s.shade, &layers, full(), &mut ops).unwrap();
    let small_range = small.base..small.base + small.size();
    assert!(ops.as_slice().iter().all(|op| !matches!(op, Op::Copy { src, .. } if small_range.contains(src))), "la finestra coperta non si copia");
    // Ogni pixel dello schermo è scritto una volta sola.
    assert_eq!(ops.stats.copy_bytes, (W * H) as usize * BPP);
    run(ops.as_slice(), &mut s.vram);
    assert_eq!(s.screen_px(), s.reference(&layers));
}

#[test]
fn background_rows_merge_into_one_copy() {
    let s = Scene::new();
    let mut ops = Ops::<16>::new();
    compose(s.screen, s.bg, s.shade, &[], full(), &mut ops).unwrap();
    assert_eq!(ops.as_slice(), &[Op::Copy { src: s.bg.base, dst: 0, len: (W * H) as usize * BPP }]);
}

#[test]
fn damage_limits_work_to_old_and_new_window_position() {
    let mut s = Scene::new();
    let a = s.surface(20, 10, 7);
    let before = [Layer { surf: a, x: 2, y: 2, alpha: 255, shadow: (2, 80), radius: 0 }];
    let mut ops = Ops::<1024>::new();
    compose(s.screen, s.bg, s.shade, &before, full(), &mut ops).unwrap();
    run(ops.as_slice(), &mut s.vram);
    // Trascinamento: la finestra si sposta di (10, 5); si ricompone solo l'unione delle due zone (con ombra).
    let after = [Layer { surf: a, x: 12, y: 7, alpha: 255, shadow: (2, 80), radius: 0 }];
    let damage = Rect::new(2, 2, 10 + 20 + 2, 5 + 10 + 2);
    compose(s.screen, s.bg, s.shade, &after, damage, &mut ops).unwrap();
    let touched = ops.stats.copy_bytes + ops.stats.blend_bytes;
    assert!(touched <= (damage.w * damage.h) as usize * BPP * 2);
    assert!(touched < (W * H) as usize * BPP, "meno dello schermo intero");
    run(ops.as_slice(), &mut s.vram);
    assert_eq!(s.screen_px(), s.reference(&after));
}

#[test]
fn full_list_reports_error() {
    let mut s = Scene::new();
    let a = s.surface(20, 20, 3);
    let layers = [Layer { surf: a, x: 10, y: 10, alpha: 128, shadow: (0, 0), radius: 0 }];
    let mut ops = Ops::<4>::new();
    assert!(compose(s.screen, s.bg, s.shade, &layers, full(), &mut ops).is_err());
}

#[test]
fn run_rejects_out_of_range_and_blends_overlapping_like_gpu() {
    let mut v = vec![0u8, 255, 255, 0, 0];
    assert!(!run(&[Op::Copy { src: 3, dst: 0, len: 4 }], &mut v));
    // Blend sovrapposto: la sorgente è letta prima di scrivere (come sim::gpu).
    let mut v = vec![200u8, 100, 50, 0];
    run(&[Op::Blend { src: 0, dst: 1, len: 3, alpha: 255 }], &mut v);
    assert_eq!(v, [200, 200, 100, 50]);
}

#[test]
fn rounded_corners_show_what_is_below() {
    let mut s = Scene::new();
    let a = s.surface(30, 20, 40);
    let b = s.surface(20, 14, 200);
    let layers = [
        Layer { surf: a, x: 4, y: 4, alpha: 255, shadow: (2, 100), radius: 6 },
        Layer { surf: b, x: 24, y: 14, alpha: 255, shadow: (2, 100), radius: 4 },
    ];
    let mut ops = Ops::<4096>::new();
    compose(s.screen, s.bg, s.shade, &layers, full(), &mut ops).unwrap();
    run(ops.as_slice(), &mut s.vram);
    assert_eq!(s.screen_px(), s.reference(&layers));
    // L'angolo in alto a sinistra di `a` mostra lo sfondo.
    assert_eq!(s.get(s.screen, 4, 4), s.get(s.bg, 4, 4));
}

#[test]
fn corner_inset_is_symmetric_and_zero_in_the_middle() {
    let r = 4;
    let top: Vec<i32> = (0..r).map(|y| corner_inset(y, 20, r)).collect();
    let bottom: Vec<i32> = (16..20).rev().map(|y| corner_inset(y, 20, r)).collect();
    assert_eq!(top, bottom);
    assert!(top.windows(2).all(|w| w[0] >= w[1]) && top[0] > 0);
    assert_eq!(corner_inset(10, 20, r), 0);
    assert_eq!(corner_inset(0, 20, 0), 0);
}

#[test]
fn scene_from_shell_uses_scale_and_skips_stale_surfaces() {
    use haiku_gui::{Icon, Key, Shell};
    static ICONS: [Icon; 2] = [
        Icon { label: "FILE", app: 1, title: "FILE", w: 100, h: 60 },
        Icon { label: "TERM", app: 2, title: "TERMINALE", w: 80, h: 50 },
    ];
    let mut sh = Shell::new(&ICONS, 480, 272);
    sh.prefs.anim = false;
    sh.key(Key::A);
    sh.key(Key::Start);
    sh.key(Key::Right);
    sh.key(Key::A);
    let k = 2;
    let surf = |app: u8| match app {
        1 => Some(Surface { base: 1000, w: 100 * k, h: 60 * k }),
        _ => Some(Surface { base: 9000, w: 10, h: 10 }), // misura vecchia: saltata
    };
    let mut out = [Layer { surf: Surface { base: 0, w: 0, h: 0 }, x: 0, y: 0, alpha: 0, shadow: (0, 0), radius: 0 }; 6];
    assert_eq!(scene(&sh, k, surf, &mut out), 1);
    let f = sh.wm.get(sh.wm.find_app(1).unwrap()).unwrap().frame;
    assert_eq!((out[0].x, out[0].y, out[0].radius, out[0].shadow.0), (f.x * k, f.y * k, 4 * k, 2 * k));
}
