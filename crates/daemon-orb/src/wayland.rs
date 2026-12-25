//! A surface above the windows, through the layer shell.

use std::{
    io::ErrorKind,
    os::fd::{AsFd, BorrowedFd},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use daemon_ipc::Corner;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{BTN_LEFT, BTN_RIGHT, PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use tiny_skia::Pixmap;
use wayland_client::{
    Connection, EventQueue, QueueHandle,
    backend::WaylandError,
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};

use crate::{
    eyes::SIZE,
    stage::{Click, MARGIN, Stage, circle_strips, copy_pixels, wait_for},
};

pub(crate) struct Wayland {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
}

struct State {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    pointer: Option<wl_pointer::WlPointer>,
    /// Exists only while something is shown.
    layer: Option<Shown>,
    scale: u32,
    clicked: Option<Click>,
}

struct Shown {
    surface: LayerSurface,
    corner: Corner,
    clickable: bool,
    /// Nothing can be drawn before the first answer of the compositor.
    ready: bool,
    current: bool,
}

impl Wayland {
    pub fn open() -> Result<Self> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
        let handle = queue.handle();
        let shm = Shm::bind(&globals, &handle)?;
        let pool = SlotPool::new((SIZE * SIZE * 4 * 4) as usize, &shm)?;
        let mut state = State {
            registry: RegistryState::new(&globals),
            seats: SeatState::new(&globals, &handle),
            outputs: OutputState::new(&globals, &handle),
            compositor: CompositorState::bind(&globals, &handle)?,
            shell: LayerShell::bind(&globals, &handle)?,
            shm,
            pool,
            pointer: None,
            layer: None,
            scale: 1,
            clicked: None,
        };
        queue.roundtrip(&mut state)?;
        Ok(Self {
            connection,
            queue,
            state,
        })
    }

    fn create(&mut self, corner: Corner) {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let surface = self.state.shell.create_layer_surface(
            &handle,
            surface,
            Layer::Overlay,
            Some("daemon-orb"),
            None,
        );
        surface.set_anchor(match corner {
            Corner::TopLeft => Anchor::TOP | Anchor::LEFT,
            Corner::TopRight => Anchor::TOP | Anchor::RIGHT,
            Corner::BottomLeft => Anchor::BOTTOM | Anchor::LEFT,
            Corner::BottomRight => Anchor::BOTTOM | Anchor::RIGHT,
        });
        surface.set_margin(MARGIN, MARGIN, MARGIN, MARGIN);
        surface.set_size(SIZE, SIZE);
        surface.set_keyboard_interactivity(KeyboardInteractivity::None);
        surface.commit();
        self.state.layer = Some(Shown {
            surface,
            corner,
            clickable: false,
            ready: false,
            current: false,
        });
    }
}

impl Stage for Wayland {
    fn scale(&self) -> u32 {
        self.state.scale
    }

    fn show(&mut self, picture: &Pixmap, corner: Corner) -> Result<()> {
        if self
            .state
            .layer
            .as_ref()
            .is_none_or(|shown| shown.corner != corner)
        {
            self.state.layer = None;
            self.create(corner);
        }
        let state = &mut self.state;
        let Some(shown) = state.layer.as_mut().filter(|shown| shown.ready) else {
            return Ok(());
        };
        if !shown.clickable {
            let region = Region::new(&state.compositor)?;
            for (x, y, width) in circle_strips() {
                region.add(x, y, width, 1);
            }
            let surface = shown.surface.wl_surface();
            surface.set_input_region(Some(region.wl_region()));
            shown.clickable = true;
        }
        let (width, height) = (picture.width() as i32, picture.height() as i32);
        let (buffer, pixels) =
            state
                .pool
                .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)?;
        copy_pixels(picture, pixels);
        let surface = shown.surface.wl_surface();
        surface.set_buffer_scale(width / SIZE as i32);
        surface.damage_buffer(0, 0, width, height);
        buffer.attach_to(surface)?;
        shown.surface.commit();
        shown.current = true;
        Ok(())
    }

    fn is_current(&self) -> bool {
        self.state.layer.as_ref().is_some_and(|shown| shown.current)
    }

    fn hide(&mut self) -> Result<()> {
        self.state.layer = None;
        Ok(())
    }

    fn wait(&mut self, wake: BorrowedFd<'_>, timeout: Option<Duration>) -> Result<Option<Click>> {
        self.queue.dispatch_pending(&mut self.state)?;
        self.connection.flush().context("a tela não responde")?;
        if let Some(guard) = self.queue.prepare_read() {
            let [screen, _] = wait_for([guard.connection_fd().as_fd(), wake], timeout)?;
            if screen {
                match guard.read() {
                    // Part of a message, or one that somebody else read.
                    Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                    result => {
                        result?;
                    }
                }
            }
        }
        self.queue.dispatch_pending(&mut self.state)?;
        if let Some(error) = self.connection.protocol_error() {
            bail!("erro do protocolo: {error}");
        }
        Ok(self.state.clicked.take())
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.scale = u32::try_from(factor).unwrap_or(1).clamp(1, 4);
        if let Some(shown) = &mut self.layer {
            shown.current = false;
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for State {
    /// The screen it was on is gone; the next drawing goes to another.
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.layer = None;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(shown) = &mut self.layer
            && shown.surface == *surface
        {
            shown.ready = true;
            shown.current = false;
        }
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        handle: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            // Without it, there is still the command to listen again.
            self.pointer = self.seats.get_pointer(handle, &seat).ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if let PointerEventKind::Press { button, .. } = event.kind {
                self.clicked = match button {
                    BTN_LEFT => Some(Click::Main),
                    BTN_RIGHT => Some(Click::Other),
                    _ => self.clicked,
                };
            }
        }
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(State);
smithay_client_toolkit::delegate_dispatch2!(State);
