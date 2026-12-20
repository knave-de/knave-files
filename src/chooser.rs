//! Optional `org.freedesktop.impl.portal.FileChooser` backend.
//!
//! `serve()` owns `org.freedesktop.impl.portal.desktop.knavefiles` on the
//! session bus. Every OpenFile/SaveFile/SaveFiles call spawns the current
//! executable as `<exe> --choose`, writes one JSON [`Request`] to its stdin and
//! expects a JSON selection with absolute paths and selected filter and choice values on its stdout. Everything the
//! child prints is treated as untrusted and validated before it is turned into
//! `file://` URIs.
//!
//! Child protocol:
//! * exit status 0 and a non-empty selection: selection (response 0);
//! * exit status 0 and empty stdout: cancelled (response 1);
//! * anything else (non-zero exit, bad JSON, invalid paths): failure (response 2).
//!
//! For `SaveFiles` the child is asked for a folder (`save` and `directory` both
//! true, `files` holding the proposed names) and returns that single folder;
//! the names are appended here.
//!
//! The backend is D-Bus activated and exits after [`IDLE_EXIT`] without calls.
//! Children inherit this process's environment (`WAYLAND_DISPLAY`,
//! `DCONF_PROFILE`, `XDG_CONFIG_DIRS`, ...), and several of those values belong
//! to one login. A server that outlived its session would keep handing the next
//! session's requests to children that cannot show a window, so it must not
//! linger: the next call activates a fresh server with the current session's
//! activation environment.
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs,
    future::Future,
    io::{Read, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
    pin::Pin,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    task::{Context, Poll, Waker},
    thread,
    time::{Duration, Instant},
};
use zbus::{
    blocking::connection::Builder,
    interface,
    zvariant::{ObjectPath, OwnedValue, Value},
};

const NAME: &str = "org.freedesktop.impl.portal.desktop.knavefiles";
const PATH: &str = "/org/freedesktop/portal/desktop";
const REQUESTS: &str = "/org/freedesktop/portal/desktop/request/";
const MAX_ACTIVE: usize = 8;
const MAX_OUTPUT: u64 = 8 << 20;
const MAX_FILES: usize = 4096;
const MAX_NAME: usize = 255;
const MAX_TITLE: usize = 512;
const POLL: Duration = Duration::from_millis(25);
/// How long the backend stays up with no call in flight.
const IDLE_EXIT: Duration = Duration::from_secs(60);
const IDLE_POLL: Duration = Duration::from_secs(1);
/// After releasing the name, how long to wait for calls the bus already routed
/// here before they reach [`run`].
const RELEASE_GRACE: Duration = Duration::from_secs(2);
const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

type RawChoice = (String, String, Vec<(String, String)>, String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub value: String,
}
impl Choice {
    fn accepts(&self, value: &str) -> bool {
        if self.options.is_empty() {
            matches!(value, "true" | "false")
        } else {
            self.options.iter().any(|(key, _)| key == value)
        }
    }
}
fn choices(raw: Vec<RawChoice>) -> Option<Vec<Choice>> {
    if raw.len() > 32 {
        return None;
    }
    let mut ids = HashSet::new();
    raw.into_iter()
        .map(|(id, label, options, mut value)| {
            if id.is_empty()
                || id.len() > 256
                || label.len() > 512
                || !ids.insert(id.clone())
                || options.len() > 128
            {
                return None;
            }
            let mut keys = HashSet::new();
            if options.iter().any(|(key, label)| {
                key.is_empty() || key.len() > 256 || label.len() > 512 || !keys.insert(key)
            }) {
                return None;
            }
            if value.is_empty() {
                value = options
                    .first()
                    .map_or_else(|| "false".into(), |o| o.0.clone())
            }
            let choice = Choice {
                id,
                label,
                options,
                value,
            };
            choice.accepts(&choice.value).then_some(choice)
        })
        .collect()
}

pub type Filter = (String, Vec<(u32, String)>);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub paths: Vec<PathBuf>,
    pub filter: Option<usize>,
    #[serde(default)]
    pub choices: Vec<String>,
}

