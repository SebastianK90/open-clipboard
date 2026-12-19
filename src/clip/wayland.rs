//! Wayland clipboard via ext-data-control (KWin 6.4+, newer wlroots) or wlr-data-control (older KWin, wlroots, Hyprland, ...).
//! Event driven: the compositor tells us about every new selection, so no polling.
//! We also serve our own selections from this thread (no helper processes).
use super::encoded_to_content;
use crate::events::{self, AppEvent};
use crate::history::Content;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};

const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/bmp", "image/x-bmp"];
const MAX_BYTES: usize = 64 << 20;
const MAX_IO_THREADS: usize = 8;

static IO_THREADS: AtomicUsize = AtomicUsize::new(0);

/// Spawns a Wayland clipboard pipe reader/writer only if fewer than MAX_IO_THREADS are active.
fn spawn_bounded(f: impl FnOnce() + Send + 'static) -> bool {
    if IO_THREADS.fetch_add(1, Ordering::Relaxed) >= MAX_IO_THREADS {
        IO_THREADS.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            IO_THREADS.fetch_sub(1, Ordering::Relaxed);
        }
    }
    std::thread::spawn(move || {
        let _g = Guard;
        f();
    });
    true
}

type Payload = Arc<Vec<(String, Arc<[u8]>)>>;

static ACTIVE: AtomicBool = AtomicBool::new(false);
enum Cmd {
    Offer(Vec<(String, Arc<[u8]>)>),
    /// Read the current selection as text (for Ctrl+V into our own text fields).
    ReadText(tokio::sync::oneshot::Sender<Option<String>>),
}

static CMD: OnceLock<Mutex<(Sender<Cmd>, UnixStream)>> = OnceLock::new();

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set(c: Content) {
    set_payload(match c {
        Content::Text { text, html } => {
            let t: Arc<[u8]> = Arc::from(text.into_bytes());
            let mut v: Vec<_> = TEXT_MIMES.iter().map(|m| (m.to_string(), t.clone())).collect();
            if let Some(h) = html {
                v.push(("text/html".into(), Arc::from(h.into_bytes())));
            }
            v
        }
        Content::Image { png, .. } => vec![("image/png".into(), png)],
    })
}

/// Offers raw (mime type, bytes) pairs, e.g. a GIF as file and as image.
pub fn set_payload(c: Vec<(String, Arc<[u8]>)>) {
    send(Cmd::Offer(c));
}

fn send(c: Cmd) {
    if let Some(m) = CMD.get() {
        let mut g = m.lock().unwrap();
        let _ = g.0.send(c);
        let _ = g.1.write_all(&[1]);
    }
}

/// The clipboard as text. iced's own Wayland clipboard is off (it crashes KWin), so
/// Ctrl+V in our text fields goes through here.
pub async fn get_text() -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    send(Cmd::ReadText(tx));
    rx.await.ok().flatten()
}

