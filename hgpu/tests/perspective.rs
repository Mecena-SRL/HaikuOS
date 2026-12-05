use haiku_gpu::render::{CpuPass, PerspectiveVertex, RenderError, Texture, Vertex, MAX_INV_W};

fn corner(x: i16, y: i16, u: u16, inv_w: u16) -> PerspectiveVertex {
    PerspectiveVertex {
        screen: Vertex {
            x,
            y,
            z: 50,
            u,
            v: 0,
        },
        inv_w,
    }
}

#[test]
fn prospettiva_uv_e_winding() {
    let v = [
        corner(0, 0, 0, 8192),
        corner(4, 0, 65535, 1024),
        corner(0, 4, 0, 8192),
    ];
    let tex = Texture::new(4, 1, &[10, 20, 30, 40]).unwrap();
    let mut gfx = [[0u32; 16]; 3];
    for (i, out) in gfx.iter_mut().enumerate() {
        let mut depth = [0; 16];
        let mut pass = CpuPass::new(4, 4, out, &mut depth).unwrap();
        pass.clear(0);
        match i {
            0 => pass.draw_triangle(v.map(|c| c.screen), &tex),
            1 => pass.draw_triangle_perspective(v, &tex).unwrap(),
            _ => pass
                .draw_triangle_perspective([v[0], v[2], v[1]], &tex)
                .unwrap(),
        }
        assert_eq!(depth[2], 50);
    }
    assert_eq!(gfx[0][2], 30); // .625 × 3 → texel 2
    assert_eq!(gfx[1][2], 20); // (.625 / 8) / (.375 + .625 / 8) → texel 1
    assert_eq!(gfx[1], gfx[2]);
}

#[test]
fn pesi_non_validi_non_scrivono() {
    let mut color = [99; 1];
    let mut depth = [99; 1];
    let tex = Texture::new(1, 1, &[123]).unwrap();
    let v = [
        corner(0, 0, 0, 1),
        corner(4, 0, 0, MAX_INV_W + 1),
        corner(0, 4, 0, 1),
    ];
    let mut p = CpuPass::new(1, 1, &mut color, &mut depth).unwrap();
    assert_eq!(
        p.draw_triangle_perspective(v, &tex),
        Err(RenderError::PerspectiveWeight)
    );
    assert_eq!(color, [99]);
    assert_eq!(depth, [99]);
}

#[test]
fn coordinate_estreme_e_pesi_assai_diversi() {
    let mut color = [0; 1];
    let mut depth = [u16::MAX; 1];
    let tex = Texture::new(1, 1, &[123]).unwrap();
    let v = [
        corner(i16::MIN, i16::MIN, 65535, MAX_INV_W),
        corner(i16::MAX, i16::MIN, 65535, MAX_INV_W - 1),
        corner(0, i16::MAX, 0, 1),
    ];
    let mut p = CpuPass::new(1, 1, &mut color, &mut depth).unwrap();
    p.draw_triangle_perspective(v, &tex).unwrap();
    assert_eq!(color, [123]);
    assert_eq!(depth, [50]);
}

#[test]
fn pass_registrato_convalida_pesi_prima_di_clear_e_disegno() {
    use haiku_gpu::commands::{Bindings, Command, ErrorKind, PassDesc, RenderPass};
    let geom = [
        corner(0, 0, 0, 8192),
        corner(4, 0, 65535, 1024),
        corner(0, 4, 0, 8192),
    ];
    let textures = [Texture::new(4, 1, &[10, 20, 30, 40]).unwrap()];
    let vertices = geom.map(|p| p.screen);
    let bind = Bindings {
        vertices: &vertices,
        textures: &textures,
    };
    let cmds = [
        Command::BindTexture(0),
        Command::DrawPerspective { first: 0, count: 3 },
    ];
    let commands = RenderPass::new(PassDesc::clear(0), &cmds);
    let mut px = [99; 16];
    let mut z = [77; 16];
    {
        let mut pass = CpuPass::new(4, 4, &mut px, &mut z).unwrap();
        assert_eq!(
            pass.submit(&commands, bind).unwrap_err().kind,
            ErrorKind::PerspectiveRangeOutOfBounds
        );
        assert_eq!(
            pass.submit_with_perspective(&commands, bind, &[8192, 0, 8192])
                .unwrap_err()
                .kind,
            ErrorKind::InvalidPerspectiveWeight
        );
    }
    assert_eq!(px, [99; 16]);
    assert_eq!(z, [77; 16]);
    CpuPass::new(4, 4, &mut px, &mut z)
        .unwrap()
        .submit_with_perspective(&commands, bind, &geom.map(|p| p.inv_w))
        .unwrap();
    assert_eq!(px[2], 20);
    assert_eq!(z[2], 50);
}
