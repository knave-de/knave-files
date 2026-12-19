use knave_app::WakeHandle;
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
/// One watch per window. It only notices that entries were added, removed or
/// renamed; the window offers a refresh instead of reloading. Bursts are
/// coalesced and an idle window is woken at most once per notice.
pub struct Watch {
    pub path: PathBuf,
    changed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}
impl Watch {
    pub fn new(path: PathBuf, wake: WakeHandle) -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let state = Self {
            path: path.clone(),
            changed: changed.clone(),
            stop: stop.clone(),
        };
        std::thread::spawn(move || {
            let Ok(fd) = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK) else {
                return;
            };
            if inotify::add_watch(
                &fd,
                &path,
                WatchFlags::CREATE
                    | WatchFlags::DELETE
                    | WatchFlags::MOVED_FROM
                    | WatchFlags::MOVED_TO
                    | WatchFlags::DELETE_SELF
                    | WatchFlags::MOVE_SELF,
            )
            .is_err()
            {
                return;
            }
            let mut buf = [0u8; 16384];
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(220));
                if rustix::io::read(&fd, &mut buf).is_ok()
                    && !changed.swap(true, Ordering::Release)
                    && !wake.wake()
                {
                    break;
                }
            }
        });
        state
    }
    pub fn take(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
