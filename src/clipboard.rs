use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use std::{
    ffi::OsString,
    fs::File,
    io::Write,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1 as Device},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as Manager,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1 as Offer,
    zwlr_data_control_source_v1::{self as source, ZwlrDataControlSourceV1 as Source},
};
const URI: &str = "text/uri-list";
const GNOME: &str = "x-special/gnome-copied-files";
const KDE: &str = "application/x-kde-cutselection";
const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
pub(crate) fn uri(path: &Path) -> String {
    format!(
        "file://{}",
        percent_encode(path.as_os_str().as_bytes(), ESCAPE)
    )
}
pub(crate) fn decode(line: &str) -> Option<PathBuf> {
    let raw = line.strip_prefix("file://")?;
    if !raw.starts_with('/') {
        return None;
    }
    let path = percent_decode_str(raw).collect::<Vec<_>>();
    if path.contains(&0) {
        return None;
    }
    Some(OsString::from_vec(path).into())
}
struct Owner {
    data: Vec<(&'static str, Arc<[u8]>)>,
    active: Arc<AtomicBool>,
}
impl Dispatch<WlRegistry, GlobalListContents> for Owner {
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
delegate_noop!(Owner: ignore WlSeat);
delegate_noop!(Owner: ignore Manager);
delegate_noop!(Owner: ignore Offer);
impl Dispatch<Device, ()> for Owner {
    fn event(
        s: &mut Self,
        _: &Device,
        e: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(e, device::Event::Finished) {
            s.active.store(false, Ordering::Release)
        }
    }
    event_created_child!(Owner,Device,[device::EVT_DATA_OFFER_OPCODE=>(Offer,())]);
}
impl Dispatch<Source, ()> for Owner {
    fn event(
        s: &mut Self,
        _: &Source,
        e: source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            source::Event::Cancelled => s.active.store(false, Ordering::Release),
            source::Event::Send { mime_type, fd } => {
                if let Some((_, bytes)) = s.data.iter().find(|(mime, _)| *mime == mime_type) {
                    let bytes = bytes.clone();
                    std::thread::spawn(move || {
                        let _ = File::from(fd).write_all(&bytes);
                    });
                }
            }
            _ => {}
        }
    }
}
pub fn offer(
    paths: &[PathBuf],
    cut: bool,
    plain: &str,
    wake: Option<knave_app::WakeHandle>,
) -> knave_app::AppResult<Arc<AtomicBool>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Owner>(&conn)?;
    let q = queue.handle();
    let manager: Manager = globals.bind(&q, 1..=2, ())?;
    let seat: WlSeat = globals.bind(&q, 1..=1, ())?;
    let device = manager.get_data_device(&seat, &q, ());
    let source = manager.create_data_source(&q, ());
    let uris = paths.iter().map(|p| uri(p)).collect::<Vec<_>>();
    let active = Arc::new(AtomicBool::new(true));
    let mut owner = Owner {
        active: active.clone(),
        data: vec![
            (
                URI,
                format!("{}\r\n", uris.join("\r\n")).into_bytes().into(),
            ),
            (
                GNOME,
                format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"))
                    .into_bytes()
                    .into(),
            ),
            (
                KDE,
                if cut {
                    b"1".as_slice()
                } else {
                    b"0".as_slice()
                }
                .into(),
            ),
            ("text/plain;charset=utf-8", plain.as_bytes().into()),
            ("text/plain", plain.as_bytes().into()),
        ],
    };
    for (mime, _) in &owner.data {
        source.offer(mime.to_string())
    }
    device.set_selection(Some(&source));
    queue.roundtrip(&mut owner)?;
    std::thread::spawn(move || {
        while owner.active.load(Ordering::Acquire) && queue.blocking_dispatch(&mut owner).is_ok() {}
        owner.active.store(false, Ordering::Release);
        if let Some(w) = wake {
            w.wake();
        }
    });
    Ok(active)
}
pub fn read() -> Option<(Vec<PathBuf>, bool)> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    let get = |mime: &str| {
        let r = Command::new("wl-paste")
            .args(["--no-newline", "--type", mime])
            .output()
            .ok()?;
        r.status
            .success()
            .then(|| String::from_utf8(r.stdout).ok())
            .flatten()
    };
    let (data, cut) = if let Some(s) = get(GNOME) {
        let (hint, uris) = s.split_once('\n')?;
        (uris.to_owned(), hint.trim() == "cut")
    } else {
        (get(URI)?, get(KDE).is_some_and(|s| s.trim() == "1"))
    };
    let paths = data.lines().filter_map(decode).collect::<Vec<_>>();
    (!paths.is_empty()).then_some((paths, cut))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uri_round_trip() {
        let path = PathBuf::from(OsString::from_vec(b"/tmp/a b%\n\xff#".to_vec()));
        assert_eq!(decode(&uri(&path)), Some(path));
        assert!(decode("file://remote/etc/passwd").is_none());
        assert!(decode("file:///a%00").is_none());
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires an isolated Villain session and wl-paste"]
fn villain_transfer() {
    assert_eq!(
        std::env::var("KNAVE_FILES_PRIVATE_TEST").as_deref(),
        Ok("1")
    );
    let paths = vec![
        PathBuf::from("/tmp/test space%"),
        PathBuf::from("/tmp/संगीत"),
    ];
    let owner = offer(&paths, true, "test", None).unwrap();
    let types = Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .unwrap();
    let types = String::from_utf8(types.stdout).unwrap();
    for mime in [GNOME, KDE, URI, "text/plain", "text/plain;charset=utf-8"] {
        assert!(types.lines().any(|m| m == mime), "{types}")
    }
    assert_eq!(read(), Some((paths, true)));
    assert!(
        Command::new("wl-copy")
            .arg("replacement")
            .status()
            .unwrap()
            .success()
    );
    for _ in 0..100 {
        if !owner.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10))
    }
    panic!("selection ownership was not released")
}
