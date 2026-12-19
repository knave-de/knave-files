//! Wayland file drags on the existing winit display. Only the destination
//! performs filesystem operations. A source never removes items on finish.
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    os::{fd::AsFd, unix::net::UnixStream},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_data_device::{self, WlDataDevice as Device},
        wl_data_device_manager::{DndAction, WlDataDeviceManager as Manager},
        wl_data_offer::{self, WlDataOffer as Offer},
        wl_data_source::{self, WlDataSource as Source},
        wl_pointer::{self, WlPointer},
        wl_registry::WlRegistry,
        wl_buffer::WlBuffer,
        wl_compositor::WlCompositor,
        wl_seat::WlSeat,
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
};
use winit::{
    raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
    window::Window,
};
const URI: &str = "text/uri-list";
const LOCAL: &str = "application/x-knave-files-drag";
// A MIME name alone cannot authorize a move. Bind the entire payload to
// a short-lived file in the user's private runtime directory. A sandboxed
// source without this directory can still send standard copy offers.
const PREFIX: &str = "knave-drag-";
fn grant(flags: u8, bytes: &[u8]) -> Option<(tempfile::NamedTempFile, Vec<u8>)> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    let mut file = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(24)
        .tempfile_in(dir)
        .ok()?;
    let mut payload = file.path().file_name()?.as_encoded_bytes().to_vec();
    payload.push(flags);
    payload.extend(bytes);
    file.write_all(&payload).ok()?;
    Some((file, payload))
}

fn validate(payload: &[u8]) -> Option<Vec<u8>> {
    let (name, content) = payload.split_at_checked(PREFIX.len() + 24)?;
    let name = std::str::from_utf8(name).ok()?;
    if !name
        .strip_prefix(PREFIX)?
        .bytes()
        .all(|b| b.is_ascii_alphanumeric())
        || content.first()? > &3
    {
        return None;
    }
    let path = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(name);
    let mut expected = Vec::new();
    File::open(path)
        .ok()?
        .take(payload.len() as u64 + 1)
        .read_to_end(&mut expected)
        .ok()?;
    (expected == payload).then(|| content.to_vec())
}