/// JSON request written to the `--choose` child's stdin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    #[serde(default)]
    pub parent: Option<(String, bool)>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    #[serde(default)]
    pub current: Option<usize>,
    #[serde(default)]
    pub accept_label: Option<String>,
    /// Choose folders (open) or a destination folder (`save` + `files`).
    pub directory: bool,
    pub multiple: bool,
    pub save: bool,
    /// Suggested starting folder (absolute), if any.
    pub folder: Option<PathBuf>,
    /// Suggested file name for a single-file save.
    pub name: Option<String>,
    /// File names to save into the chosen folder (SaveFiles).
    pub files: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Open,
    Save,
    SaveFiles,
}

type Answer = (u32, HashMap<String, OwnedValue>);

/// Minimal one-shot channel so a worker thread can complete an async method.
#[derive(Default)]
struct Slot {
    value: Option<Answer>,
    waker: Option<Waker>,
}
#[derive(Clone, Default)]
struct Shot(Arc<Mutex<Slot>>);
impl Shot {
    fn send(&self, v: Answer) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.value = Some(v);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    }
}
impl Future for Shot {
    type Output = Answer;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Answer> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match s.value.take() {
            Some(v) => Poll::Ready(v),
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Shared between the running worker and the `Request.Close` handler.
#[derive(Default)]
struct Job {
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
}
impl Job {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(child) = self
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = child.kill();
        }
    }
}

