//! The drawing: a penguin's eyes in a dark circle.

use std::time::Duration;

use daemon_ipc::Face;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, Paint, Path, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

/// Side of the square, before the scale of the screen.
pub const SIZE: u32 = 88;
/// Radius of the circle, within the square. What is left is for the glow.
pub const RADIUS: f32 = 34.0;

const CENTER: f32 = SIZE as f32 / 2.0;
const BODY: [u8; 3] = [13, 17, 25];
const PUPIL: [u8; 3] = [9, 12, 19];
const FAILURE: [u8; 3] = [255, 69, 58];

/// One moment of the animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub face: Face,
    /// Something just failed.
    pub failed: bool,
    /// How loud the person is talking, from 0 to 1.
    pub level: f32,
    /// From 0, invisible, to 1.
    pub presence: f32,
    /// Since the indicator appeared.
    pub time: Duration,
}

fn color(face: Face) -> [u8; 3] {
    match face {
        Face::Idle | Face::Listening => [64, 156, 255],
        Face::Thinking => [235, 240, 248],
        Face::Speaking => [72, 226, 232],
        Face::Confirming => [255, 176, 32],
        Face::Muted => [134, 142, 155],
    }
}

/// How open the eyes are, from 0 to 1. They blink now and then.
fn openness(pose: &Pose) -> f32 {
    let seconds = pose.time.as_secs_f32();
    let blinking = match pose.face {
        Face::Listening | Face::Speaking => {
            let moment = seconds % 4.2;
            1.0 - (1.0 - ((moment - 4.05).abs() / 0.12)).max(0.0)
        }
        _ => 1.0,
    };
    let open: f32 = match pose.face {
        _ if pose.failed => 0.62,
        Face::Muted => 0.0,
        Face::Thinking => 0.46,
        _ => 1.0,
    };
    open * blinking
}

/// Slow and soft, between 0 and 1.
fn wave(time: Duration, period: f32) -> f32 {
    let phase = time.as_secs_f32() / period * std::f32::consts::TAU;
    0.5 - 0.5 * phase.cos()
}

/// Draws a moment, `scale` times larger. The background is transparent.
pub fn draw(pose: &Pose, scale: u32) -> Option<Pixmap> {
    let mut canvas = Canvas {
        pixmap: Pixmap::new(SIZE * scale, SIZE * scale)?,
        transform: Transform::from_scale(scale as f32, scale as f32),
        opacity: pose.presence.clamp(0.0, 1.0),
    };
    let tint = if pose.failed {
        FAILURE
    } else {
        color(pose.face)
    };
    // Only what asks for attention glows; confirming stays still.
    let strength = match pose.face {
        _ if pose.failed => 0.55,
        Face::Thinking => 0.12 + 0.30 * wave(pose.time, 2.6),
        Face::Listening => 0.22 + 0.45 * pose.level,
        Face::Speaking => 0.24 + 0.16 * wave(pose.time, 1.3),
        Face::Confirming => 0.5,
        Face::Muted | Face::Idle => 0.0,
    };
    canvas.glow(tint, strength);
    canvas.fill(circle(CENTER, CENTER, RADIUS)?, BODY, 1.0);
    canvas.line(circle(CENTER, CENTER, RADIUS - 0.75)?, tint, 0.30, 1.5);

    let bob = match pose.face {
        Face::Speaking if !pose.failed => 1.6 * (wave(pose.time, 1.3) - 0.5),
        _ => 0.0,
    };
    let pulse = match pose.face {
        Face::Thinking if !pose.failed => 0.62 + 0.38 * wave(pose.time, 2.6),
        _ => 1.0,
    };
    let open = openness(pose);
    for side in [-1.0, 1.0] {
        canvas.eye(side, CENTER + bob, open, tint, pulse, pose)?;
    }
    Some(canvas.pixmap)
}

struct Canvas {
    pixmap: Pixmap,
    transform: Transform,
    opacity: f32,
}

