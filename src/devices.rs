//! The sidebar's Devices section: mounted volumes open their mount point, unmounted
//! removable filesystems mount on a click, and a context menu unmounts. The list comes
//! from `lsblk`, which runs on a background thread when the window starts, every few
//! seconds afterwards, and after each mount or unmount. Rendering only reads the last list.
use super::*;
use crate::desktop::{self, Place, Volume};
use std::{
    io,
    time::{Duration, Instant},
};

const BASE: u64 = 7_000_000_000;
/// Rows of unmounted devices: one id per entry of the list.
const MOUNT: u64 = BASE;
/// Owners of the rows' context menus.
const MENU: u64 = BASE + 1_000;
/// The menu's only item.
pub const UNMOUNT: u64 = BASE + 2_000;
const LIMIT: u64 = 400;
/// How often the list is read again at most.
const POLL: Duration = Duration::from_secs(5);

pub fn is_mount_row(id: u64) -> bool {
    (MOUNT..MOUNT + LIMIT).contains(&id)
}
pub fn menu_owner(id: u64) -> Option<usize> {
    (MENU..MENU + LIMIT)
        .contains(&id)
        .then(|| (id - MENU) as usize)
}

/// What to do once a mount or unmount has finished.
enum After {
    /// Open the device's mount point.
    Open(String),
    /// Leave the folder if it was on the volume that went away.
    Left(PathBuf),
}
enum Reply {
    List(io::Result<Vec<Volume>>),
    Done {
        list: io::Result<Vec<Volume>>,
        result: io::Result<()>,
        done: String,
        then: After,
    },
}
/// What `poll` found out.
#[derive(Default)]
pub struct Outcome {
    pub changed: bool,
    pub open: Option<PathBuf>,
    pub left: Option<PathBuf>,
    pub status: Option<String>,
}

pub struct Devices {
    pub list: Vec<Volume>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
    started: bool,
    reading: bool,
    last: Option<Instant>,
}
impl Default for Devices {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            list: vec![],
            tx,
            rx,
            started: false,
            reading: false,
            last: None,
        }
    }
}
impl Devices {
    /// Read the list now and wake the window every few seconds so that it can read it again.
    pub fn start(&mut self, wake: Option<knave_app::WakeHandle>) {
        let Some(wake) = wake.filter(|_| !self.started) else {
            return;
        };
        self.started = true;
        let ticker = wake.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(POLL);
                if !ticker.wake() {
                    break;
                }
            }
        });
        self.refresh(wake)
    }
    fn refresh(&mut self, wake: knave_app::WakeHandle) {
        if self.reading {
            return;
        }
        self.reading = true;
        self.last = Some(Instant::now());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if tx.send(Reply::List(desktop::volumes())).is_ok() {
                wake.wake();
            }
        });
    }
    /// Run a `gio` action off the UI thread, then read the list again.
    fn act(&mut self, place: Place, done: String, then: After, wake: knave_app::WakeHandle) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = desktop::perform(place).map(drop);
            let list = desktop::volumes();
            if tx
                .send(Reply::Done {
                    list,
                    result,
                    done,
                    then,
                })
                .is_ok()
            {
                wake.wake();
            }
        });
    }
    /// Take finished background work; start the next periodic read when it is due.
    pub fn poll(&mut self, wake: Option<knave_app::WakeHandle>) -> Outcome {
        let mut out = Outcome::default();
        while let Ok(reply) = self.rx.try_recv() {
            let list = match reply {
                Reply::List(list) => {
                    self.reading = false;
                    list
                }
                Reply::Done {
                    list,
                    result,
                    done,
                    then,
                } => {
                    match (result, then) {
                        (Err(e), _) => out.status = Some(e.to_string()),
                        (Ok(()), After::Open(device)) => {
                            out.status = Some(done);
                            out.open = list.as_ref().ok().and_then(|l| {
                                l.iter()
                                    .find(|v| v.device == device)
                                    .and_then(|v| v.mount.clone())
                            })
                        }
                        (Ok(()), After::Left(path)) => {
                            out.status = Some(done);
                            out.left = Some(path)
                        }
                    }
                    list
                }
            };
            // A failed read keeps what is on screen.
            if let Ok(list) = list
                && list != self.list
            {
                self.list = list;
                out.changed = true
            }
        }
        if self.started
            && !self.reading
            && self.last.is_none_or(|t| t.elapsed() >= POLL)
            && let Some(wake) = wake
        {
            self.refresh(wake)
        }
        out
    }
    /// Mount points of the mounted volumes, in list order.
    pub fn mounts(&self) -> impl Iterator<Item = &Path> {
        self.list.iter().filter_map(|v| v.mount.as_deref())
    }
}