struct Close(Arc<Job>);
#[interface(name = "org.freedesktop.impl.portal.Request")]
impl Close {
    fn close(&self) {
        self.0.cancel();
    }
}

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Slotted;
impl Slotted {
    fn take() -> Option<Self> {
        if ACTIVE.fetch_add(1, Ordering::SeqCst) < MAX_ACTIVE {
            Some(Self)
        } else {
            ACTIVE.fetch_sub(1, Ordering::SeqCst);
            None
        }
    }
}
impl Drop for Slotted {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Calls currently inside [`run`], valid or not.
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
/// When the backend last became idle; `None` until [`serve`] starts.
static IDLE_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

fn mark_idle() {
    *IDLE_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

/// Held for the whole of one call, so the server never exits under it.
struct Busy;
impl Busy {
    fn enter() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        // Stamp first: a poller that sees zero calls also sees this time.
        mark_idle();
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

fn expired(in_flight: usize, idle_since: Option<Instant>, now: Instant, limit: Duration) -> bool {
    in_flight == 0 && idle_since.is_some_and(|since| now.saturating_duration_since(since) >= limit)
}

fn idle_expired() -> bool {
    let since = *IDLE_SINCE.lock().unwrap_or_else(|e| e.into_inner());
    expired(
        IN_FLIGHT.load(Ordering::SeqCst),
        since,
        Instant::now(),
        IDLE_EXIT,
    )
}

struct Chooser;
#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Chooser {
    async fn open_file(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        handle: ObjectPath<'_>,
        _app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        run(conn, handle, Kind::Open, title, parent_window, options).await
    }
    async fn save_file(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        handle: ObjectPath<'_>,
        _app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        run(conn, handle, Kind::Save, title, parent_window, options).await
    }
    async fn save_files(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        handle: ObjectPath<'_>,
        _app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        run(conn, handle, Kind::SaveFiles, title, parent_window, options).await
    }
}

fn fail() -> Answer {
    (2, HashMap::new())
}

async fn run(
    conn: &zbus::Connection,
    handle: ObjectPath<'_>,
    kind: Kind,
    title: String,
    parent_window: String,
    options: HashMap<String, OwnedValue>,
) -> Answer {
    let _busy = Busy::enter();
    if !handle.as_str().starts_with(REQUESTS) {
        return fail();
    }
    let Some(mut request) = build_request(kind, &title, &options) else {
        return fail();
    };
    let modal = options
        .get("modal")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(true);
    if !parent_window.is_empty()
        && parent_window.len() <= 4096
        && !parent_window.chars().any(char::is_control)
    {
        request.parent = Some((parent_window, modal));
    }
    let Some(slot) = Slotted::take() else {
        return fail();
    };
    let job = Arc::new(Job::default());
    let objects = conn.object_server();
    if !matches!(
        objects.at(handle.clone(), Close(job.clone())).await,
        Ok(true)
    ) {
        return fail();
    }
    let shot = Shot::default();
    let worker = shot.clone();
    let worker_job = job.clone();
    let spawned = thread::Builder::new()
        .name("knave-files-chooser".into())
        .spawn(move || {
            let _slot = slot;
            worker.send(work(&worker_job, kind, &request));
        });
    let answer = if spawned.is_ok() { shot.await } else { fail() };
    let _ = objects.remove::<Close, _>(handle).await;
    answer
}

fn work(job: &Job, kind: Kind, request: &Request) -> Answer {
    let selected = match choose(job, request) {
        Ok(Some(paths)) => paths,
        Ok(None) => return (1, HashMap::new()),
        Err(_) => return fail(),
    };
    if job.cancelled.load(Ordering::SeqCst) {
        return (1, HashMap::new());
    }
    match finish(kind, request, selected.paths) {
        Some(paths) => {
            let uris: Vec<String> = paths.iter().map(|p| uri(p)).collect();
            let mut results = HashMap::new();
            match Value::from(uris).try_to_owned() {
                Ok(v) => results.insert("uris".to_owned(), v),
                Err(_) => return fail(),
            };
            if let Some(index) = selected.filter {
                let Some(filter) = request.filters.get(index) else {
                    return fail();
                };
                let Ok(value) = Value::from(filter.clone()).try_to_owned() else {
                    return fail();
                };
                results.insert("current_filter".into(), value);
            }
            if selected.choices.len() != request.choices.len() {
                return fail();
            }
            if !request.choices.is_empty() {
                let mut pairs = Vec::new();
                for (choice, value) in request.choices.iter().zip(selected.choices) {
                    if !choice.accepts(&value) {
                        return fail();
                    }
                    pairs.push((choice.id.clone(), value));
                }
                let Ok(value) = Value::from(pairs).try_to_owned() else {
                    return fail();
                };
                results.insert("choices".into(), value);
            }
            (0, results)
        }
        None => fail(),
    }
}

/// Runs the child and returns `Ok(None)` on cancellation or an empty selection.
fn choose(job: &Job, request: &Request) -> Result<Option<Selection>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let input = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("--choose")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    *job.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    if job.cancelled.load(Ordering::SeqCst) {
        job.cancel();
    }
    let writer = thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&input);
        }
    });
    let reader = thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(stdout) = stdout {
            let mut limited = stdout.take(MAX_OUTPUT + 1);
            let _ = limited.read_to_end(&mut out);
        }
        out
    });
    let status = loop {
        let polled = {
            let mut guard = job.child.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_mut() {
                Some(c) => c.try_wait(),
                None => break None,
            }
        };
        match polled {
            Ok(Some(status)) => break Some(status),
            Ok(None) => thread::sleep(POLL),
            Err(e) => {
                job.cancel();
                return Err(e.to_string());
            }
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    if job.cancelled.load(Ordering::SeqCst) {
        return Ok(None);
    }
    if !status.is_some_and(|s| s.success()) {
        return Err("chooser exited unsuccessfully".into());
    }
    parse(&out)
}

fn parse(out: &[u8]) -> Result<Option<Selection>, String> {
    if out.len() as u64 > MAX_OUTPUT {
        return Err("chooser output too large".into());
    }
    if out.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let list: Selection = serde_json::from_slice(out).map_err(|e| e.to_string())?;
    if list.paths.len() > MAX_FILES {
        return Err("too many paths".into());
    }
    Ok((!list.paths.is_empty()).then_some(list))
}

/// Validates the child's answer for this request kind and returns final paths.
fn finish(kind: Kind, request: &Request, selected: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
    let selected: Vec<PathBuf> = selected.iter().map(|p| clean(p)).collect::<Option<_>>()?;
    let unique: HashSet<&PathBuf> = selected.iter().collect();
    if unique.len() != selected.len() {
        return None;
    }
    match kind {
        Kind::Open => {
            if selected.is_empty() || (!request.multiple && selected.len() != 1) {
                return None;
            }
            for p in &selected {
                let m = fs::metadata(p).ok()?;
                if m.is_dir() != request.directory {
                    return None;
                }
            }
            Some(selected)
        }
        Kind::Save => {
            let [path] = <[PathBuf; 1]>::try_from(selected).ok()?;
            let name = path.file_name()?;
            if !safe_name(name) || !fs::metadata(path.parent()?).ok()?.is_dir() {
                return None;
            }
            match fs::metadata(&path) {
                Ok(m) if m.is_dir() => return None,
                Ok(_) | Err(_) => {}
            }
            Some(vec![path])
        }
        Kind::SaveFiles => {
            let [folder] = <[PathBuf; 1]>::try_from(selected).ok()?;
            if !fs::metadata(&folder).ok()?.is_dir() || request.files.is_empty() {
                return None;
            }
            let mut taken = HashSet::new();
            let mut out = Vec::with_capacity(request.files.len());
            for name in &request.files {
                if !safe_name(OsStr::new(name)) {
                    return None;
                }
                out.push(unique_path(&folder, name, &mut taken)?);
            }
            Some(out)
        }
    }
}

fn unique_path(folder: &Path, name: &str, taken: &mut HashSet<OsString>) -> Option<PathBuf> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 0..1000u32 {
        let candidate = if n == 0 {
            name.to_owned()
        } else {
            format!("{stem} ({n}){ext}")
        };
        if !safe_name(OsStr::new(&candidate)) {
            return None;
        }
        let path = folder.join(&candidate);
        if !taken.contains(path.as_os_str()) && path.symlink_metadata().is_err() {
            taken.insert(path.as_os_str().to_owned());
            return Some(path);
        }
    }
    None
}

