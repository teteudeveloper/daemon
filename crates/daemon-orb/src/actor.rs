//! Turns what the service reports into movement.

use std::{
    io::{Read, Write},
    os::{fd::AsFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use daemon_ipc::{ControlCommand, Face, Status};

use crate::{
    eyes::{Pose, draw, next_movement},
    stage::{self, Click},
};

/// Smooth enough for something this small.
const FRAME: Duration = Duration::from_millis(33);
const FADE: Duration = Duration::from_millis(180);
const FAILURE: Duration = Duration::from_millis(1_600);
/// Between attempts to reach the service.
const RETRY: Duration = Duration::from_secs(2);

/// Shows the indicator for as long as there is a screen.
pub fn run() -> Result<()> {
    let socket = daemon_ipc::socket().context("a sessão não tem XDG_RUNTIME_DIR")?;
    let mut stage = stage::open()?;
    let status = Arc::new(Mutex::new(Status::default()));
    let (mut woken, waker) = UnixStream::pair()?;
    woken.set_nonblocking(true)?;
    waker.set_nonblocking(true)?;
    follow(socket.clone(), Arc::clone(&status), waker)?;

    let mut actor = Actor::new(Instant::now());
    let mut drawn = None;
    loop {
        let latest = *status.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let pose = actor.pose(latest, now);
        let look = pose.map(|pose| {
            let level = (pose.level * 50.0).round();
            (pose.face, pose.failed, pose.muted, pose.presence, level)
        });
        // What does not move is drawn once, and hidden it costs nothing.
        let still =
            look == drawn && (look.is_none() || !actor.is_changing(now) && stage.is_current());
        let rest = match &pose {
            Some(pose) if still => next_movement(pose),
            None => None,
            _ => Some(Duration::ZERO),
        };
        let still = rest != Some(Duration::ZERO);
        if !still {
            match &pose {
                Some(pose) => {
                    let picture = draw(pose, stage.scale()).context("a figura é grande demais")?;
                    stage.show(&picture, latest.corner)?;
                }
                None => stage.hide()?,
            }
        }
        drawn = look;

        // The screen answers every drawing, which must not lead to another one
        // before its time.
        let next = now + FRAME;
        loop {
            let left = next.saturating_duration_since(Instant::now());
            let limit = if still { rest } else { Some(left) };
            match stage.wait(woken.as_fd(), limit)? {
                Some(Click::Main) => ask(socket.clone(), ControlCommand::Toggle),
                Some(Click::Other) => ask(socket.clone(), ControlCommand::Quit),
                None => {}
            }
            let _ = woken.read(&mut [0; 64]);
            if still || Instant::now() >= next {
                break;
            }
        }
    }
}

/// The service takes a moment to answer, and the drawing cannot stop.
fn ask(socket: PathBuf, command: ControlCommand) {
    thread::spawn(move || {
        if let Err(error) = daemon_ipc::send(&socket, command) {
            eprintln!("o serviço não atendeu ao clique: {error}");
        }
    });
}

/// Keeps the status up to date from a thread of its own.
fn follow(socket: PathBuf, status: Arc<Mutex<Status>>, mut waker: UnixStream) -> Result<()> {
    let mut update = move |new: Status| {
        *status.lock().unwrap_or_else(PoisonError::into_inner) = new;
        // When it is full, there is already a warning waiting.
        let _ = waker.write(&[1]);
    };
    thread::Builder::new()
        .name("status".to_owned())
        .spawn(move || {
            loop {
                follow_once(&socket, &mut update);
                update(Status::default());
                thread::sleep(RETRY);
            }
        })?;
    Ok(())
}

fn follow_once(socket: &Path, update: &mut impl FnMut(Status)) {
    if let Ok(statuses) = daemon_ipc::watch(socket) {
        statuses.for_each(update);
    }
}

/// Remembers what is needed to move from one state to the next.
struct Actor {
    /// The last one that was visible, which is also what fades away.
    face: Face,
    presence: f32,
    level: f32,
    errors: Option<u32>,
    failed_until: Option<Instant>,
    appeared: Instant,
    last: Instant,
}

impl Actor {
    fn new(now: Instant) -> Self {
        Self {
            face: Face::Hidden,
            presence: 0.0,
            level: 0.0,
            errors: None,
            failed_until: None,
            appeared: now,
            last: now,
        }
    }

    /// What to draw now, or nothing.
    fn pose(&mut self, status: Status, now: Instant) -> Option<Pose> {
        // Failures from before it started, or of another run, are old news.
        if self.errors.is_some_and(|errors| status.errors > errors) {
            self.failed_until = Some(now + FAILURE);
        }
        self.errors = Some(status.errors);
        let failed = self.failed_until.is_some_and(|until| now < until);
        let visible = status.face != Face::Hidden || failed;
        if status.face != Face::Hidden {
            self.face = status.face;
        }

        let step = (now - self.last).as_secs_f32();
        self.last = now;
        if self.presence == 0.0 && visible {
            self.appeared = now;
        }
        let fade = step.max(0.001) / FADE.as_secs_f32();
        self.presence = if visible {
            (self.presence + fade).min(1.0)
        } else {
            (self.presence - fade).max(0.0)
        };
        // Quick to open and slow to close, like a gauge.
        let target = match status.face {
            Face::Listening => status.level.clamp(0.0, 1.0),
            _ => 0.0,
        };
        let speed = if target > self.level { 14.0 } else { 5.0 };
        self.level += (target - self.level) * (step * speed).min(1.0);

        (self.presence > 0.0).then_some(Pose {
            face: self.face,
            failed,
            muted: status.muted,
            level: self.level,
            presence: self.presence,
            time: now - self.appeared,
        })
    }

    fn is_changing(&self, now: Instant) -> bool {
        let fading = self.presence > 0.0 && self.presence < 1.0;
        fading || self.failed_until.is_some_and(|until| now < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(face: Face, errors: u32) -> Status {
        Status {
            face,
            errors,
            ..Status::default()
        }
    }

    /// Advances frame by frame and returns the last pose.
    fn play(
        actor: &mut Actor,
        status: Status,
        now: &mut Instant,
        lasting: Duration,
    ) -> Option<Pose> {
        let end = *now + lasting;
        let mut pose = None;
        while *now < end {
            *now += FRAME;
            pose = actor.pose(status, *now);
        }
        pose
    }

    #[test]
    fn it_fades_in_and_out() {
        let mut now = Instant::now();
        let mut actor = Actor::new(now);
        let second = Duration::from_secs(1);
        assert_eq!(
            play(&mut actor, status(Face::Hidden, 0), &mut now, second),
            None
        );
        let first = play(&mut actor, status(Face::Listening, 0), &mut now, FRAME).unwrap();
        assert!(first.presence < 0.5);
        let settled = play(&mut actor, status(Face::Listening, 0), &mut now, second).unwrap();
        assert_eq!((settled.presence, settled.face), (1.0, Face::Listening));
        // It leaves with the same face it had.
        let leaving = play(&mut actor, status(Face::Hidden, 0), &mut now, FRAME).unwrap();
        assert_eq!(leaving.face, Face::Listening);
        assert_eq!(
            play(&mut actor, status(Face::Hidden, 0), &mut now, second),
            None
        );
    }

    #[test]
    fn failures_are_brief_and_never_old() {
        let mut now = Instant::now();
        let mut actor = Actor::new(now);
        let second = Duration::from_secs(1);
        assert_eq!(
            play(&mut actor, status(Face::Hidden, 7), &mut now, second),
            None
        );
        let failed = play(&mut actor, status(Face::Hidden, 8), &mut now, second).unwrap();
        assert!(failed.failed);
        assert_eq!(
            play(&mut actor, status(Face::Hidden, 8), &mut now, second * 2),
            None
        );
        // The service started again and counts from zero.
        assert_eq!(
            play(&mut actor, status(Face::Hidden, 0), &mut now, second),
            None
        );
    }
}
