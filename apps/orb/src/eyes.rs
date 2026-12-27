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

/// Where the microphone is, both across and down, and its radius.
pub const BADGE: f32 = CENTER + 23.5;
pub const BADGE_RADIUS: f32 = 11.0;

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
    pub muted: bool,
    /// How loud the person is talking, from 0 to 1.
    pub level: f32,
    /// From 0, invisible, to 1.
    pub presence: f32,
    /// Since the indicator appeared.
    pub time: Duration,
}

fn color(face: Face) -> [u8; 3] {
    match face {
        Face::Hidden | Face::Idle => [104, 136, 180],
        Face::Listening => [64, 156, 255],
        Face::Thinking => [235, 240, 248],
        Face::Speaking => [72, 226, 232],
        Face::Confirming => [255, 176, 32],
        Face::Muted => [134, 142, 155],
    }
}

/// Between blinks, in seconds.
const BLINK: f64 = 4.2;
/// The middle of a blink, and half of how long it takes.
const BLINK_AT: f64 = 4.05;
const HALF_BLINK: f64 = 0.12;

/// How long until the drawing changes by itself. Nothing means never.
pub fn next_movement(pose: &Pose) -> Option<Duration> {
    match pose.face {
        _ if pose.failed => Some(Duration::ZERO),
        Face::Hidden | Face::Confirming | Face::Muted => None,
        // At rest, it only blinks, so that being always there costs nothing.
        Face::Idle => {
            let moment = pose.time.as_secs_f64() % BLINK;
            let left = BLINK_AT - HALF_BLINK - moment;
            Some(Duration::try_from_secs_f64(left).unwrap_or(Duration::ZERO))
        }
        Face::Listening | Face::Thinking | Face::Speaking => Some(Duration::ZERO),
    }
}

/// How open the eyes are, from 0 to 1. They blink now and then.
fn openness(pose: &Pose) -> f32 {
    let blinking = match pose.face {
        Face::Idle | Face::Listening | Face::Speaking => {
            let moment = pose.time.as_secs_f64() % BLINK;
            1.0 - (1.0 - ((moment - BLINK_AT).abs() / HALF_BLINK)).max(0.0) as f32
        }
        _ => 1.0,
    };
    let open: f32 = match pose.face {
        _ if pose.failed => 0.62,
        Face::Muted => 0.0,
        Face::Thinking => 0.46,
        Face::Idle => 0.8,
        _ => 1.0,
    };
    open * blinking
}

/// Slow and soft, between 0 and 1.
fn wave(time: Duration, period: f64) -> f32 {
    let phase = time.as_secs_f64() / period * std::f64::consts::TAU;
    (0.5 - 0.5 * phase.cos()) as f32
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
        Face::Muted | Face::Idle | Face::Hidden => 0.0,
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
    canvas.microphone(pose.muted)?;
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

    /// Tells at a glance whether it is listening. It is part of the circle, and
    /// clicking anywhere on it has the same effect.
    fn microphone(&mut self, muted: bool) -> Option<()> {
        const X: f32 = BADGE;
        const Y: f32 = BADGE;
        const LIGHT: [u8; 3] = [226, 232, 240];
        let (back, front) = if muted {
            ([196, 48, 43], [255, 255, 255])
        } else {
            ([38, 46, 60], LIGHT)
        };
        self.fill(circle(X, Y, BADGE_RADIUS)?, BODY, 1.0);
        self.fill(circle(X, Y, 9.5)?, back, 1.0);

        let mut capsule = PathBuilder::new();
        capsule.move_to(X, Y - 3.4);
        capsule.line_to(X, Y - 0.6);
        self.line(capsule.finish()?, front, 1.0, 3.8);
        let mut holder = PathBuilder::new();
        holder.move_to(X - 3.7, Y - 0.6);
        holder.cubic_to(X - 3.7, Y + 4.2, X + 3.7, Y + 4.2, X + 3.7, Y - 0.6);
        holder.move_to(X, Y + 3.1);
        holder.line_to(X, Y + 5.2);
        self.line(holder.finish()?, front, 1.0, 1.2);
        if muted {
            for (color, width) in [(back, 3.6), (front, 1.4)] {
                let mut slash = PathBuilder::new();
                slash.move_to(X - 4.6, Y - 4.9);
                slash.line_to(X + 4.6, Y + 4.9);
                self.line(slash.finish()?, color, 1.0, width);
            }
        }
        Some(())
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
            muted: face == Face::Muted,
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
            (Face::Idle, false),
        ] {
            assert_eq!(
                draw(&later(face), 1) != draw(&pose(face), 1),
                moves,
                "{face:?}"
            );
        }
    }

    #[test]
    fn at_rest_it_waits_for_the_next_blink() {
        let at = |millis| Pose {
            time: Duration::from_millis(millis),
            ..pose(Face::Idle)
        };
        let left = next_movement(&at(1_000)).unwrap();
        assert!((2_900..2_960).contains(&left.as_millis()), "{left:?}");
        assert_eq!(next_movement(&at(4_000)), Some(Duration::ZERO));
        assert_ne!(draw(&at(4_050), 1), draw(&at(1_000), 1));
        assert_eq!(next_movement(&pose(Face::Muted)), None);
    }

    #[test]
    fn a_muted_microphone_is_easy_to_see() {
        let badge = |face| {
            let pixel = draw(&pose(face), 1).unwrap().pixel(60, 67).unwrap();
            pixel.red()
        };
        assert!(badge(Face::Muted) > 150 && badge(Face::Idle) < 80);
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