/// Absolute, `..`-free, NUL-free; lexically normalised (`.`, `//`, trailing `/`).
fn clean(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
        return None;
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir | Component::Prefix(_) => return None,
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// A single plain file name: no separators, NULs, controls, `.`/`..`, > 255 bytes.
fn safe_name(name: &OsStr) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= MAX_NAME
        && b != b"."
        && b != b".."
        && !b.iter().any(|&c| c == b'/' || c < 0x20 || c == 0x7f)
}

fn uri(path: &Path) -> String {
    format!(
        "file://{}",
        percent_encode(path.as_os_str().as_bytes(), ESCAPE)
    )
}

fn bytes(options: &HashMap<String, OwnedValue>, key: &str) -> Option<Vec<u8>> {
    let v: Vec<u8> = options.get(key)?.try_clone().ok()?.try_into().ok()?;
    Some(v.strip_suffix(&[0]).map_or(v.clone(), <[u8]>::to_vec))
}

fn flag(options: &HashMap<String, OwnedValue>, key: &str) -> bool {
    options
        .get(key)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

fn text(options: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    options
        .get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_owned)
}

/// Builds the child request; `None` (fail closed) when any name is unsafe.
fn build_request(
    kind: Kind,
    title: &str,
    options: &HashMap<String, OwnedValue>,
) -> Option<Request> {
    let mut request = Request {
        title: title
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TITLE)
            .collect(),
        save: kind != Kind::Open,
        ..Request::default()
    };
    // The folder is only a hint: ignore it unless it is a clean absolute path.
    request.folder = bytes(options, "current_folder")
        .map(|b| PathBuf::from(OsString::from_vec(b)))
        .and_then(|p| clean(&p));
    match kind {
        Kind::Open => {
            request.multiple = flag(options, "multiple");
            request.directory = flag(options, "directory");
        }
        Kind::Save => {
            let mut name = text(options, "current_name");
            if let Some(file) = bytes(options, "current_file")
                .map(|b| PathBuf::from(OsString::from_vec(b)))
                .and_then(|p| clean(&p))
            {
                if request.folder.is_none() {
                    request.folder = file.parent().map(Path::to_path_buf);
                }
                if name.is_none() {
                    name = file.file_name().and_then(OsStr::to_str).map(str::to_owned);
                }
            }
            if name.as_deref().is_some_and(|n| !safe_name(OsStr::new(n))) {
                return None;
            }
            request.name = name;
        }
        Kind::SaveFiles => {
            request.directory = true;
            let v = options.get("files")?.try_clone().ok()?;
            let raw: Vec<Vec<u8>> = v.try_into().ok()?;
            if raw.is_empty() || raw.len() > MAX_FILES {
                return None;
            }
            for item in raw {
                let item = item.strip_suffix(&[0]).unwrap_or(&item);
                let name = std::str::from_utf8(item).ok()?;
                if !safe_name(OsStr::new(name)) {
                    return None;
                }
                request.files.push(name.to_owned());
            }
        }
    }
    if let Some(raw) = options.get("choices") {
        request.choices = choices(raw.try_clone().ok()?.try_into().ok()?)?;
    }
    request.accept_label = text(options, "accept_label")
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect::<String>()
                .replace("__", "\0")
                .replace('_', "")
                .replace('\0', "_")
        })
        .filter(|s| !s.is_empty());
    if !request.directory {
        if let Some(filters) = options.get("filters") {
            request.filters = filters.try_clone().ok()?.try_into().ok()?;
        }
        if let Some(value) = options.get("current_filter") {
            let filter: Filter = value.try_clone().ok()?.try_into().ok()?;
            if request.filters.is_empty() {
                request.filters.push(filter.clone())
            }
            request.current = request.filters.iter().position(|f| *f == filter);
        }
        if request.filters.len() > 128
            || request.filters.iter().any(|(name, rules)| {
                name.len() > 512
                    || rules.len() > 256
                    || rules.iter().any(|(kind, v)| *kind > 1 || v.len() > 512)
            })
        {
            return None;
        }
        if !request.filters.is_empty() {
            request.current.get_or_insert(0);
        }
    }
    Some(request)
}

