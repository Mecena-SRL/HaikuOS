//! Esempio host: cargo run --release --example render_ppm > triangle.ppm

use std::io::{self, BufWriter, Write};

use haiku_gpu::commands::{Bindings, Command, PassDesc, Recorder};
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
    let foreground = [0xff4a_c7fd, 0xff10_436f, 0xff10_436f, 0xff4a_c7fd];
    let background = [0xffe6_956e, 0xff9f_5e4b, 0xff9f_5e4b, 0xffe6_956e];
    let textures = [
        Texture::new(2, 2, &foreground).expect("texture in primo piano"),
        Texture::new(2, 2, &background).expect("texture di sfondo"),
    ];
    let vertices = [
        vertex(31, 119, 1024, 0, UV_MAX),
        vertex(78, 20, 1024, 0, 0),
        vertex(154, 98, 1024, UV_MAX, UV_MAX),
        vertex(50, 42, 4096, 0, 0),
        vertex(170, 47, 4096, UV_MAX, 0),
        vertex(131, 130, 4096, UV_MAX, UV_MAX),
    ];
    let mut storage = [Command::BindTexture(0); 4];
    let mut encoder = Recorder::new(PassDesc::clear(0xff28_1812), &mut storage);
    for command in [
        Command::BindTexture(0),
        Command::Draw { first: 0, count: 3 },
        Command::BindTexture(1),
        // Inviato dopo, ma rimane dietro al primo triangolo dove si sovrappongono.
        Command::Draw { first: 3, count: 3 },
    ] {
        encoder.push(command).expect("spazio comandi");
    }
    pass.submit(
        &encoder.finish(),
        Bindings {
            vertices: &vertices,
            textures: &textures,
        },
    )
    .expect("pass valido");

    let mut out = BufWriter::new(io::stdout().lock());
    write!(out, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
    for pixel in color {
        out.write_all(&pixel.to_le_bytes()[..3])?;
    }
    out.flush()
}