type Received = (Vec<u8>, bool, [f32; 2]);
pub(crate) struct Drag {
    queue: QueueHandle<State>,
    connection: Connection,
    state: Arc<Mutex<State>>,
    stop: calloop::ping::Ping,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Drag {
    fn drop(&mut self) {
        self.stop.ping();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
struct State {
    manager: Manager,
    device: Device,
    surface: WlSurface,
    serial: Option<u32>,
    offers: HashMap<Offer, Vec<String>>,
    active: Option<(Offer, bool)>,
    point: [f32; 2],
    receive: Vec<(Offer, mpsc::Receiver<Option<Received>>)>,
    source: Option<Source>,
    bytes: Vec<u8>,
    local: Vec<u8>,
    grant: Option<tempfile::NamedTempFile>,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    icon: Option<(WlSurface, WlBuffer)>,
}
/// Logical edge of the square the drag icon is fitted into.
const ICON: u32 = 48;
/// Icon offset from the pointer, matching the in-window drag ghost.
const ICON_OFFSET: i32 = 12;
impl State {
    /// Fit `image` into an `ICON` square as a premultiplied ARGB8888 shm buffer
    /// on its own surface. Version 3 compositors get a 2x buffer for HiDPI.
    fn icon_surface(&mut self, q: &QueueHandle<Self>, image: &knave_ui::UiImage) -> Option<WlSurface> {
        let compositor = self.compositor.as_ref()?;
        let shm = self.shm.as_ref()?;
        let (sw, sh) = (image.width(), image.height());
        let pixels = image.pixels();
        if sw == 0 || sh == 0 || pixels.len() < (sw * sh * 4) as usize {
            return None;
        }
        let scale = if compositor.version() >= 3 { 2 } else { 1 };
        let edge = ICON * scale;
        let fit = (edge as f32 / sw.max(sh) as f32).min(1.0 * scale as f32);
        let w = ((sw as f32 * fit).round() as u32).clamp(1, edge);
        let h = ((sh as f32 * fit).round() as u32).clamp(1, edge);
        // Box filter: average every source pixel that falls into each target pixel.
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let (y0, y1) = (y * sh / h, ((y + 1) * sh).div_ceil(h).max(y * sh / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * sw / w, ((x + 1) * sw).div_ceil(w).max(x * sw / w + 1));
                let mut sum = [0u32; 4];
                for sy in y0..y1.min(sh) {
                    for sx in x0..x1.min(sw) {
                        let i = ((sy * sw + sx) * 4) as usize;
                        let a = u32::from(pixels[i + 3]);
                        for c in 0..3 {
                            sum[c] += u32::from(pixels[i + c]) * a / 255;
                        }
                        sum[3] += a;
                    }
                }
                let n = ((y1.min(sh) - y0) * (x1.min(sw) - x0)).max(1);
                let o = ((y * w + x) * 4) as usize;
                // Little-endian ARGB8888 is B, G, R, A in memory.
                out[o] = (sum[2] / n) as u8;
                out[o + 1] = (sum[1] / n) as u8;
                out[o + 2] = (sum[0] / n) as u8;
                out[o + 3] = (sum[3] / n) as u8;
            }
        }
        let fd = rustix::fs::memfd_create("knave-drag-icon", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
        let mut file = File::from(fd);
        file.write_all(&out).ok()?;
        let pool = shm.create_pool(file.as_fd(), out.len() as i32, q, ());
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            (w * 4) as i32,
            wl_shm::Format::Argb8888,
            q,
            (),
        );
        pool.destroy();
        let surface = compositor.create_surface(q, ());
        if scale > 1 {
            surface.set_buffer_scale(scale as i32);
        }
        // Before wl_surface v5, attach offsets position the icon relative to the hotspot.
        surface.attach(Some(&buffer), ICON_OFFSET, ICON_OFFSET);
        surface.damage(0, 0, i32::MAX, i32::MAX);
        surface.commit();
        self.icon = Some((surface.clone(), buffer));
        Some(surface)
    }
    fn release_icon(&mut self) {
        if let Some((surface, buffer)) = self.icon.take() {
            surface.destroy();
            buffer.destroy();
        }
    }
}
impl Drag {
    pub fn new(
        window: &Window,
        proxy: winit::event_loop::EventLoopProxy<super::HostEvent>,
        parent: Option<&str>,
    ) -> Option<Self> {
        let RawDisplayHandle::Wayland(d) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(w) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: Gpu owns this queue and drops it before winit's window and display.
        // Drop joins the dispatch thread before the borrowed display can be destroyed.
        let backend = unsafe {
            wayland_backend::client::Backend::from_foreign_display(d.display.as_ptr().cast())
        };
        let conn = Connection::from_backend(backend);
        let id = unsafe {
            wayland_backend::client::ObjectId::from_ptr(
                WlSurface::interface(),
                w.surface.as_ptr().cast(),
            )
        }
        .ok()?;
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let q = queue.handle();
        if let Some(handle) = parent
            .and_then(|id| id.strip_prefix("wayland:"))
            .filter(|id| !id.is_empty() && !id.contains('\0'))
        {
            // Imported objects stay alive on the queue until the display is dropped.
            if let Ok(importer) = globals.bind::<Importer2, _, _>(&q, 1..=1, ()) {
                importer
                    .import_toplevel(handle.into(), &q, ())
                    .set_parent_of(&surface);
                importer.destroy();
            } else if let Ok(importer) = globals.bind::<Importer1, _, _>(&q, 1..=1, ()) {
                importer
                    .import(handle.into(), &q, ())
                    .set_parent_of(&surface);
                importer.destroy();
            }
        }
        let seat: WlSeat = globals.bind(&q, 1..=5, ()).ok()?;
        let manager: Manager = globals.bind(&q, 3..=3, ()).ok()?;
        let device = manager.get_data_device(&seat, &q, ());
        // Optional: without them the drag still works, only without an icon.
        // Version 4 keeps attach offsets valid for placing the icon.
        let compositor = globals.bind::<WlCompositor, _, _>(&q, 1..=4, ()).ok();
        let shm = globals.bind::<WlShm, _, _>(&q, 1..=1, ()).ok();
        let _pointer = seat.get_pointer(&q, ());
        conn.flush().ok()?;
        let state = Arc::new(Mutex::new(State {
            manager,
            device,
            surface,
            serial: None,
            offers: HashMap::new(),
            active: None,
            point: [0.; 2],
            receive: vec![],
            source: None,
            bytes: vec![],
            local: vec![],
            grant: None,
            compositor,
            shm,
            icon: None,
        }));
        // Winit may sleep through events routed exclusively to a foreign queue.
        // Dispatch on the display fd and wake the host only for actual drops.
        let shared = state.clone();
        let connection = conn.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("files-drag".into())
            .spawn(move || {
                let Ok(mut events) = calloop::EventLoop::<()>::try_new() else {
                    return;
                };
                let source = calloop_wayland_source::WaylandSource::new(conn, queue);
                if events
                    .handle()
                    .insert_source(source, move |_, queue, _| {
                        let mut state = shared.lock().unwrap();
                        let before = state.receive.len();
                        let result = queue.dispatch_pending(&mut state);
                        if state.receive.len() > before {
                            let _ = proxy.send_event(super::HostEvent::DragReady);
                        }
                        result
                    })
                    .is_err()
                {
                    return;
                }
                let Ok((ping, shutdown)) = calloop::ping::make_ping() else {
                    return;
                };
                let signal = events.get_signal();
                if events
                    .handle()
                    .insert_source(shutdown, move |_, _, _| signal.stop())
                    .is_err()
                {
                    return;
                }
                if tx.send(ping).is_ok() {
                    let _ = events.run(None, &mut (), |_| {});
                }
            })
            .ok()?;
        let stop = rx.recv().ok()?;
        Some(Self {
            queue: q,
            connection,
            state,
            stop,
            worker: Some(worker),
        })
    }
    pub fn begin(&mut self, bytes: Vec<u8>, flags: u8, icon: Option<&knave_ui::UiImage>) -> bool {
        let mut s = self.state.lock().unwrap();
        let Some(serial) = s.serial.take() else {
            return false;
        };
        if s.source.is_some() || bytes.is_empty() {
            return false;
        }
        let source = s.manager.create_data_source(&self.queue, ());
        source.offer(URI.into());
        if let Some((file, payload)) = grant(flags, &bytes) {
            s.grant = Some(file);
            s.local = payload;
            source.offer(LOCAL.into());
        }
        source.set_actions(DndAction::Copy);
        s.bytes = bytes;
        s.release_icon();
        let icon = icon.and_then(|image| s.icon_surface(&self.queue, image));
        s.device
            .start_drag(Some(&source), &s.surface, icon.as_ref(), serial);
        s.source = Some(source);
        let _ = self.connection.flush();
        true
    }
    pub fn poll(&mut self) -> Vec<Received> {
        let mut s = self.state.lock().unwrap();
        let mut out = vec![];
        s.receive.retain(|(offer, rx)| {
            match rx.try_recv() {
                Ok(Some(data)) => {
                    out.push(data);
                    offer.finish()
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                _ => {}
            }
            offer.destroy();
            false
        });
        let _ = self.connection.flush();
        out
    }
    pub fn reading(&self) -> bool {
        !self.state.lock().unwrap().receive.is_empty()
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore Manager);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSurface);
impl Dispatch<WlPointer, ()> for State {
    fn event(
        s: &mut Self,
        _: &WlPointer,
        e: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            button: 0x110,
            serial,
            state,
            ..
        } = e
        {
            s.serial =
                matches!(state, WEnum::Value(wl_pointer::ButtonState::Pressed)).then_some(serial)
        }
    }
}
impl Dispatch<Source, ()> for State {
    fn event(
        s: &mut Self,
        src: &Source,
        e: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_source::Event::Send { mime_type, fd } => {
                let bytes = if mime_type == LOCAL {
                    &s.local
                } else {
                    &s.bytes
                }
                .clone();
                std::thread::spawn(move || {
                    let _ = File::from(fd).write_all(&bytes);
                });
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                src.destroy();
                s.source = None;
                s.bytes.clear();
                s.grant = None;
                s.local.clear();
                s.release_icon();
            }
            _ => {}
        }
    }
}
impl Dispatch<Offer, ()> for State {
    fn event(
        s: &mut Self,
        offer: &Offer,
        e: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = e {
            s.offers.entry(offer.clone()).or_default().push(mime_type);
        }
    }
}
impl Dispatch<Device, ()> for State {
    event_created_child!(State,Device,[wl_data_device::EVT_DATA_OFFER_OPCODE=>(Offer,())]);
    fn event(
        s: &mut Self,
        _: &Device,
        e: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event::*;
        match e {
            Selection { id: Some(o) } => {
                s.offers.remove(&o);
                o.destroy()
            }
            Enter {
                serial,
                id: Some(o),
                x,
                y,
                ..
            } => {
                let formats = s.offers.remove(&o).unwrap_or_default();
                let local = formats.iter().any(|m| m == LOCAL);
                if !local && !formats.iter().any(|m| m == URI) {
                    o.accept(serial, None);
                    o.destroy();
                    return;
                }
                o.accept(serial, Some(if local { LOCAL } else { URI }.into()));
                o.set_actions(DndAction::Copy, DndAction::Copy);
                s.active = Some((o, local));
                s.point = [x as f32, y as f32];
            }
            Motion { x, y, .. } => s.point = [x as f32, y as f32],
            Leave => {
                if let Some((o, _)) = s.active.take() {
                    o.destroy()
                }
            }
            Drop => {
                if let Some((o, local)) = s.active.take() {
                    let Ok((reader, writer)) = UnixStream::pair() else {
                        o.destroy();
                        return;
                    };
                    o.receive(if local { LOCAL } else { URI }.into(), writer.as_fd());
                    drop(writer);
                    let point = s.point;
                    let (tx, rx) = mpsc::channel();
                    s.receive.push((o, rx));
                    std::thread::spawn(move || {
                        let _ = reader.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut bytes = vec![];
                        if let Ok(n @ 1..=8388608) = reader.take(8388609).read_to_end(&mut bytes) {
                            debug_assert_eq!(bytes.len(), n);
                            if local {
                                let Some(verified) = validate(&bytes) else {
                                    return;
                                };
                                bytes = verified;
                            }
                            let _ = tx.send(Some((bytes, local, point)));
                        }
                    });
                }
            }
            _ => {}
        }
    }
}

use wayland_protocols::xdg::foreign::{
    zv1::client::{
        zxdg_imported_v1::ZxdgImportedV1 as Imported1,
        zxdg_importer_v1::ZxdgImporterV1 as Importer1,
    },
    zv2::client::{
        zxdg_imported_v2::ZxdgImportedV2 as Imported2,
        zxdg_importer_v2::ZxdgImporterV2 as Importer2,
    },
};
delegate_noop!(State: ignore Importer1);
delegate_noop!(State: ignore Imported1);
delegate_noop!(State: ignore Importer2);
delegate_noop!(State: ignore Imported2);
