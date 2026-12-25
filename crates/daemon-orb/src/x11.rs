//! A window that the window manager ignores, for X11 and for desktops without
//! the layer shell, where it goes through Xwayland.

use std::{
    os::fd::{AsFd, BorrowedFd},
    time::Duration,
};

use anyhow::{Context, Result};
use daemon_ipc::Corner;
use tiny_skia::Pixmap;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::ConnectionExt as _,
        shape::{self, ConnectionExt as _},
        xproto::{
            ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
            CreateWindowAux, EventMask, Gcontext, ImageFormat, Rectangle, StackMode, VisualClass,
            Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::{
    eyes::SIZE,
    stage::{Click, MARGIN, Stage, circle_strips, copy_pixels, wait_for},
};

const DEPTH: u8 = 32;

pub(crate) struct X11 {
    connection: RustConnection,
    root: Window,
    window: Window,
    context: Gcontext,
    visible: bool,
    current: bool,
    clickable: bool,
}

impl X11 {
    pub fn open() -> Result<Self> {
        let (connection, screen) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[screen];
        let root = screen.root;
        // Transparency needs a visual with an alpha channel.
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == DEPTH)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == VisualClass::TRUE_COLOR)
            .context("sem suporte a transparência")?
            .visual_id;
        let (window, colormap, context) = (
            connection.generate_id()?,
            connection.generate_id()?,
            connection.generate_id()?,
        );
        connection.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
        let settings = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(colormap)
            // Neither focus nor decoration.
            .override_redirect(1)
            .event_mask(EventMask::BUTTON_PRESS | EventMask::EXPOSURE);
        let side = SIZE as u16;
        connection
            .create_window(
                DEPTH,
                window,
                root,
                0,
                0,
                side,
                side,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &settings,
            )?
            .check()?;
        connection.create_gc(context, window, &CreateGCAux::new())?;
        connection.flush()?;
        Ok(Self {
            connection,
            root,
            window,
            context,
            visible: false,
            current: false,
            clickable: false,
        })
    }

    fn position(&self, corner: Corner) -> Result<(i32, i32)> {
        // With several screens, the root covers them all.
        let monitors = self.connection.randr_get_monitors(self.root, true)?.reply();
        let monitor = monitors.ok().and_then(|reply| {
            let primary = reply.monitors.iter().find(|monitor| monitor.primary);
            primary.or(reply.monitors.first()).cloned()
        });
        let (x, y, width, height) = match monitor {
            Some(monitor) => (
                i32::from(monitor.x),
                i32::from(monitor.y),
                i32::from(monitor.width),
                i32::from(monitor.height),
            ),
            None => {
                let root = self.connection.get_geometry(self.root)?.reply()?;
                (0, 0, i32::from(root.width), i32::from(root.height))
            }
        };
        let side = SIZE as i32;
        let (left, top) = (x + MARGIN, y + MARGIN);
        let (right, bottom) = (x + width - side - MARGIN, y + height - side - MARGIN);
        Ok(match corner {
            Corner::TopLeft => (left, top),
            Corner::TopRight => (right, top),
            Corner::BottomLeft => (left, bottom),
            Corner::BottomRight => (right, bottom),
        })
    }
}

impl Stage for X11 {
    fn scale(&self) -> u32 {
        1
    }

    fn show(&mut self, picture: &Pixmap, corner: Corner) -> Result<()> {
        if !self.clickable {
            let strips: Vec<Rectangle> = circle_strips()
                .map(|(x, y, width)| Rectangle {
                    x: x as i16,
                    y: y as i16,
                    width: width as u16,
                    height: 1,
                })
                .collect();
            self.connection.shape_rectangles(
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                self.window,
                0,
                0,
                &strips,
            )?;
            self.clickable = true;
        }
        if !self.visible {
            let (x, y) = self.position(corner)?;
            let place = ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .stack_mode(StackMode::ABOVE);
            self.connection.configure_window(self.window, &place)?;
            self.connection.map_window(self.window)?;
            self.visible = true;
        }
        let mut pixels = vec![0; picture.data().len()];
        copy_pixels(picture, &mut pixels);
        self.connection.put_image(
            ImageFormat::Z_PIXMAP,
            self.window,
            self.context,
            picture.width() as u16,
            picture.height() as u16,
            0,
            0,
            0,
            DEPTH,
            &pixels,
        )?;
        self.connection.flush()?;
        self.current = true;
        Ok(())
    }

    fn is_current(&self) -> bool {
        self.current
    }

    fn hide(&mut self) -> Result<()> {
        self.connection.unmap_window(self.window)?;
        self.connection.flush()?;
        self.visible = false;
        Ok(())
    }

    fn wait(&mut self, wake: BorrowedFd<'_>, timeout: Option<Duration>) -> Result<Option<Click>> {
        let mut clicked = None;
        let mut pending = self.connection.poll_for_event()?;
        if pending.is_none() {
            wait_for([self.connection.stream().as_fd(), wake], timeout)?;
            pending = self.connection.poll_for_event()?;
        }
        while let Some(event) = pending {
            match event {
                Event::ButtonPress(press) if press.detail == 1 => clicked = Some(Click::Main),
                Event::ButtonPress(press) if press.detail == 3 => clicked = Some(Click::Other),
                Event::Expose(_) => self.current = false,
                _ => {}
            }
            pending = self.connection.poll_for_event()?;
        }
        // Finds out that the screen is gone, instead of drawing for nobody.
        self.connection.sync().context("a tela não responde")?;
        Ok(clicked)
    }
}
