//! Where the eyes appear.

use std::{os::fd::BorrowedFd, time::Duration};

use anyhow::{Context, Result};
use daemon_ipc::Corner;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};
use tiny_skia::Pixmap;

use crate::{
    eyes::{RADIUS, SIZE},
    wayland::Wayland,
    x11::X11,
};

/// Distance from the borders of the screen.
pub(crate) const MARGIN: i32 = 12;

pub(crate) trait Stage {
    /// Pixels for each unit of the drawing.
    fn scale(&self) -> u32;

    /// Shows a drawing. `clickable` is whether the circle receives clicks;
    /// otherwise they go to what is behind it.
    fn show(&mut self, picture: &Pixmap, corner: Corner, clickable: bool) -> Result<()>;

    /// Whether the screen still has the last drawing, as it should look.
    fn is_current(&self) -> bool;

    fn hide(&mut self) -> Result<()>;

    /// Waits for the screen, for `wake` or for the time to pass. Returns whether
    /// the indicator was clicked.
    fn wait(&mut self, wake: BorrowedFd<'_>, timeout: Option<Duration>) -> Result<bool>;
}

/// The layer shell is the best option, but not every desktop offers it: on GNOME
/// and on X11, a plain window without decoration takes its place.
pub(crate) fn open() -> Result<Box<dyn Stage>> {
    match Wayland::open() {
        Ok(stage) => Ok(Box::new(stage)),
        Err(wayland) => match X11::open() {
            Ok(stage) => Ok(Box::new(stage)),
            Err(x11) => Err(x11.context(format!("Wayland: {wayland:#}; X11")))
                .context("nenhuma tela disponível"),
        },
    }
}

/// Returns early when one of them has something to read.
pub(crate) fn wait_for(fds: [BorrowedFd<'_>; 2], timeout: Option<Duration>) -> Result<[bool; 2]> {
    let mut polled = fds.map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN));
    let timeout = timeout.map(Timespec::try_from).transpose()?;
    match poll(&mut polled, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => {}
        Err(error) => return Err(error).context("a espera pela tela falhou"),
    }
    Ok(polled.map(|fd| !fd.revents().is_empty()))
}

/// The circle as horizontal strips of `(x, y, width)`, one unit high.
pub(crate) fn circle_strips() -> impl Iterator<Item = (i32, i32, i32)> {
    let center = SIZE as f32 / 2.0;
    (0..SIZE as i32).filter_map(move |y| {
        let distance = y as f32 + 0.5 - center;
        let half = (RADIUS * RADIUS - distance * distance).sqrt();
        half.is_finite().then(|| {
            let x = (center - half).ceil() as i32;
            (x, y, (2.0 * half) as i32)
        })
    })
}

/// Screens expect blue first.
pub(crate) fn copy_pixels(from: &Pixmap, to: &mut [u8]) {
    let (from, to) = (from.data().as_chunks::<4>().0, to.as_chunks_mut::<4>().0);
    for ([red, green, blue, alpha], pixel) in from.iter().zip(to) {
        *pixel = [*blue, *green, *red, *alpha];
    }
}
