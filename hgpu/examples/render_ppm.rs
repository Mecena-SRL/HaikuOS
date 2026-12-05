//! Esempio host: cargo run --release --example render_ppm > triangle.ppm

use std::io::{self, BufWriter, Write};

use haiku_gpu::render::{CpuPass, Texture, Vertex};

const WIDTH: u16 = 192;
const HEIGHT: u16 = 144;
const UV_MAX: u16 = u16::MAX;

fn vertex(x: i16, y: i16, z: u16, u: u16, v: u16) -> Vertex {
    Vertex { x, y, z, u, v }
}

fn main() -> io::Result<()> {
    let n = usize::from(WIDTH) * usize::from(HEIGHT);
    let mut color = vec![0; n];
    let mut depth = vec![0; n];
    let mut pass = CpuPass::new(WIDTH, HEIGHT, &mut color, &mut depth).expect("superficie");
    pass.clear(0xff28_1812);
    let foreground = [0xff4a_c7fd, 0xff10_436f, 0xff10_436f, 0xff4a_c7fd];
    let background = [0xffe6_956e, 0xff9f_5e4b, 0xff9f_5e4b, 0xffe6_956e];
    let near = Texture::new(2, 2, &foreground).expect("texture in primo piano");
    let far = Texture::new(2, 2, &background).expect("texture di sfondo");

    pass.draw_triangle(
        [
            vertex(31, 119, 1024, 0, UV_MAX),
            vertex(78, 20, 1024, 0, 0),
            vertex(154, 98, 1024, UV_MAX, UV_MAX),
        ],
        &near,
    );
    // Inviato dopo, ma rimane dietro al primo triangolo dove si sovrappongono.
    pass.draw_triangle(
        [
            vertex(50, 42, 4096, 0, 0),
            vertex(170, 47, 4096, UV_MAX, 0),
            vertex(131, 130, 4096, UV_MAX, UV_MAX),
        ],
        &far,
    );

    let mut out = BufWriter::new(io::stdout().lock());
    write!(out, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
    for pixel in color {
        out.write_all(&pixel.to_le_bytes()[..3])?;
    }
    out.flush()
}