impl Files {
    /// Rows of the Devices section for the volumes in `self.devices`. The mounted ones are
    /// places from `first` on, in list order, so that opening and dropping work as for the
    /// other places.
    pub fn device_rows(&self, first: usize) -> Vec<Element> {
        let mut rows = vec![];
        let mut place = first;
        for (k, v) in self.devices.list.iter().enumerate().take(LIMIT as usize) {
            let row = match &v.mount {
                Some(mount) => {
                    let id = 500 + place as u64;
                    place += 1;
                    if id > 999 {
                        continue;
                    }
                    let row = self
                        .place_icon(
                            id,
                            &v.label,
                            "Drive",
                            self.dir == *mount && !matches!(self.mode, 32 | 38),
                        )
                        .drop_target()
                        .tooltip(format!("{}   (right-click to unmount)", mount.display()));
                    if self.picker.is_some() {
                        row
                    } else {
                        context_menu(
                            MENU + k as u64,
                            vec![MenuItem::option(UNMOUNT, "Unmount")],
                            row,
                            36.,
                        )
                    }
                }
                None => self
                    .place_icon(MOUNT + k as u64, &v.label, "Drive", false)
                    .tooltip(format!("{}   (click to mount)", v.device)),
            };
            rows.push(row)
        }
        rows
    }

    /// A click on an unmounted device: mount it, then open it.
    pub fn mount_device(&mut self, id: u64, ctx: &AppContext) -> AppResult {
        let k = (id - MOUNT) as usize;
        let v = self.devices.list.get(k).ok_or("Device is gone")?.clone();
        self.mode = 0;
        self.editing_path = false;
        self.input.clear();
        if let Some(mount) = v.mount {
            return self.open(mount, true);
        }
        let wake = ctx.wake_handle().ok_or("Cannot mount here")?;
        self.status = format!("Mounting {}…", v.label);
        let done = format!("Mounted {}", v.label);
        self.devices
            .act(desktop::mount_action(&v), done, After::Open(v.device), wake);
        Ok(())
    }

    /// The row's context menu chose to unmount device number `k`.
    pub fn unmount_device(&mut self, k: usize, ctx: &AppContext) -> AppResult {
        let v = self.devices.list.get(k).ok_or("Device is gone")?.clone();
        let mount = v.mount.clone().ok_or("Device is not mounted")?;
        let wake = ctx.wake_handle().ok_or("Cannot unmount here")?;
        self.status = format!("Unmounting {}…", v.label);
        let done = format!("Unmounted {}", v.label);
        self.devices.act(
            desktop::unmount_action(&v, &mount),
            done,
            After::Left(mount),
            wake,
        );
        Ok(())
    }