/// Serves the portal backend on the session bus until it has been idle for
/// [`IDLE_EXIT`], then gives the name back to the bus and returns.
pub fn serve() -> knave_app::AppResult {
    let connection = Builder::session()?
        .serve_at(PATH, Chooser)?
        .name(NAME)?
        .build()?;
    mark_idle();
    while !idle_expired() {
        thread::sleep(IDLE_POLL);
    }
    // From here the bus activates a new server for new calls. Finish the calls
    // already routed to this one before exiting.
    connection.release_name(NAME)?;
    thread::sleep(RELEASE_GRACE);
    while IN_FLIGHT.load(Ordering::SeqCst) != 0 {
        thread::sleep(IDLE_POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(items: Vec<(&str, Value<'_>)>) -> HashMap<String, OwnedValue> {
        items
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.try_to_owned().unwrap()))
            .collect()
    }

    #[test]
    fn idle_exit() {
        let start = Instant::now();
        let limit = Duration::from_secs(60);
        let later = start + limit;
        assert!(!expired(0, None, later, limit), "not serving yet");
        assert!(!expired(0, Some(start), start, limit), "just went idle");
        assert!(!expired(
            0,
            Some(start),
            later - Duration::from_millis(1),
            limit
        ));
        assert!(expired(0, Some(start), later, limit));
        assert!(!expired(1, Some(start), later, limit), "dialog still open");
        assert!(!expired(0, Some(later), start, limit), "clock behind stamp");
    }

    #[test]
    fn names() {
        for bad in ["", ".", "..", "a/b", "a\0b", "a\nb", &"x".repeat(256)] {
            assert!(!safe_name(OsStr::new(bad)), "{bad:?}");
        }
        for ok in ["a", ".hidden", "a b.txt", "..x", &"x".repeat(255)] {
            assert!(safe_name(OsStr::new(ok)), "{ok:?}");
        }
    }

    #[test]
    fn clean_paths() {
        assert_eq!(clean(Path::new("/a//b/./c/")), Some("/a/b/c".into()));
        assert_eq!(clean(Path::new("/a/../b")), None);
        assert_eq!(clean(Path::new("a/b")), None);
        assert_eq!(clean(Path::new("")), None);
    }

    #[test]
    fn uris() {
        assert_eq!(
            uri(Path::new("/tmp/a b#é.txt")),
            "file:///tmp/a%20b%23%C3%A9.txt"
        );
    }

    #[test]
    fn parsing() {
        assert_eq!(parse(b"").unwrap(), None);
        assert_eq!(parse(br#"{"paths":[]}"#).unwrap(), None);
        assert_eq!(
            parse(br#"{"paths":["/a","/b"]}"#)
                .unwrap()
                .unwrap()
                .paths
                .len(),
            2
        );
        assert!(parse(b"{").is_err());
        assert!(parse(br#"[1]"#).is_err());
    }

    #[test]
    fn open_validation() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, b"").unwrap();
        let mut r = Request::default();
        assert!(finish(Kind::Open, &r, vec![file.clone()]).is_some());
        assert!(finish(Kind::Open, &r, vec![dir.path().into()]).is_none());
        assert!(finish(Kind::Open, &r, vec![dir.path().join("missing")]).is_none());
        assert!(finish(Kind::Open, &r, vec![file.clone(), dir.path().join("g")]).is_none());
        assert!(finish(Kind::Open, &r, vec![file.clone(), file.clone()]).is_none());
        assert!(finish(Kind::Open, &r, vec!["relative".into()]).is_none());
        assert!(finish(Kind::Open, &r, vec![dir.path().join("../f")]).is_none());
        r.directory = true;
        assert!(finish(Kind::Open, &r, vec![dir.path().into()]).is_some());
        assert!(finish(Kind::Open, &r, vec![file]).is_none());
    }

    #[test]
    fn save_validation() {
        let dir = tempfile::tempdir().unwrap();
        let r = Request::default();
        let target = dir.path().join("new.txt");
        assert_eq!(
            finish(Kind::Save, &r, vec![target.clone()]),
            Some(vec![target])
        );
        assert!(finish(Kind::Save, &r, vec![dir.path().into()]).is_none());
        assert!(finish(Kind::Save, &r, vec![dir.path().join("no/dir/x")]).is_none());
        assert!(
            finish(
                Kind::Save,
                &r,
                vec![dir.path().join("a"), dir.path().join("b")]
            )
            .is_none()
        );
    }

    #[test]
    fn save_files_unique() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), b"").unwrap();
        let r = Request {
            files: vec!["a.txt".into(), "a.txt".into(), "b".into()],
            ..Request::default()
        };
        let got = finish(Kind::SaveFiles, &r, vec![dir.path().into()]).unwrap();
        let names: Vec<_> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["a (1).txt", "a (2).txt", "b"]);
        let bad = Request {
            files: vec!["../x".into()],
            ..Request::default()
        };
        assert!(finish(Kind::SaveFiles, &bad, vec![dir.path().into()]).is_none());
    }

    #[test]
    fn request_building() {
        let o = opts(vec![
            ("multiple", true.into()),
            ("current_folder", Value::from(b"/tmp\0".to_vec())),
        ]);
        let r = build_request(Kind::Open, "T\n", &o).unwrap();
        assert!(r.multiple && !r.save && r.title == "T");
        assert_eq!(r.folder, Some("/tmp".into()));
        let o = opts(vec![("current_name", "../evil".into())]);
        assert!(build_request(Kind::Save, "t", &o).is_none());
        let o = opts(vec![
            ("current_name", "ok.txt".into()),
            ("current_folder", Value::from(b"rel\0".to_vec())),
        ]);
        let r = build_request(Kind::Save, "t", &o).unwrap();
        assert!(r.save && r.name.as_deref() == Some("ok.txt") && r.folder.is_none());
        let files = Value::from(vec![b"a.txt\0".to_vec(), b"b\0".to_vec()]);
        let r = build_request(Kind::SaveFiles, "t", &opts(vec![("files", files)])).unwrap();
        assert!(r.save && r.directory && r.files == ["a.txt", "b"]);
        let files = Value::from(vec![b"a/b\0".to_vec()]);
        assert!(build_request(Kind::SaveFiles, "t", &opts(vec![("files", files)])).is_none());
        assert!(build_request(Kind::SaveFiles, "t", &HashMap::new()).is_none());
    }
}

#[test]
fn choice_validation() {
    let flag = ("enabled".into(), "Enable".into(), vec![], String::new());
    let menu = (
        "format".into(),
        "Format".into(),
        vec![("csv".into(), "CSV".into()), ("xml".into(), "XML".into())],
        "xml".into(),
    );
    let parsed = choices(vec![flag.clone(), menu.clone()]).unwrap();
    assert_eq!(parsed[0].value, "false");
    assert!(parsed[0].accepts("true"));
    assert!(!parsed[0].accepts("yes"));
    assert!(parsed[1].accepts("csv"));
    assert!(!parsed[1].accepts("other"));
    assert!(choices(vec![flag.clone(), flag]).is_none());
    let mut invalid = menu;
    invalid.3 = "unknown".into();
    assert!(choices(vec![invalid]).is_none());
}