impl Canvas {
    fn paint(&self, [red, green, blue]: [u8; 3], alpha: f32) -> Paint<'static> {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let alpha = (alpha * self.opacity).clamp(0.0, 1.0);
        paint.set_color_rgba8(red, green, blue, (alpha * 255.0) as u8);
        paint
    }

    fn fill(&mut self, path: Path, color: [u8; 3], alpha: f32) {
        let paint = self.paint(color, alpha);
        self.pixmap
            .fill_path(&path, &paint, FillRule::Winding, self.transform, None);
    }

    fn line(&mut self, path: Path, color: [u8; 3], alpha: f32, width: f32) {
        let paint = self.paint(color, alpha);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(&path, &paint, &stroke, self.transform, None);
    }

    fn glow(&mut self, [red, green, blue]: [u8; 3], strength: f32) {
        let alpha = (strength * self.opacity).clamp(0.0, 1.0);
        let shade = |alpha: f32| Color::from_rgba8(red, green, blue, (alpha * 255.0) as u8);
        let center = Point::from_xy(CENTER, CENTER);
        let gradient = RadialGradient::new(
            center,
            0.0,
            center,
            CENTER,
            vec![
                GradientStop::new(RADIUS / CENTER - 0.06, shade(alpha)),
                GradientStop::new(1.0, shade(0.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let (Some(shader), Some(path)) = (gradient, circle(CENTER, CENTER, CENTER)) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, self.transform, None);
        }
    }

    /// `side` is -1 for the left one and 1 for the right one.
    fn eye(
        &mut self,
        side: f32,
        y: f32,
        open: f32,
        tint: [u8; 3],
        alpha: f32,
        pose: &Pose,
    ) -> Option<()> {
        const WIDTH: f32 = 8.6;
        const HEIGHT: f32 = 11.4;
        let x = CENTER + side * 12.2;
        if open < 0.12 {
            // Closed, as someone who sleeps.
            let mut lid = PathBuilder::new();
            lid.move_to(x - WIDTH * 0.82, y);
            lid.quad_to(x, y + 6.2, x + WIDTH * 0.82, y);
            self.line(lid.finish()?, tint, alpha, 3.0);
            return Some(());
        }
        let eye = oval(x, y, WIDTH, HEIGHT)?;
        self.fill(eye, tint, alpha);
        // Close to each other, so that it looks at whoever is in front.
        let grow = 1.0 + 0.16 * pose.level;
        let (px, py) = (x - side * 1.7, y + 1.0);
        self.fill(oval(px, py, 4.7 * grow, 6.2 * grow)?, PUPIL, alpha.max(0.9));
        self.fill(
            circle(px + 1.7, py - 2.6, 1.7)?,
            [255, 255, 255],
            0.95 * alpha,
        );

        // The lid comes from above, in the color of the body and slightly tilted.
        let hidden = (1.0 - open) * HEIGHT * 2.0;
        if hidden > 0.5 {
            let edge = y - HEIGHT + hidden;
            let tilt = if pose.failed { 3.0 } else { 1.0 };
            let (left, right) = (edge - side * tilt, edge + side * tilt);
            let mut lid = PathBuilder::new();
            lid.move_to(x - WIDTH - 1.0, y - HEIGHT - 2.0);
            lid.line_to(x + WIDTH + 1.0, y - HEIGHT - 2.0);
            lid.line_to(x + WIDTH + 1.0, right.max(y - HEIGHT - 2.0));
            lid.line_to(x - WIDTH - 1.0, left.max(y - HEIGHT - 2.0));
            lid.close();
            self.fill(lid.finish()?, BODY, 1.0);
        }
        Some(())
    }
}

fn circle(x: f32, y: f32, radius: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, radius)
}

fn oval(x: f32, y: f32, width: f32, height: f32) -> Option<Path> {
    PathBuilder::from_oval(Rect::from_ltrb(
        x - width,
        y - height,
        x + width,
        y + height,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(face: Face) -> Pose {
        Pose {
            face,
            failed: false,
            level: 0.0,
            presence: 1.0,
            time: Duration::from_secs(1),
        }
    }

    /// The color of the eyes, at the outer side of the left one.
    fn eye_color(pose: &Pose) -> [u8; 3] {
        let pixmap = draw(pose, 1).unwrap();
        let color = pixmap.pixel(26, 46).unwrap().demultiply();
        [color.red(), color.green(), color.blue()]
    }

    #[test]
    fn each_state_has_its_color() {
        for face in [Face::Listening, Face::Speaking, Face::Confirming] {
            let (seen, expected) = (eye_color(&pose(face)), color(face));
            for (a, b) in seen.iter().zip(expected) {
                assert!(a.abs_diff(b) < 6, "{face:?}: {seen:?}");
            }
        }
        let failed = Pose {
            failed: true,
            ..pose(Face::Listening)
        };
        assert!(eye_color(&failed)[0] > 240);
    }

    #[test]
    fn it_reacts_to_the_voice_and_only_moves_when_it_should() {
        let loud = Pose {
            level: 1.0,
            ..pose(Face::Listening)
        };
        assert_ne!(draw(&loud, 1), draw(&pose(Face::Listening), 1));
        let later = |face| Pose {
            time: Duration::from_millis(1_650),
            ..pose(face)
        };
        for (face, moves) in [
            (Face::Thinking, true),
            (Face::Speaking, true),
            (Face::Confirming, false),
            (Face::Muted, false),
        ] {
            assert_eq!(
                draw(&later(face), 1) != draw(&pose(face), 1),
                moves,
                "{face:?}"
            );
        }
    }

    #[test]
    fn outside_the_circle_is_transparent() {
        let pixmap = draw(&pose(Face::Confirming), 2).unwrap();
        assert_eq!(pixmap.pixel(0, 0).unwrap().alpha(), 0);
        let hidden = Pose {
            presence: 0.0,
            ..pose(Face::Speaking)
        };
        assert!(
            draw(&hidden, 1)
                .unwrap()
                .data()
                .iter()
                .all(|byte| *byte == 0)
        );
    }
}