    /// Take the results of background device work. Returns whether the window must redraw.
    pub fn devices_wake(&mut self, ctx: &AppContext) -> bool {
        let out = self.devices.poll(ctx.wake_handle());
        let mut redraw = out.changed;
        if let Some(status) = out.status {
            self.status = status;
            redraw = true
        }
        if let Some(path) = out.left
            && self.dir.starts_with(&path)
        {
            self.mode = 0;
            if let Err(e) = self.open(home(), true) {
                self.status = e.to_string()
            }
            redraw = true
        }
        if let Some(path) = out.open {
            self.mode = 0;
            if let Err(e) = self.open(path, true) {
                self.status = e.to_string()
            }
            redraw = true
        }
        redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(device: &str, label: &str, mount: Option<&str>) -> Volume {
        Volume {
            device: device.into(),
            label: label.into(),
            mount: mount.map(PathBuf::from),
        }
    }

    #[test]
    fn the_sidebar_lists_devices_and_no_volumes_page() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let stick = tmp.path().canonicalize().unwrap();
        let mut app = new_files(stick.clone(), None).unwrap();
        app.devices.list = vec![
            volume("/dev/sdb1", "STICK", stick.to_str()),
            volume("/dev/sdc1", "Backup", None),
        ];
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        let label = |id| match app.scene.widget(ElementId(id)) {
            Some(Widget::Text(t)) => Some(t.clone()),
            _ => None,
        };
        // Mounted volumes are places after Home, Downloads, File system and the saved ones.
        let saved = 3 + app.prefs.pins.len() + app.prefs.marks.len();
        let mounted = 500 + saved as u64;
        assert_eq!(label(30001 + 2 * mounted).as_deref(), Some("STICK"));
        assert_eq!(app.places[saved], stick);
        assert_eq!(label(30001 + 2 * MOUNT).as_deref(), None);
        assert_eq!(label(30001 + 2 * (MOUNT + 1)).as_deref(), Some("Backup"));
        // It is the current folder, so its row is highlighted.
        assert!(matches!(
            app.scene.widget(ElementId(mounted)),
            Some(Widget::Selectable { selected: true, .. })
        ));
        // The old Volumes page row is gone.
        assert!(app.scene.widget(ElementId(52)).is_none());
        assert!(app.command(52, &mut ctx).is_ok());
        assert_eq!(app.mode, 0);
        // Mounting needs the window's wake handle.
        assert!(app.command(MOUNT + 1, &mut ctx).is_err());
        // Clicking a mounted device opens its mount point.
        app.command(500 + saved as u64, &mut ctx).unwrap();
        assert_eq!(app.dir, stick);
    }

    #[test]
    fn mounted_devices_get_an_unmount_menu_and_unmounted_ones_do_not() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let stick = tmp.path().canonicalize().unwrap();
        let mut app = new_files(home(), None).unwrap();
        app.devices.list = vec![
            volume("/dev/sdb1", "STICK", stick.to_str()),
            volume("/dev/sdc1", "Backup", None),
        ];
        let rows = app.device_rows(3);
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            &rows[0].widget,
            Widget::ContextMenu { items, .. } if items.len() == 1
        ));
        assert!(matches!(&rows[1].widget, Widget::Selectable { .. }));
        assert_eq!(menu_owner(MENU + 3), Some(3));
        assert_eq!(menu_owner(MENU + LIMIT), None);
        assert!(is_mount_row(MOUNT + 1) && !is_mount_row(MENU));
    }

    #[test]
    fn polling_applies_results_and_never_reads_without_a_window() {
        let mut d = Devices::default();
        let list = vec![volume("/dev/sdb1", "STICK", Some("/run/media/u/STICK"))];
        d.tx.send(Reply::List(Ok(list.clone()))).unwrap();
        let out = d.poll(None);
        assert!(out.changed);
        assert_eq!(d.list, list);
        // The same list again changes nothing; a failed read keeps what is shown.
        d.tx.send(Reply::List(Ok(list.clone()))).unwrap();
        d.tx.send(Reply::List(Err(io::Error::other("no lsblk"))))
            .unwrap();
        assert!(!d.poll(None).changed);
        assert_eq!(d.list, list);
        // A finished mount asks to open the device's mount point.
        d.tx.send(Reply::Done {
            list: Ok(list),
            result: Ok(()),
            done: "Mounted STICK".into(),
            then: After::Open("/dev/sdb1".into()),
        })
        .unwrap();
        let out = d.poll(None);
        assert_eq!(out.open.as_deref(), Some(Path::new("/run/media/u/STICK")));
        assert_eq!(out.status.as_deref(), Some("Mounted STICK"));
        // A failed one reports the error and opens nothing.
        d.tx.send(Reply::Done {
            list: Ok(vec![]),
            result: Err(io::Error::other("busy")),
            done: String::new(),
            then: After::Open("/dev/sdb1".into()),
        })
        .unwrap();
        let out = d.poll(None);
        assert!(out.open.is_none());
        assert_eq!(out.status.as_deref(), Some("busy"));
        assert!(d.list.is_empty());
    }
}
