use haiku_gpu::render::{CpuPass, RenderError, Texture, Vertex, MAX_SIDE};

const M: u16 = u16::MAX;
const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xffff_0000;

fn v(x: i16, y: i16, z: u16, u: u16, v: u16) -> Vertex {
    Vertex { x, y, z, u, v }
}

#[test]
fn textured_triangle_interpolates_u_and_v_at_pixel_centers() {
    let texels = [RED, GREEN, BLUE, 0xffff_ffff];
    let texture = Texture::new(2, 2, &texels).unwrap();
    let mut color = [99; 65];
    let mut depth = [99; 65];
    let mut pass = CpuPass::new(8, 8, &mut color, &mut depth).unwrap();
    pass.clear(0);
    pass.draw_triangle(
        [v(0, 0, 10, 0, 0), v(8, 0, 10, M, 0), v(0, 8, 10, 0, M)],
        &texture,
    );
    assert_eq!((color[0], color[5], color[5 * 8]), (RED, GREEN, BLUE));
    assert_eq!((color[7 * 8 + 7], depth[7 * 8 + 7]), (0, M));
    assert_eq!((color[64], depth[64]), (99, 99));
}

#[test]
fn near_triangle_wins_even_if_the_far_triangle_is_submitted_last() {
    let red = [RED];
    let green = [GREEN];
    for near_first in [false, true] {
        let mut color = [0; 16];
        let mut depth = [0; 16];
        let mut pass = CpuPass::new(4, 4, &mut color, &mut depth).unwrap();
        pass.clear(0);
        let triangle = |z| [v(0, 0, z, 0, 0), v(4, 0, z, 0, 0), v(0, 4, z, 0, 0)];
        let near = (triangle(100), Texture::new(1, 1, &green).unwrap());
        let far = (triangle(200), Texture::new(1, 1, &red).unwrap());
        let order = if near_first { [near, far] } else { [far, near] };
        for (tri, t) in order {
            pass.draw_triangle(tri, &t);
        }
        assert_eq!((color[0], depth[0]), (GREEN, 100));
        assert_eq!((color[15], depth[15]), (0, M));
    }
}

#[test]
fn shared_edge_has_no_holes_or_double_coverage_and_winding_is_independent() {
    let red = [RED];
    let blue = [BLUE];
    let a = v(0, 0, 1, 0, 0);
    let b = v(4, 0, 1, 0, 0);
    let c = v(0, 4, 1, 0, 0);
    let d = v(4, 4, 1, 0, 0);
    let square = |reverse| {
        let mut color = [0; 16];
        let mut depth = [0; 16];
        let mut pass = CpuPass::new(4, 4, &mut color, &mut depth).unwrap();
        pass.clear(0);
        let one = ([a, b, c], Texture::new(1, 1, &red).unwrap());
        let two = ([c, b, d], Texture::new(1, 1, &blue).unwrap());
        let order = if reverse { [two, one] } else { [one, two] };
        for (mut tri, texture) in order {
            if reverse {
                tri.swap(0, 2);
            }
            pass.draw_triangle(tri, &texture);
        }
        color
    };
    let first = square(false);
    assert_eq!(first, square(true));
    assert!(first.iter().all(|&p| p == RED || p == BLUE));
    assert_eq!((first[0], first[15]), (RED, BLUE));
}

#[test]
fn clips_extreme_vertices_and_ignores_degenerate_triangles() {
    let texels = [GREEN];
    let texture = Texture::new(1, 1, &texels).unwrap();
    let mut color = [0; 4];
    let mut depth = [0; 4];
    let mut pass = CpuPass::new(2, 2, &mut color, &mut depth).unwrap();
    pass.clear(0);
    let a = v(i16::MIN, i16::MIN, 500, M, M);
    let b = v(i16::MAX, i16::MIN, 500, M, M);
    let c = v(0, i16::MAX, 500, M, M);
    pass.draw_triangle([a, b, c], &texture);
    let d = v(0, 0, 0, 0, 0);
    pass.draw_triangle([d, d, d], &texture);
    assert_eq!(color, [GREEN; 4]);
    assert_eq!(depth, [500; 4]);
}

#[test]
fn validates_both_attachments_and_texture() {
    let mut color = [99; 4];
    let mut depth = [99; 3];
    assert!(matches!(
        Texture::new(0, 1, &[]),
        Err(RenderError::InvalidSize)
    ));
    assert!(matches!(
        Texture::new(MAX_SIDE + 1, 1, &[]),
        Err(RenderError::InvalidSize)
    ));
    assert!(matches!(
        Texture::new(2, 2, &[0; 3]),
        Err(RenderError::BufferTooSmall)
    ));
    assert!(matches!(
        CpuPass::new(2, 2, &mut color, &mut depth),
        Err(RenderError::BufferTooSmall)
    ));
    assert_eq!((color, depth), ([99; 4], [99; 3]));
}

#[test]
fn interpolated_depth_changes_which_surface_wins_across_one_triangle() {
    let gradient = [GREEN];
    let flat = [RED];
    let mut color = [0; 16];
    let mut depth = [0; 16];
    let mut pass = CpuPass::new(4, 4, &mut color, &mut depth).unwrap();
    pass.clear(0);
    pass.draw_triangle(
        [v(0, 0, 100, 0, 0), v(4, 0, 500, 0, 0), v(0, 4, 500, 0, 0)],
        &Texture::new(1, 1, &gradient).unwrap(),
    );
    pass.draw_triangle(
        [v(0, 0, 350, 0, 0), v(4, 0, 350, 0, 0), v(0, 4, 350, 0, 0)],
        &Texture::new(1, 1, &flat).unwrap(),
    );
    assert_eq!((color[0], depth[0]), (GREEN, 200));
    assert_eq!((color[5], depth[5]), (RED, 350));
}
