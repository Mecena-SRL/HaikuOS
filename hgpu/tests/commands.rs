use haiku_gpu::commands::{
    Bindings, Command, ErrorKind, LoadOp, PassDesc, Recorder, RecorderFull, RenderPass, SubmitError,
};
use haiku_gpu::render::{CpuPass, Texture, Vertex};

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BACK: u32 = 0xff10_0908;

fn v(x: i16, y: i16) -> Vertex {
    Vertex {
        x,
        y,
        z: 8,
        u: 0,
        v: 0,
    }
}

#[test]
fn late_error_does_not_clear_or_execute_any_part_of_the_pass() {
    let vertices = [v(0, 0), v(4, 0), v(0, 4)];
    let texels = [RED];
    let textures = [Texture::new(1, 1, &texels).unwrap()];
    let resources = Bindings {
        vertices: &vertices,
        textures: &textures,
    };
    let mut color = [99; 16];
    let mut depth = [77; 16];
    let list = [
        Command::BindTexture(0),
        Command::Draw { first: 0, count: 3 },
        Command::Draw { first: 0, count: 4 },
    ];
    let pass = RenderPass::new(PassDesc::clear(BACK), &list);
    assert_eq!(
        CpuPass::new(4, 4, &mut color, &mut depth)
            .unwrap()
            .submit(&pass, resources),
        Err(SubmitError {
            command: 2,
            kind: ErrorKind::InvalidVertexCount
        })
    );
    assert_eq!((color, depth), ([99; 16], [77; 16]));
}

#[test]
fn validates_bindings_counts_and_ranges_before_submission() {
    let vertices = [v(0, 0), v(4, 0), v(0, 4)];
    let texels = [RED, GREEN];
    let textures = [Texture::new(1, 1, &texels).unwrap()];
    let resources = Bindings {
        vertices: &vertices,
        textures: &textures,
    };
    let missing = [Command::Draw { first: 0, count: 3 }];
    let missing_texture = [Command::BindTexture(1)];
    let beyond = [
        Command::BindTexture(0),
        Command::Draw { first: 1, count: 3 },
    ];
    let overflow = [
        Command::BindTexture(0),
        Command::Draw {
            first: u32::MAX,
            count: 3,
        },
    ];
    let no_vertices = [
        Command::BindTexture(0),
        Command::Draw { first: 0, count: 0 },
    ];
    let cases: &[(&[Command], usize, ErrorKind)] = &[
        (&missing, 0, ErrorKind::TextureNotBound),
        (&missing_texture, 0, ErrorKind::TextureOutOfBounds),
        (&beyond, 1, ErrorKind::VertexRangeOutOfBounds),
        (&overflow, 1, ErrorKind::VertexRangeOutOfBounds),
        (&no_vertices, 1, ErrorKind::InvalidVertexCount),
    ];
    for &(list, command, kind) in cases {
        assert_eq!(
            RenderPass::new(PassDesc::LOAD, list)
                .validate(resources)
                .err(),
            Some(SubmitError { command, kind })
        );
    }
    assert_eq!(textures[0].extent(), [1, 1]);
    assert_eq!(textures[0].texels(), &[RED]);
}

#[test]
fn capacity_error_does_not_replace_recorded_commands_or_tails() {
    let untouched = Command::Draw {
        first: 123,
        count: 0,
    };
    let mut storage = [untouched; 3];
    let mut recorder = Recorder::new(PassDesc::LOAD, &mut storage[..2]);
    assert_eq!(recorder.push(Command::BindTexture(0)), Ok(()));
    assert_eq!(recorder.push(Command::Draw { first: 0, count: 3 }), Ok(()));
    assert_eq!(recorder.push(Command::BindTexture(1)), Err(RecorderFull));
    let finished = recorder.finish();
    let vertices = [v(0, 0), v(2, 0), v(0, 2)];
    let texture = [Texture::new(1, 1, &[RED]).unwrap()];
    assert_eq!(
        finished
            .validate(Bindings {
                vertices: &vertices,
                textures: &texture
            })
            .unwrap()
            .draws()
            .count(),
        1
    );
    assert_eq!(storage[2], untouched);
    let mut empty = Recorder::new(PassDesc::LOAD, &mut []);
    assert_eq!(empty.push(Command::BindTexture(0)), Err(RecorderFull));
}

#[test]
fn replay_preserves_order_and_uses_the_bound_texture_for_each_draw() {
    let vertices = [v(0, 0), v(2, 0), v(0, 2), v(2, 0), v(4, 0), v(2, 2)];
    let textures = [
        Texture::new(1, 1, &[RED]).unwrap(),
        Texture::new(1, 1, &[GREEN]).unwrap(),
    ];
    let mut storage = [Command::BindTexture(0); 5];
    let mut recorder = Recorder::new(PassDesc::clear(BACK), &mut storage);
    for command in [
        Command::BindTexture(0),
        Command::Draw { first: 0, count: 3 },
        Command::BindTexture(1),
        // La prima metà ha la stessa profondità del primo draw e non deve coprirlo.
        Command::Draw { first: 0, count: 6 },
    ] {
        recorder.push(command).unwrap();
    }
    let pass = recorder.finish();
    let bindings = Bindings {
        vertices: &vertices,
        textures: &textures,
    };
    let mut color = [99; 17];
    let mut depth = [77; 17];
    CpuPass::new(4, 4, &mut color, &mut depth)
        .unwrap()
        .submit(&pass, bindings)
        .unwrap();
    assert_eq!(
        (color[0], color[2], color[15], color[16]),
        (RED, GREEN, BACK, 99)
    );
    assert_eq!(
        (depth[0], depth[2], depth[15], depth[16]),
        (8, 8, u16::MAX, 77)
    );
}

#[test]
fn load_color_and_depth_are_independent_across_passes() {
    let mut color = [99; 4];
    let mut depth = [77; 4];
    let empty = Bindings {
        vertices: &[],
        textures: &[],
    };
    {
        let mut target = CpuPass::new(2, 2, &mut color, &mut depth).unwrap();
        let change_color = PassDesc {
            color: LoadOp::Clear(BACK),
            depth: LoadOp::Load,
        };
        target
            .submit(&RenderPass::new(change_color, &[]), empty)
            .unwrap();
    }
    assert_eq!((color, depth), ([BACK; 4], [77; 4]));
    {
        let mut target = CpuPass::new(2, 2, &mut color, &mut depth).unwrap();
        let change_depth = PassDesc {
            color: LoadOp::Load,
            depth: LoadOp::Clear(200),
        };
        let pass = RenderPass::new(change_depth, &[]).validate(empty).unwrap();
        target.execute(&pass);
    }
    assert_eq!((color, depth), ([BACK; 4], [200; 4]));
}
