//! Draws every state side by side, to be judged by eye.
//! `cargo run -p daemon-orb --example sheet -- out.png`

use std::time::Duration;

use daemon_ipc::Face;
use daemon_orb::eyes::{Pose, SIZE, draw};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args().nth(1).ok_or("inform the output file")?;
    let pose = |face, level, failed| Pose {
        face,
        failed,
        muted: face == Face::Muted,
        level,
        presence: 1.0,
        time: Duration::from_millis(1_300),
    };
    let poses = [
        pose(Face::Idle, 0.0, false),
        pose(Face::Listening, 0.0, false),
        pose(Face::Listening, 1.0, false),
        pose(Face::Thinking, 0.0, false),
        pose(Face::Speaking, 0.0, false),
        pose(Face::Confirming, 0.0, false),
        pose(Face::Listening, 0.0, true),
        pose(Face::Muted, 0.0, false),
    ];
    let side = SIZE * 2;
    let mut sheet = Pixmap::new(side * poses.len() as u32, side * 2).ok_or("too large")?;
    sheet.fill(Color::from_rgba8(242, 243, 245, 255));
    let dark = Pixmap::new(sheet.width(), side)
        .map(|mut dark| {
            dark.fill(Color::from_rgba8(38, 42, 52, 255));
            dark
        })
        .ok_or("too large")?;
    let mut put = |image: &Pixmap, x: u32, y: u32| {
        sheet.draw_pixmap(
            x as i32,
            y as i32,
            image.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    };
    put(&dark, 0, side);
    for (index, pose) in poses.iter().enumerate() {
        let image = draw(pose, 2).ok_or("too large")?;
        put(&image, side * index as u32, 0);
        put(&image, side * index as u32, side);
    }
    std::fs::write(out, sheet.encode_png()?)?;
    Ok(())
}