macro_rules! backend {
    ($m:ident, $global:literal, $max:literal, $($p:ident)::+, $dev:ident, $Dev:ident, $mgr:ident, $Mgr:ident, $off:ident, $Off:ident, $src:ident, $Src:ident) => {
        mod $m {
            use super::*;
            use $($p)::+::{
                $dev::{self as device, $Dev as Device},
                $mgr::$Mgr as Manager,
                $off::{self as offer, $Off as Offer},
                $src::{self as source, $Src as Source},
            };

struct State {
    manager: Manager,
    device: Device,
    qh: QueueHandle<State>,
    mimes: HashMap<wayland_client::backend::ObjectId, Vec<String>>,
    current: Option<Offer>,
    source: Option<Source>,
    own_pending: bool,
    restore_empty: bool,
    /// Text type of the current selection, also for password-manager entries (read only on Ctrl+V).
    text_mime: Option<&'static str>,
}

pub fn start(restore_empty: bool) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, queue): (_, EventQueue<State>) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=8, ()).map_err(|e| e.to_string())?;
    let manager: Manager = globals.bind(&qh, 1..=$max, ()).map_err(|_| format!("compositor lacks {}", $global))?;
    let device = manager.get_data_device(&seat, &qh, ());
    let (wake_r, wake_w) = UnixStream::pair().map_err(|e| e.to_string())?;
    wake_r.set_nonblocking(true).ok();
    let (tx, rx) = channel();
    let _ = CMD.set(Mutex::new((tx, wake_w)));
    ACTIVE.store(true, Ordering::Relaxed);
    let state = State { manager, device, qh, mimes: HashMap::new(), current: None, source: None, own_pending: false, restore_empty, text_mime: None };
    std::thread::Builder::new()
        .name("wl-clipboard".into())
        .spawn(move || {
            if let Err(e) = run(conn, queue, state, wake_r, rx) {
                eprintln!("open-clipboard: Wayland clipboard loop ended: {e}");
            }
            ACTIVE.store(false, Ordering::Relaxed);
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn run(conn: Connection, mut queue: EventQueue<State>, mut st: State, mut wake: UnixStream, rx: Receiver<Cmd>) -> Result<(), String> {
    loop {
        queue.dispatch_pending(&mut st).map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| e.to_string())?;
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [
                libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
            if fds[0].revents != 0 {
                if let Err(e) = guard.read() {
                    if !matches!(e, wayland_client::backend::WaylandError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock) {
                        return Err(e.to_string());
                    }
                }
            }
        }
        let mut buf = [0u8; 64];
        while wake.read(&mut buf).map(|n| n > 0).unwrap_or(false) {}
        while let Ok(c) = rx.try_recv() {
            match c {
                Cmd::Offer(p) => st.offer_selection(p),
                Cmd::ReadText(tx) => {
                    let fd = st.current.as_ref().zip(st.text_mime).and_then(|(o, m)| receive(o, m));
                    // Read on another thread: if the selection is our own, this loop serves it.
                    if !spawn_bounded(move || {
                        let _ = tx.send(fd.and_then(read_all).and_then(|b| String::from_utf8(b).ok()));
                    }) {
                        // Drop fd/tx if saturated; caller receives None.
                    }
                }
            }
        }
    }
}

impl State {
    fn offer_selection(&mut self, payload: Vec<(String, Arc<[u8]>)>) {
        let payload: Payload = Arc::new(payload);
        let src = self.manager.create_data_source(&self.qh, payload.clone());
        for (m, _) in payload.iter() {
            src.offer(m.clone());
        }
        self.device.set_selection(Some(&src));
        if let Some(old) = self.source.replace(src) {
            old.destroy();
        }
        self.own_pending = true;
    }

    fn on_selection(&mut self, offer: Option<Offer>) {
        if let Some(old) = self.current.take() {
            old.destroy();
        }
        self.text_mime = None;
        let Some(offer) = offer else {
            if self.restore_empty {
                events::send(AppEvent::ClipboardCleared);
            }
            return;
        };
        let mimes = self.mimes.remove(&offer.id()).unwrap_or_default();
        let own = std::mem::take(&mut self.own_pending);
        let skip = own || mimes.iter().any(|m| m == "x-kde-passwordManagerHint");
        self.text_mime = TEXT_MIMES.iter().copied().find(|m| mimes.iter().any(|x| x == m));
        if !skip {
            let text = TEXT_MIMES.iter().find(|m| mimes.iter().any(|x| x == *m));
            let image = IMAGE_MIMES.iter().find(|m| mimes.iter().any(|x| x == *m));
            let has_html = mimes.iter().any(|m| m == "text/html");
            if let Some(t) = text {
                let text_fd = receive(&offer, t);
                let html_fd = if has_html { receive(&offer, "text/html") } else { None };
                spawn_bounded(move || {
                    let Some(text) = text_fd.and_then(read_all).and_then(|b| String::from_utf8(b).ok()) else { return };
                    let html = html_fd.and_then(read_all).and_then(|b| String::from_utf8(b).ok());
                    deliver(Content::Text { text, html });
                });
            } else if let Some(m) = image {
                let png = *m == "image/png";
                if let Some(fd) = receive(&offer, m) {
                    spawn_bounded(move || {
                        if let Some(c) = read_all(fd).and_then(|b| encoded_to_content(&b, png)) {
                            deliver(c);
                        }
                    });
                }
            }
        }
        self.current = Some(offer);
    }
}

fn deliver(c: Content) {
    if !crate::clip::take_ignored(c.hash64()) {
        events::send(AppEvent::Clipboard(c));
    }
}

fn receive(offer: &Offer, mime: &str) -> Option<File> {
    let (r, w) = std::io::pipe().ok()?;
    offer.receive(mime.to_string(), OwnedFd::from(w).as_fd());
    Some(File::from(OwnedFd::from(r)))
}

/// Reads until EOF, but gives up on sources that stall (>2 s without data) or are huge.
fn read_all(mut f: File) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, 2000) } <= 0 {
            return None;
        }
        match f.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if out.len() > MAX_BYTES {
            return None;
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<Manager, ()> for State {
    fn event(_: &mut Self, _: &Manager, _: <Manager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<Device, ()> for State {
    fn event(st: &mut Self, _: &Device, ev: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            device::Event::DataOffer { id } => {
                st.mimes.insert(id.id(), Vec::new());
            }
            device::Event::Selection { id } => st.on_selection(id),
            device::Event::PrimarySelection { id } => {
                if let Some(o) = id {
                    st.mimes.remove(&o.id());
                    o.destroy();
                }
            }
            device::Event::Finished => eprintln!("open-clipboard: data-control device finished"),
            _ => {}
        }
    }

    event_created_child!(State, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
}

impl Dispatch<Offer, ()> for State {
    fn event(st: &mut Self, o: &Offer, ev: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offer::Event::Offer { mime_type } = ev {
            if let Some(v) = st.mimes.get_mut(&o.id()) {
                v.push(mime_type);
            }
        }
    }
}

impl Dispatch<Source, Payload> for State {
    fn event(st: &mut Self, src: &Source, ev: source::Event, payload: &Payload, _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            source::Event::Send { mime_type, fd } => {
                if let Some((_, data)) = payload.iter().find(|(m, _)| *m == mime_type) {
                    let data = data.clone();
                    // Large images: write off-thread so the event loop never blocks.
                    spawn_bounded(move || {
                        let _ = File::from(fd).write_all(&data);
                    });
                }
            }
            source::Event::Cancelled => {
                src.destroy();
                if st.source.as_ref() == Some(src) {
                    st.source = None;
                }
            }
            _ => {}
        }
    }
}

        }
    };
}

backend!(ext, "ext_data_control_manager_v1", 1, wayland_protocols::ext::data_control::v1::client,
    ext_data_control_device_v1, ExtDataControlDeviceV1, ext_data_control_manager_v1, ExtDataControlManagerV1,
    ext_data_control_offer_v1, ExtDataControlOfferV1, ext_data_control_source_v1, ExtDataControlSourceV1);
backend!(wlr, "zwlr_data_control_manager_v1", 2, wayland_protocols_wlr::data_control::v1::client,
    zwlr_data_control_device_v1, ZwlrDataControlDeviceV1, zwlr_data_control_manager_v1, ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1, ZwlrDataControlOfferV1, zwlr_data_control_source_v1, ZwlrDataControlSourceV1);

/// Prefers the standard ext protocol; KWin before 6.4 and older wlroots only have the wlr one.
pub fn start(restore_empty: bool) -> Result<(), String> {
    ext::start(restore_empty).or_else(|e| wlr::start(restore_empty).map_err(|e2| format!("{e}; {e2}")))
}
