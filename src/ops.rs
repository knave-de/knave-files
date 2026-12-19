use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
type Result<T> = io::Result<T>;

pub fn child(dir: &Path, name: &str) -> Result<PathBuf> {
    if Path::new(name).file_name() != Some(name.as_ref()) || name.is_empty() {
        return Err(io::Error::other("Enter one filename"));
    }
    Ok(dir.join(name))
}
pub(crate) fn rename(a: &Path, b: &Path) -> Result<()> {
    renameat_with(CWD, a, CWD, b, RenameFlags::NOREPLACE)?;
    Ok(())
}
#[derive(Default)]
pub struct Progress {
    pub cancelled: AtomicBool,
    pub wake: Option<knave_app::WakeHandle>,
    pub item: std::sync::atomic::AtomicUsize,
    pub total: std::sync::atomic::AtomicUsize,
    pub bytes: std::sync::atomic::AtomicU64,
    pub last: std::sync::Mutex<Option<std::time::Instant>>,
}

impl Progress {
    // Keep chunk writes cheap and limit progress redraws to ten per second.
    fn notify(&self) {
        let Some(wake) = &self.wake else { return };
        let mut last = self.last.lock().unwrap();
        if last.is_none_or(|t| t.elapsed().as_millis() >= 100) {
            *last = Some(std::time::Instant::now());
            wake.wake();
        }
    }
}

// A second copy can select an ancestor of an active staging area.
// A lock distinguishes a live stage from a user directory with a similar name.
fn check_stage(path: &Path) -> Result<()> {
    if path
        .file_name()
        .is_some_and(|n| n.as_bytes().starts_with(b".knave-copy-"))
    {
        let dir = File::open(path)?;
        match dir.try_lock_shared() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(other(
                    "Another copy is writing inside this folder. Retry when it finishes.",
                ));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
    Ok(())
}
struct Stage {
    dir: tempfile::TempDir,
    _guard: File,
}
impl Stage {
    fn path(&self) -> &Path {
        self.dir.path()
    }
}
fn copy_tree(a: &Path, b: &Path, progress: &Progress) -> Result<()> {
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::other("Cancelled"));
    }
    let m = a.symlink_metadata()?;
    if m.is_symlink() {
        return symlink(fs::read_link(a)?, b);
    }
    if m.is_dir() {
        check_stage(a)?;
        fs::create_dir(b)?;
        for e in fs::read_dir(a)? {
            let e = e?;
            copy_tree(&e.path(), &b.join(e.file_name()), progress)?
        }
        File::open(b)?.sync_all()?;
    } else if m.is_file() {
        let mut input = OpenOptions::new()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(a)?;
        let mut out = File::create_new(b)?;
        let mut buf = vec![0; 262144];
        loop {
            if progress.cancelled.load(Ordering::Relaxed) {
                return Err(io::Error::other("Cancelled"));
            }
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
            progress.notify();
        }
        out.set_modified(m.modified()?)?;
        out.sync_all()?;
    } else {
        return Err(io::Error::other("Cannot copy a special file"));
    }
    fs::set_permissions(b, fs::Permissions::from_mode(m.mode() & 0o777))
}
fn other(msg: impl Into<String>) -> io::Error {
    io::Error::other(msg.into())
}
fn remove_any(p: &Path) -> Result<()> {
    if p.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}
struct Fnv(u64);
impl Fnv {
    fn put(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
    fn num(&mut self, n: i64) {
        self.put(&n.to_le_bytes())
    }
}
fn digest_into(h: &mut Fnv, p: &Path, root: bool) -> Result<()> {
    let m = p.symlink_metadata()?;
    h.num(m.dev() as i64);
    h.num(m.ino() as i64);
    h.num(m.mode() as i64);
    if m.is_symlink() {
        h.put(b"l");
        h.put(fs::read_link(p)?.as_os_str().as_bytes());
    } else if m.is_dir() {
        check_stage(p)?;
        h.put(b"d");
        let mut names = fs::read_dir(p)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<Vec<_>>>()?;
        names.sort();
        h.num(names.len() as i64);
        for name in names {
            h.num(name.len() as i64);
            h.put(name.as_bytes());
            digest_into(h, &p.join(name), false)?;
        }
        return Ok(());
    } else if m.is_file() {
        h.put(b"f");
        h.num(m.mtime());
        h.num(m.mtime_nsec());
        h.num(m.len() as i64);
    } else {
        return Err(other("Cannot track a special file"));
    }
    if !root {
        // Renaming the root changes only its own ctime. Everything below keeps it.
        h.num(m.ctime());
        h.num(m.ctime_nsec());
    }
    Ok(())
}
/// Fingerprint of a whole tree (identity, type, mode, names, size, times, link targets).
/// Without following symlinks. Independent of where the root lives.
fn tree_digest(p: &Path) -> Result<u64> {
    let mut h = Fnv(0xcbf29ce484222325);
    digest_into(&mut h, p, true)?;
    Ok(h.0)
}
fn same_bytes(a: &Path, b: &Path, progress: &Progress) -> Result<bool> {
    let open = |p: &Path| {
        OpenOptions::new()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(p)
    };
    let (mut x, mut y) = (open(a)?, open(b)?);
    let (mut bx, mut by) = (vec![0; 65536], vec![0; 65536]);
    loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(other("Cancelled"));
        }
        let n = x.read(&mut bx)?;
        if n == 0 {
            return Ok(y.read(&mut by)? == 0);
        }
        if y.read_exact(&mut by[..n]).is_err() {
            return Ok(false);
        }
        if bx[..n] != by[..n] {
            return Ok(false);
        }
    }
}
/// Check that `b` holds the same names, types, link targets, sizes and bytes as `a`.
fn verify_copy(a: &Path, b: &Path, progress: &Progress) -> Result<()> {
    let bad = || other(format!("Copy differs from source at {}", b.display()));
    let (ma, mb) = (a.symlink_metadata()?, b.symlink_metadata()?);
    if ma.file_type() != mb.file_type() {
        return Err(bad());
    }
    if ma.is_symlink() {
        if fs::read_link(a)? != fs::read_link(b)? {
            return Err(bad());
        }
    } else if ma.is_dir() {
        let list = |p: &Path| -> Result<Vec<_>> {
            let mut v = fs::read_dir(p)?
                .map(|e| e.map(|e| e.file_name()))
                .collect::<Result<Vec<_>>>()?;
            v.sort();
            Ok(v)
        };
        let names = list(a)?;
        if names != list(b)? {
            return Err(bad());
        }
        for n in names {
            verify_copy(&a.join(&n), &b.join(&n), progress)?
        }
    } else if ma.len() != mb.len() || !same_bytes(a, b, progress)? {
        return Err(bad());
    }
    Ok(())
}
/// Copy through a hidden staging directory next to the destination and publish it with
/// a no-clobber rename. With `verify` the staged copy is compared with the source and the
/// source must not change meanwhile; its fingerprint is returned for later cleanup.
fn prepare_copy(
    a: &Path,
    b: &Path,
    progress: &Progress,
    verify: bool,
) -> Result<(Stage, Option<u64>)> {
    let parent = b
        .parent()
        .ok_or_else(|| io::Error::other("Invalid destination"))?;
    if a.symlink_metadata().is_ok_and(|m| m.is_dir())
        && parent.canonicalize()?.starts_with(a.canonicalize()?)
    {
        return Err(io::Error::other("Destination is inside source"));
    }
    let before = if verify { Some(tree_digest(a)?) } else { None };
    let stage = tempfile::Builder::new()
        .prefix(".knave-copy-")
        .tempdir_in(parent)?;
    let guard = File::open(stage.path())?;
    guard.try_lock().map_err(io::Error::from)?;
    let stage = Stage {
        dir: stage,
        _guard: guard,
    };
    let tmp = stage.path().join("item");
    copy_tree(a, &tmp, progress)?;
    if let Some(before) = before {
        verify_copy(a, &tmp, progress)?;
        if tree_digest(a)? != before {
            return Err(other("Source changed during copy"));
        }
    }
    Ok((stage, before))
}
fn publish(stage: &Stage, b: &Path, progress: &Progress) -> Result<()> {
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err(other("Cancelled"));
    }
    rename(&stage.path().join("item"), b)?;
    File::open(b.parent().ok_or_else(|| other("Missing parent"))?)?.sync_all()
}
fn stage_copy(a: &Path, b: &Path, progress: &Progress, verify: bool) -> Result<Option<u64>> {
    let (stage, before) = prepare_copy(a, b, progress, verify)?;
    publish(&stage, b, progress)?;
    Ok(before)
}
fn duplicate(a: &Path, b: &Path, progress: &Progress) -> Result<()> {
    stage_copy(a, b, progress, false).map(drop)
}
/// Remove `p` only if it still matches `expected`. It is first renamed into a sibling
/// quarantine so the check and the deletion see the same content; a mismatch restores it.
fn retire(p: &Path, expected: u64) -> Result<()> {
    let parent = p.parent().ok_or_else(|| io::Error::other("Invalid path"))?;
    let stage = tempfile::Builder::new()
        .prefix(".knave-retire-")
        .tempdir_in(parent)?;
    let item = stage.path().join("item");
    rename(p, &item)?;
    if tree_digest(&item).is_ok_and(|d| d == expected) {
        return remove_any(&item).map_err(|e| {
            let kept = stage.keep();
            other(format!("Cleanup incomplete in {}: {e}", kept.display()))
        });
    }
    match rename(&item, p) {
        Ok(()) => Err(other("File changed since operation")),
        Err(e) => {
            let kept = stage.keep();
            Err(other(format!(
                "File changed since operation; kept in {}: {e}",
                kept.display()
            )))
        }
    }
}
/// Copy, verify and publish across filesystems, then retire the source only if untouched.
fn transfer(a: &Path, b: &Path, progress: &Progress) -> Result<()> {
    let digest = stage_copy(a, b, progress, true)?.unwrap();
    retire(a, digest).map_err(|e| other(format!("Copied, source retained for safety: {e}")))
}
/// Rename, or transfer when the paths are on different filesystems. Reports whether it crossed.
fn relocate(a: &Path, b: &Path, progress: &Progress) -> Result<bool> {
    match rename(a, b) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            transfer(a, b, progress).map(|_| true)
        }
        r => r.map(|_| false),
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Op {
    Replace(PathBuf, PathBuf, bool, (u64, u64, i64, i64)),
    RemoveEmpty(PathBuf, u64, u64, u32),
    Move(PathBuf, PathBuf),
    Copy(PathBuf, PathBuf),
    Create(PathBuf, bool),
    Trash(PathBuf),
    Restore(PathBuf, String),
    Delete(PathBuf),
    Link(PathBuf, PathBuf),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Stamp(u64, u64, i64, i64, u64, #[serde(default)] Option<u64>);
fn stamp(p: &Path) -> Result<Stamp> {
    let m = p.symlink_metadata()?;
    Ok(Stamp(
        m.dev(),
        m.ino(),
        m.mtime(),
        m.mtime_nsec(),
        m.len(),
        None,
    ))
}
/// A stamp that also fingerprints everything below `p`.
fn stamp_full(p: &Path) -> Result<Stamp> {
    let mut s = stamp(p)?;
    s.5 = Some(tree_digest(p)?);
    Ok(s)
}
/// Does `p` still look exactly as recorded? Deep check only if one was recorded.
fn fresh(p: &Path, saved: &Stamp) -> Result<bool> {
    let now = if saved.5.is_some() {
        stamp_full(p)
    } else {
        stamp(p)
    };
    Ok(now? == *saved)
}
fn restore_matching(path: &Path, expected: &Stamp) -> Result<()> {
    // GIO may allocate a different Trash URI after every redo. The path alone
    // cannot distinguish several deleted versions of the same file.
    for (uri, original) in crate::desktop::trash_entries()? {
        if original == path
            && let Ok(stored) = crate::desktop::trash_target(&uri)
            && fresh(&stored, expected).unwrap_or(false)
        {
            if path.symlink_metadata().is_ok() {
                return Err(other(format!(
                    "Restore destination exists: {}",
                    path.display()
                )));
            }
            return crate::desktop::restore(&uri, path);
        }
    }
    Err(other(format!(
        "Trash item missing or changed: {}",
        path.display()
    )))
}
fn record(op: &Op, crossed: bool) -> Result<Stamp> {
    match op {
        Op::Copy(_, p) | Op::Restore(p, _) => stamp_full(p),
        Op::Move(_, p) if crossed => stamp_full(p),
        _ => stamp(op.dest()),
    }
}
impl Op {
    pub fn conflicts(&self) -> bool {
        self.dest().symlink_metadata().is_ok()
    }
    pub fn keep_both(&mut self) -> Result<()> {
        if !self.conflicts() {
            return Ok(());
        }
        let (Self::Move(_, p) | Self::Copy(_, p) | Self::Link(_, p)) = self else {
            return Err(io::Error::other("Unsupported conflict"));
        };
        let filename = p
            .file_name()
            .ok_or_else(|| io::Error::other("Invalid name"))?;
        for i in 2..10000 {
            let mut next = std::ffi::OsString::from(format!("({i}) "));
            next.push(filename);
            let candidate = p.with_file_name(next);
            if candidate
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                *p = candidate;
                return Ok(());
            }
        }
        Err(io::Error::other("Cannot find an available name"))
    }

    fn dest(&self) -> &Path {
        match self {
            Self::Replace(_, p, ..)
            | Self::RemoveEmpty(p, ..)
            | Self::Move(_, p)
            | Self::Copy(_, p)
            | Self::Create(p, _)
            | Self::Link(_, p)
            | Self::Restore(p, _)
            | Self::Trash(p)
            | Self::Delete(p) => p,
        }
    }
    /// Perform the operation. Returns whether data crossed filesystems.
    fn apply(&self, progress: &Progress) -> Result<bool> {
        match self {
            Self::RemoveEmpty(p, dev, ino, _) => {
                let m = p.symlink_metadata()?;
                if !m.is_dir() || (m.dev(), m.ino()) != (*dev, *ino) {
                    return Err(other("Source directory changed"));
                }
                fs::remove_dir(p).map(|_| false)
            }
            Self::Replace(a, b, moving, expected) => {
                let target = b.symlink_metadata()?;
                let source = a.symlink_metadata()?;
                if !target.is_file()
                    || !source.is_file()
                    || (source.dev(), source.ino()) == (target.dev(), target.ino())
                    || (
                        target.dev(),
                        target.ino(),
                        target.ctime(),
                        target.ctime_nsec(),
                    ) != *expected
                {
                    return Err(other("Replacement destination changed"));
                }
                let parent = b.parent().ok_or_else(|| other("Invalid destination"))?;
                let temp = tempfile::Builder::new()
                    .prefix(".knave-replace-")
                    .tempdir_in(parent)?;
                let item = temp.path().join("new");
                let before = tree_digest(a)?;
                copy_tree(a, &item, progress)?;
                verify_copy(a, &item, progress)?;
                let old = tree_digest(b)?;
                let m = b.symlink_metadata()?;
                if (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()) != *expected
                    || tree_digest(a)? != before
                    || progress.cancelled.load(Ordering::Relaxed)
                {
                    return Err(other("Replacement cancelled or files changed"));
                }
                // Never let a temporary-directory destructor delete displaced data on error.
                let exchange = || renameat_with(CWD, &item, CWD, b, RenameFlags::EXCHANGE);
                exchange()?;
                let held = temp.keep();
                if !tree_digest(&item).is_ok_and(|d| d == old) {
                    if exchange().is_err() {
                        return Err(other(format!(
                            "Replacement failed. Original retained in {}",
                            held.display()
                        )));
                    }
                    return Err(other(format!(
                        "Destination changed. Staged copy retained in {}",
                        held.display()
                    )));
                }
                File::open(parent)?.sync_all()?;
                fs::remove_file(&item)?;
                fs::remove_dir(held)?;
                if *moving {
                    retire(a, before)?
                }
                Ok(false)
            }
            Self::Move(a, b) => relocate(a, b, progress),
            Self::Copy(a, b) => duplicate(a, b, progress).map(|_| false),
            Self::Link(a, b) => symlink(a, b).map(|_| false),
            Self::Create(p, true) => fs::create_dir(p).map(|_| false),
            Self::Create(p, false) => File::create_new(p).map(|_| false),
            Self::Restore(original, uri) => {
                if !crate::desktop::trash_entries()?
                    .iter()
                    .any(|(u, p)| u == uri && p == original)
                {
                    return Err(other("Trash item changed. Refresh Trash and try again."));
                }
                if original.symlink_metadata().is_ok() {
                    return Err(other("Restore destination already exists"));
                }
                crate::desktop::restore(uri, original).map(|_| false)
            }
            Self::Trash(p) => {
                let r = Command::new("gio").args(["trash", "--"]).arg(p).output()?;
                if r.status.success() {
                    Ok(false)
                } else {
                    Err(io::Error::other(
                        String::from_utf8_lossy(&r.stderr).into_owned(),
                    ))
                }
            }
            Self::Delete(p) => remove_any(p).map(|_| false),
        }
    }
}
#[derive(Serialize, Deserialize, Default)]
struct History {
    #[serde(default)]
    pending: Option<Op>,
    current: u64,
    next: u64,
    nodes: Vec<Node>,
}
#[derive(Serialize, Deserialize)]
struct Node {
    #[serde(default)]
    applied: Option<usize>,
    id: u64,
    parent: u64,
    #[serde(default)]
    time: u64,
    steps: Vec<(Op, Option<Stamp>)>,
    /// Source state of each copy when it ran, so a redo can tell if the source moved on.
    #[serde(default)]
    origins: Vec<Option<Stamp>>,
}
pub enum Job {
    Desktop(crate::desktop::Place),
    Run(Vec<Op>),
    Undo,
    Redo,
    Branch(u64),
}
impl History {
    fn node(&self, id: u64) -> Result<&Node> {
        self.nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| io::Error::other("History state no longer available"))
    }
    fn ancestry(&self, mut id: u64) -> Result<Vec<u64>> {
        let mut path = Vec::new();
        while id != 0 {
            if path.contains(&id) {
                return Err(io::Error::other("Cycle in history"));
            }
            path.push(id);
            id = self.node(id)?.parent;
        }
        path.reverse();
        Ok(path)
    }
    fn partial(&self) -> bool {
        self.node(self.current)
            .is_ok_and(|n| n.applied.is_some_and(|k| k > 0 && k < n.steps.len()))
    }
    // Plan the entire route before any filesystem changes. Each edge is
    // (node id, undo). The shared prefix ends at the common ancestor.
    fn route(&self, target: u64) -> Result<Vec<(u64, bool)>> {
        let from = self.ancestry(self.current)?;
        let to = self.ancestry(target)?;
        let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let mut route: Vec<_> = from[shared..].iter().rev().map(|id| (*id, true)).collect();
        if shared == from.len() && self.partial() {
            route.push((self.current, false))
        }
        route.extend(to[shared..].iter().map(|id| (*id, false)));
        for &(id, _) in &route {
            if self.node(id)?.steps.iter().any(|(_, s)| s.is_none()) {
                return Err(io::Error::other(format!(
                    "Cannot cross irreversible operation #{id}"
                )));
            }
        }
        Ok(route)
    }
}
/// How a history state relates to where the user is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The state the files are in.
    Current,
    /// The current state was interrupted part-way; choosing it finishes the job.
    Resume,
    /// A route to it exists and every step on the way can be reversed.
    Reachable,
    /// No safe route leads here from the current state.
    Locked,
    /// The state itself holds a step that cannot be reversed.
    Boundary,
}
/// One state of the undo history, with everything a view needs and nothing preformatted
/// beyond short labels.
#[derive(Clone, Debug)]
pub struct StateNode {
    pub id: u64,
    pub parent: u64,
    /// Short verb of the first step ("Trash"); empty for the starting state.
    pub verb: &'static str,
    /// File name the first step acted on.
    pub file: String,
    /// First step as "Move a → b", for sentences.
    pub summary: String,
    pub steps: usize,
    /// Seconds since the Unix epoch; zero for the starting state.
    pub time: u64,
    pub reach: Reach,
    /// Every step with its full paths.
    pub details: Vec<String>,
}
impl StateNode {
    /// Row text: verb and file, with how many more steps the state holds.
    pub fn label(&self) -> String {
        if self.id == 0 {
            return "Starting state".into();
        }
        let more = match self.steps {
            0 | 1 => String::new(),
            n => format!(" +{} more", n - 1),
        };
        format!("{} {}{more}", self.verb, self.file)
    }
    /// The state as it reads in a sentence, e.g. "Trash a.pdf +2 more".
    pub fn sentence(&self) -> String {
        match self.steps {
            0 => "Starting state".into(),
            1 => self.summary.clone(),
            n => format!("{} +{} more", self.summary, n - 1),
        }
    }
}
/// The whole undo history in display order: the starting state first, then every
/// state after its parent, siblings in the order they were made.
#[derive(Clone, Debug, Default)]
pub struct HistoryTree {
    pub nodes: Vec<StateNode>,
    pub current: u64,
    /// The current state was interrupted part-way through its steps.
    pub partial: bool,
}
impl HistoryTree {
    pub fn get(&self, id: u64) -> Option<&StateNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
}
/// The undo history stored in `dir`, as a tree. Empty when nothing has been done yet.
pub fn history_tree(dir: &Path) -> Result<HistoryTree> {
    let h: History = match fs::read(dir.join("history.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HistoryTree::default()),
        Err(e) => return Err(e),
    };
    h.tree()
}
impl Op {
    fn verb(&self) -> &'static str {
        match self {
            Self::Replace(..) => "Replace",
            Self::RemoveEmpty(..) => "Merge",
            Self::Move(..) => "Move",
            Self::Copy(..) => "Copy",
            Self::Create(..) => "Create",
            Self::Trash(..) => "Trash",
            Self::Restore(..) => "Restore",
            Self::Delete(..) => "Delete",
            Self::Link(..) => "Link",
        }
    }
    /// "Move a → b" with bare names, or the folder when the name stays the same.
    fn summary(&self) -> String {
        let from = match self {
            Self::Replace(a, ..) | Self::Move(a, _) | Self::Copy(a, _) | Self::Link(a, _) => {
                Some(a)
            }
            _ => None,
        };
        let to = self.dest();
        match from {
            Some(a) if crate::name(a) != crate::name(to) => {
                format!("{} {} → {}", self.verb(), crate::name(a), crate::name(to))
            }
            Some(_) => format!(
                "{} {} → {}/",
                self.verb(),
                crate::name(to),
                to.parent().map_or(String::new(), crate::name)
            ),
            None => format!("{} {}", self.verb(), crate::name(to)),
        }
    }
    /// The step with full paths, for tooltips.
    fn detail(&self) -> String {
        match self {
            Self::Replace(a, b, ..) => format!("Replace {} with {}", b.display(), a.display()),
            Self::Move(a, b) | Self::Copy(a, b) => {
                format!("{} {} → {}", self.verb(), a.display(), b.display())
            }
            Self::Link(a, b) => format!("Link {} → {}", b.display(), a.display()),
            _ => format!("{} {}", self.verb(), self.dest().display()),
        }
    }
}
impl History {
    fn tree(&self) -> Result<HistoryTree> {
        let mut nodes = self
            .nodes
            .iter()
            .map(|n| Ok((self.ancestry(n.id)?, n)))
            .collect::<Result<Vec<_>>>()?;
        // Ancestries sort parents before children and siblings by id.
        nodes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut tree = HistoryTree {
            nodes: vec![],
            current: self.current,
            partial: self.partial(),
        };
        if nodes.is_empty() {
            return Ok(tree);
        }
        tree.nodes.push(StateNode {
            id: 0,
            parent: 0,
            verb: "",
            file: String::new(),
            summary: String::new(),
            steps: 0,
            time: 0,
            reach: if self.current == 0 {
                Reach::Current
            } else if self.route(0).is_ok() {
                Reach::Reachable
            } else {
                Reach::Locked
            },
            details: vec![],
        });
        for (_, n) in nodes {
            let reach = if n.id == self.current {
                if self.partial() {
                    Reach::Resume
                } else {
                    Reach::Current
                }
            } else if n.steps.iter().any(|(_, s)| s.is_none()) {
                Reach::Boundary
            } else if self.route(n.id).is_ok_and(|r| !r.is_empty()) {
                Reach::Reachable
            } else {
                Reach::Locked
            };
            let first = n.steps.first().map(|(op, _)| op);
            tree.nodes.push(StateNode {
                id: n.id,
                parent: n.parent,
                verb: first.map_or("Empty", Op::verb),
                file: first.map_or(String::new(), |op| crate::name(op.dest())),
                summary: first.map_or("Empty state".into(), Op::summary),
                steps: n.steps.len(),
                time: n.time,
                reach,
                details: n.steps.iter().map(|(op, _)| op.detail()).collect(),
            });
        }
        Ok(tree)
    }
}
impl History {
    fn persist(&self, dir: &Path) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join("history.json"))?;
        File::open(dir)?.sync_all()
    }
    fn prune(&mut self) {
        while self.nodes.len() > 20 {
            if let Some(i) = self.nodes.iter().position(|n| {
                n.id != self.current && !self.nodes.iter().any(|other| other.parent == n.id)
            }) {
                self.nodes.remove(i);
            } else {
                // The remaining nodes form a single chain. Its oldest state becomes the baseline.
                let root = self.nodes.iter().find(|n| n.parent == 0).unwrap().id;
                self.nodes.retain(|n| n.id != root);
                for n in &mut self.nodes {
                    if n.parent == root {
                        n.parent = 0
                    }
                }
            }
        }
    }
}
fn acquire(file: &File, shared: bool, progress: &Progress) -> Result<()> {
    loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(other("Cancelled"));
        }
        match if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        } {
            Ok(()) => return Ok(()),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(40))
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}
struct PreparedCopy {
    stage: Stage,
    source: Stamp,
    staged: Stamp,
}
impl PreparedCopy {
    fn commit(&self, op: &Op, progress: &Progress) -> Result<bool> {
        let Op::Copy(a, b) = op else {
            return Err(other("Unexpected transfer"));
        };
        if !fresh(a, &self.source)? || !fresh(&self.stage.path().join("item"), &self.staged)? {
            return Err(other("Copy changed before publication"));
        }
        publish(&self.stage, b, progress)?;
        Ok(false)
    }
}
pub fn work(dir: &Path, job: Job, progress: &Progress) -> Result<String> {
    fs::create_dir_all(dir)?;
    // Copies can prepare private data concurrently. Keep destructive operations
    // out of staging directories, and serialize publication with the undo journal.
    let gate = File::create(dir.join("transfers.lock"))?;
    let concurrent = matches!(&job,Job::Run(ops) if ops.iter().all(|op|matches!(op,Op::Copy(..))));
    acquire(&gate, concurrent, progress)?;
    let mut prepared = Vec::new();
    if concurrent && let Job::Run(ops) = &job {
        progress.total.store(ops.len(), Ordering::Relaxed);
        for (index, op) in ops.iter().enumerate() {
            let Op::Copy(a, b) = op else { unreachable!() };
            progress.item.store(index + 1, Ordering::Relaxed);
            progress.notify();
            let source = stamp_full(a)?;
            let (stage, _) = prepare_copy(a, b, progress, false)?;
            let staged = stamp_full(&stage.path().join("item"))?;
            prepared.push(PreparedCopy {
                stage,
                source,
                staged,
            });
        }
    }
    let lock = File::create(dir.join("operations.lock"))?;
    acquire(&lock, false, progress)?;
    let path = dir.join("history.json");
    let mut h: History = match fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => History::default(),
        Err(e) => return Err(e),
    };
    if h.pending.is_some() {
        // A process stopped between intent and completion. Preserve the evidence
        // and start a fresh baseline instead of replaying an uncertain mutation.
        let archive = tempfile::Builder::new()
            .prefix("interrupted-")
            .tempfile_in(dir)?;
        fs::copy(&path, archive.path())?;
        archive.as_file().sync_all()?;
        archive.keep()?;
        History::default().persist(dir)?;
        return Err(io::Error::other(
            "Interrupted operation. Inspect files before retrying. Previous history archived.",
        ));
    }
    match job {
        Job::Desktop(action) => return crate::desktop::perform(action),
        Job::Run(ops) => {
            if h.partial() {
                return Err(io::Error::other(
                    "Finish the interrupted operation with Undo or Redo first",
                ));
            }
            serde_json::to_vec(&ops)?;
            let mut first = true;
            progress.total.store(ops.len(), Ordering::Relaxed);
            for (index, op) in ops.into_iter().enumerate() {
                if !concurrent {
                    progress.item.store(index + 1, Ordering::Relaxed);
                    progress.notify();
                }
                if let Op::RemoveEmpty(p, ..) = &op
                    && fs::read_dir(p)?.next().is_some()
                {
                    continue;
                }
                if progress.cancelled.load(Ordering::Relaxed) {
                    return Err(io::Error::other("Cancelled"));
                }
                let origin = match &op {
                    Op::Copy(..) if concurrent => Some(prepared[index].source.clone()),
                    Op::Copy(a, _) | Op::Trash(a) => stamp_full(a).ok(),
                    _ => None,
                };
                h.pending = Some(op.clone());
                h.persist(dir)?;
                let result = if concurrent {
                    prepared[index].commit(&op, progress)
                } else {
                    op.apply(progress)
                };
                h.pending = None;
                let crossed = match result {
                    Ok(c) => c,
                    Err(e) => {
                        h.persist(dir)?;
                        return Err(io::Error::other(format!("{}: {e}", op.dest().display())));
                    }
                };
                let saved = match &op {
                    Op::Trash(_) => origin.clone(),
                    Op::Delete(_) | Op::Replace(..) => None,
                    Op::RemoveEmpty(_, dev, ino, ..) => Some(Stamp(*dev, *ino, 0, 0, 0, None)),
                    _ => record(&op, crossed).ok(),
                };
                if first {
                    h.next += 1;
                    h.nodes.push(Node {
                        id: h.next,
                        parent: h.current,
                        time: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                        steps: vec![],
                        origins: vec![],
                        applied: Some(0),
                    });
                    h.current = h.next;
                    first = false;
                    h.prune();
                }
                let node = h.nodes.last_mut().unwrap();
                node.steps.push((op, saved));
                node.origins.push(origin);
                node.applied = Some(node.steps.len());
                h.persist(dir)?;
            }
        }
        Job::Undo | Job::Redo | Job::Branch(_) => {
            let target = match job {
                Job::Undo => {
                    h.node(h.current)
                        .map_err(|_| io::Error::other("No further history"))?
                        .parent
                }
                Job::Redo if h.partial() => h.current,
                Job::Redo => {
                    h.nodes
                        .iter()
                        .rev()
                        .find(|n| n.parent == h.current)
                        .ok_or_else(|| io::Error::other("No further history"))?
                        .id
                }
                Job::Branch(id) => id,
                _ => unreachable!(),
            };
            let route = h.route(target)?;
            progress.total.store(route.len(), Ordering::Relaxed);
            for (position, (id, undo)) in route.into_iter().enumerate() {
                progress.item.store(position + 1, Ordering::Relaxed);
                progress.notify();
                let i = h.nodes.iter().position(|n| n.id == id).unwrap();
                let node = h.nodes.remove(i);
                if node.steps.iter().any(|(_, saved)| saved.is_none()) {
                    return Err(io::Error::other("Operation cannot be reversed"));
                }
                let count = node.steps.len();
                let mut applied = node.applied.unwrap_or(if undo { count } else { 0 });
                h.nodes.push(node);
                while if undo { applied > 0 } else { applied < count } {
                    if progress.cancelled.load(Ordering::Relaxed) {
                        return Err(io::Error::other("Cancelled"));
                    }
                    let index = if undo { applied - 1 } else { applied };
                    let (op, saved) = h.nodes.last().unwrap().steps[index].clone();
                    let origin = h
                        .nodes
                        .last()
                        .unwrap()
                        .origins
                        .get(index)
                        .cloned()
                        .flatten();
                    let stale = |p: &Path, s: &Option<Stamp>| match s {
                        Some(s) => fresh(p, s).map(|ok| !ok),
                        None => Ok(true),
                    };
                    if undo
                        && !matches!(op, Op::RemoveEmpty(..) | Op::Trash(_))
                        && stale(op.dest(), &saved)?
                    {
                        return Err(io::Error::other(format!(
                            "File changed since operation: {}",
                            op.dest().display()
                        )));
                    }
                    if !undo {
                        match &op {
                            Op::Move(a, _) | Op::Trash(a) if stale(a, &saved)? => {
                                return Err(io::Error::other("Move source changed"));
                            }
                            // A redo must reproduce the original copy, not whatever the source is now.
                            Op::Copy(a, _) if stale(a, &origin).unwrap_or(true) => {
                                return Err(io::Error::other("Copy source changed"));
                            }
                            _ => {}
                        }
                    }
                    h.pending = Some(op.clone());
                    h.persist(dir)?;
                    let mut crossed = false;
                    let result = if undo {
                        match &op {
                            Op::Trash(path) => restore_matching(path, saved.as_ref().unwrap()),
                            Op::Restore(path, _) => {
                                Op::Trash(path.clone()).apply(progress).map(drop)
                            }
                            Op::Move(a, b) => relocate(b, a, progress).map(|c| crossed = c),
                            Op::RemoveEmpty(p, _, _, mode) => {
                                use std::os::unix::fs::DirBuilderExt;
                                fs::DirBuilder::new().mode(*mode).create(p)
                            }
                            Op::Create(p, true) => fs::remove_dir(p),
                            Op::Copy(_, p) => match saved.as_ref().and_then(|s| s.5) {
                                Some(digest) => retire(p, digest),
                                None => fs::remove_file(p),
                            },
                            _ => fs::remove_file(op.dest()),
                        }
                    } else if let Op::Restore(path, _) = &op {
                        restore_matching(path, saved.as_ref().unwrap())
                    } else {
                        op.apply(progress).map(|c| crossed = c)
                    };
                    h.pending = None;
                    if let Err(e) = result {
                        h.persist(dir)?;
                        return Err(io::Error::new(
                            e.kind(),
                            format!("Stopped at #{} · {} · {e}", h.current, op.dest().display()),
                        ));
                    }
                    let node = h.nodes.last_mut().unwrap();
                    if undo {
                        applied -= 1;
                        if let Op::RemoveEmpty(p, dev, ino, _) = &mut node.steps[index].0 {
                            let m = p.symlink_metadata()?;
                            *dev = m.dev();
                            *ino = m.ino();
                        }
                        if let Op::Move(a, _) = &op {
                            // A redo checks the source, which after a cross-filesystem undo is a new file.
                            let deep = crossed || saved.as_ref().is_some_and(|s| s.5.is_some());
                            node.steps[index].1 = if deep { stamp_full(a) } else { stamp(a) }.ok();
                        }
                    } else {
                        applied += 1;
                        if !matches!(op, Op::RemoveEmpty(..) | Op::Trash(_)) {
                            node.steps[index].1 = Some(record(&op, crossed)?)
                        }
                    }
                    node.applied = Some(applied);
                    // Keep partial batches at the current cursor so the remaining undo is safe.
                    h.current = if applied == 0 { node.parent } else { node.id };
                    h.persist(dir)?;
                }
            }
        }
    }
    Ok("Done".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_staging_cancellation_and_history() {
        use std::{sync::Arc, thread, time::Duration};
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let lock = File::create(d.join("operations.lock")).unwrap();
        lock.lock().unwrap();
        let start = |n: &str| {
            let src = d.join(n);
            let dst = d.join(format!("copy-{n}"));
            fs::write(&src, n).unwrap();
            let state = d.to_owned();
            let progress = Arc::new(Progress::default());
            let worker = progress.clone();
            let handle =
                thread::spawn(move || work(&state, Job::Run(vec![Op::Copy(src, dst)]), &worker));
            (progress, handle)
        };
        let (a, one) = start("a");
        let (b, two) = start("b");
        let (c, three) = start("c");
        for _ in 0..200 {
            if [&a, &b, &c]
                .iter()
                .all(|p| p.bytes.load(Ordering::Relaxed) == 1)
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(leftovers(d).len(), 3);
        assert!(!d.join("copy-a").exists());
        b.cancelled.store(true, Ordering::Relaxed);
        assert!(two.join().unwrap().is_err());
        assert_eq!(leftovers(d).len(), 2);
        lock.unlock().unwrap();
        one.join().unwrap().unwrap();
        three.join().unwrap().unwrap();
        assert_eq!(fs::read(d.join("copy-a")).unwrap(), b"a");
        assert_eq!(fs::read(d.join("copy-c")).unwrap(), b"c");
        assert!(!d.join("copy-b").exists() && leftovers(d).is_empty());
        go(d, Job::Undo).unwrap();
        assert_ne!(d.join("copy-a").exists(), d.join("copy-c").exists());
        go(d, Job::Undo).unwrap();
        assert!(!d.join("copy-a").exists() && !d.join("copy-c").exists());
        go(d, Job::Redo).unwrap();
        go(d, Job::Redo).unwrap();
        assert!(d.join("copy-a").exists() && d.join("copy-c").exists());
    }
    #[test]
    fn staging_rejects_changed_source_or_destination() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("src");
        let b = dir.path().join("dst");
        fs::write(&a, "a").unwrap();
        let progress = Progress::default();
        let (stage, _) = prepare_copy(&a, &b, &progress, false).unwrap();
        let copy = PreparedCopy {
            source: stamp_full(&a).unwrap(),
            staged: stamp_full(&stage.path().join("item")).unwrap(),
            stage,
        };
        let op = Op::Copy(a.clone(), b.clone());
        fs::write(&b, "external").unwrap();
        assert!(copy.commit(&op, &progress).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"external");
        fs::remove_file(&b).unwrap();
        fs::write(a, "changed").unwrap();
        assert!(copy.commit(&op, &progress).is_err());
        assert!(!b.exists());
    }
    #[test]
    fn active_staging_folders_are_not_copied() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("folder");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(folder.join(".knave-copy-personal")).unwrap();
        let src = d.path().join("source");
        fs::write(&src, "test").unwrap();
        let progress = Progress::default();
        let (stage, _) = prepare_copy(&src, &folder.join("dest"), &progress, false).unwrap();
        let out = d.path().join("out");
        assert!(duplicate(&folder, &out, &progress).is_err());
        assert!(!out.exists());
        drop(stage);
        duplicate(&folder, &out, &progress).unwrap();
        assert!(out.join(".knave-copy-personal").is_dir());
    }
    #[test]
    fn safe_copy() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::write(&a, "original").unwrap();
        let c = Progress::default();
        c.cancelled.store(true, Ordering::Relaxed);
        assert!(duplicate(&a, &b, &c).is_err());
        assert!(!b.exists());
        c.cancelled.store(false, Ordering::Relaxed);
        duplicate(&a, &b, &c).unwrap();
        assert_eq!(c.bytes.load(Ordering::Relaxed), 8);
        assert!(rename(&a, &b).is_err());
        assert!(duplicate(d.path(), &b, &c).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"original")
    }
    #[test]
    fn branches_survive_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let a = d.join("a");
        let b = d.join("b");
        let run = |job| work(d, job, &Progress::default());
        for p in [&a, &b] {
            run(Job::Run(vec![Op::Create(p.clone(), false)])).unwrap();
            run(Job::Undo).unwrap();
        }
        assert_eq!(history_tree(d).unwrap().nodes.len(), 3);
        run(Job::Branch(1)).unwrap();
        assert!(a.exists() && !b.exists());
    }
    #[test]
    fn travel_between_cousins_and_resume_after_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let run = |job| work(d, job, &Progress::default());
        let create = |name: &str| run(Job::Run(vec![Op::Create(d.join(name), false)])).unwrap();
        create("common");
        create("left");
        create("leaf");
        run(Job::Branch(1)).unwrap();
        create("right");
        create("other");
        fs::write(d.join("leaf"), "external").unwrap();
        assert!(run(Job::Branch(3)).is_err());
        assert_eq!(fs::read(d.join("leaf")).unwrap(), b"external");
        assert!(d.join("common").exists() && d.join("left").exists());
        assert!(!d.join("right").exists() && !d.join("other").exists());
        assert!(
            history_tree(d)
                .unwrap()
                .nodes
                .iter()
                .any(|n| n.id == 2 && n.reach == Reach::Current)
        );
        fs::remove_file(d.join("leaf")).unwrap();
        run(Job::Branch(3)).unwrap();
        run(Job::Branch(5)).unwrap();
        assert!(d.join("other").exists() && !d.join("leaf").exists());
        run(Job::Branch(0)).unwrap();
        for _ in 0..3 {
            run(Job::Redo).unwrap();
        }
        assert!(d.join("other").exists());
    }

    #[test]
    fn irreversible_route_rejected_before_first_undo() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let run = |job| work(d, job, &Progress::default());
        let file = d.join("file");
        fs::write(&file, "test").unwrap();
        run(Job::Run(vec![Op::Delete(file.clone())])).unwrap();
        run(Job::Run(vec![Op::Create(file.clone(), false)])).unwrap();
        assert!(run(Job::Branch(0)).is_err());
        assert!(file.exists());
        assert!(run(Job::Branch(99)).is_err());
        assert!(file.exists());
    }
    #[test]
    fn no_clobber() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let a = d.join("a");
        let b = d.join("b");
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let mut op = Op::Copy(a, b.clone());
        op.keep_both().unwrap();
        op.apply(&Progress::default()).unwrap();
        assert_eq!(fs::read(b).unwrap(), b"b");
        assert_eq!(fs::read(op.dest()).unwrap(), b"a")
    }
    #[test]
    fn partial_undo_resumes() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        let c = d.path().join("c");
        fs::write(&a, "a").unwrap();
        let run = |job| work(d.path(), job, &Progress::default());
        run(Job::Run(vec![
            Op::Move(a.clone(), b.clone()),
            Op::Create(c.clone(), false),
        ]))
        .unwrap();
        fs::write(&a, "external").unwrap();
        assert!(run(Job::Undo).is_err());
        assert!(!c.exists());
        assert_eq!(fs::read(&a).unwrap(), b"external");
        fs::remove_file(&a).unwrap();
        run(Job::Undo).unwrap();
        assert_eq!(fs::read(a).unwrap(), b"a");
    }
    #[test]
    fn retention() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..22 {
            work(
                d.path(),
                Job::Run(vec![Op::Create(d.path().join(i.to_string()), false)]),
                &Progress::default(),
            )
            .unwrap();
        }
        assert_eq!(
            history_tree(d.path())
                .unwrap()
                .nodes
                .iter()
                .filter(|n| n.id != 0)
                .count(),
            20
        );
        for _ in 0..20 {
            work(d.path(), Job::Undo, &Progress::default()).unwrap();
        }
        assert!(d.path().join("1").exists());
    }
    #[test]
    fn history() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("new");
        let run = |job| work(d.path(), job, &Progress::default());
        run(Job::Run(vec![Op::Create(p.clone(), false)])).unwrap();
        run(Job::Undo).unwrap();
        assert!(!p.exists());
        run(Job::Redo).unwrap();
        fs::write(&p, "external").unwrap();
        assert!(run(Job::Undo).is_err());
        assert!(p.exists());
    }
    fn tree(root: &Path) {
        fs::create_dir_all(root.join("sub/deep")).unwrap();
        fs::write(root.join("top"), "top").unwrap();
        fs::write(root.join("sub/deep/leaf"), "leaf").unwrap();
        symlink("top", root.join("link")).unwrap();
    }
    fn go(d: &Path, job: Job) -> Result<String> {
        work(d, job, &Progress::default())
    }
    fn leftovers(d: &Path) -> Vec<String> {
        fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".knave-"))
            .collect()
    }
    #[test]
    fn legacy_history_loads() {
        let json = r#"{"current":1,"next":1,"nodes":[{"id":1,"parent":0,"steps":[[{"Create":["/x",false]},[1,2,3,4,5]]]}]}"#;
        let h: History = serde_json::from_str(json).unwrap();
        assert_eq!(h.nodes[0].steps[0].1.as_ref().unwrap().5, None);
        assert!(h.nodes[0].origins.is_empty());
    }
    #[test]
    fn copy_dir_undo_redo() {
        let t = tempfile::tempdir().unwrap();
        let (hist, src, dst) = (
            t.path().join("h"),
            t.path().join("src"),
            t.path().join("dst"),
        );
        tree(&src);
        go(&hist, Job::Run(vec![Op::Copy(src.clone(), dst.clone())])).unwrap();
        assert_eq!(fs::read(dst.join("sub/deep/leaf")).unwrap(), b"leaf");
        go(&hist, Job::Undo).unwrap();
        assert!(!dst.exists() && src.join("top").exists());
        assert!(leftovers(t.path()).is_empty());
        go(&hist, Job::Redo).unwrap();
        assert_eq!(fs::read(dst.join("top")).unwrap(), b"top");
        assert!(
            history_tree(&hist)
                .unwrap()
                .nodes
                .iter()
                .all(|n| n.reach != Reach::Boundary)
        );
    }
    #[test]
    fn copy_undo_never_deletes_external_changes() {
        let t = tempfile::tempdir().unwrap();
        let (hist, src, dst) = (
            t.path().join("h"),
            t.path().join("src"),
            t.path().join("dst"),
        );
        tree(&src);
        go(&hist, Job::Run(vec![Op::Copy(src, dst.clone())])).unwrap();
        // Added entry.
        fs::write(dst.join("sub/new"), "mine").unwrap();
        assert!(go(&hist, Job::Undo).is_err());
        assert_eq!(fs::read(dst.join("sub/new")).unwrap(), b"mine");
        fs::remove_file(dst.join("sub/new")).unwrap();
        // Same-size edit with the old mtime restored: only ctime gives it away.
        let leaf = dst.join("sub/deep/leaf");
        let mtime = fs::metadata(&leaf).unwrap().modified().unwrap();
        let f = OpenOptions::new().write(true).open(&leaf).unwrap();
        (&f).write_all(b"LEAF").unwrap();
        f.set_modified(mtime).unwrap();
        drop(f);
        assert!(go(&hist, Job::Undo).is_err());
        assert_eq!(fs::read(&leaf).unwrap(), b"LEAF");
        assert!(leftovers(t.path()).is_empty());
    }
    #[test]
    fn copy_redo_rejects_changed_source() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("dst"));
        let (file, fdst) = (t.path().join("f"), t.path().join("fdst"));
        tree(&src);
        fs::write(&file, "one").unwrap();
        for (name, a, b) in [("dir", &src, &dst), ("file", &file, &fdst)] {
            let hist = t.path().join(name);
            go(&hist, Job::Run(vec![Op::Copy(a.clone(), b.clone())])).unwrap();
            go(&hist, Job::Undo).unwrap();
            // Unchanged source still redoes.
            go(&hist, Job::Redo).unwrap();
            go(&hist, Job::Undo).unwrap();
            if a == &src {
                fs::write(src.join("sub/deep/leaf"), "LEAF").unwrap();
            } else {
                fs::write(&file, "two!").unwrap();
            }
            assert!(go(&hist, Job::Redo).is_err());
            assert!(!b.exists());
            assert!(leftovers(t.path()).is_empty());
        }
    }
    #[test]
    fn retire_restores_changed_content() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        tree(&a);
        let digest = tree_digest(&a).unwrap();
        fs::write(a.join("sub/late"), "late").unwrap();
        assert!(retire(&a, digest).is_err());
        assert_eq!(fs::read(a.join("sub/late")).unwrap(), b"late");
        assert!(leftovers(t.path()).is_empty());
        let digest = tree_digest(&a).unwrap();
        retire(&a, digest).unwrap();
        assert!(!a.exists() && leftovers(t.path()).is_empty());
    }
    #[test]
    fn transfer_moves_verified_tree() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        tree(&a);
        transfer(&a, &b, &Progress::default()).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(b.join("sub/deep/leaf")).unwrap(), b"leaf");
        assert_eq!(fs::read_link(b.join("link")).unwrap(), Path::new("top"));
        assert!(leftovers(t.path()).is_empty());
        // Existing destinations are never replaced and the source stays.
        let c = t.path().join("c");
        tree(&c);
        assert!(transfer(&c, &b, &Progress::default()).is_err());
        assert!(c.join("top").exists() && b.join("top").exists());
        assert!(leftovers(t.path()).is_empty());
    }
    #[test]
    fn verify_detects_bad_copy() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        tree(&a);
        let c = Progress::default();
        duplicate(&a, &b, &c).unwrap();
        assert_eq!(c.bytes.load(Ordering::Relaxed), 7);
        verify_copy(&a, &b, &c).unwrap();
        fs::write(b.join("sub/deep/leaf"), "LEAF").unwrap();
        assert!(verify_copy(&a, &b, &c).is_err());
        fs::write(b.join("sub/deep/leaf"), "leaf").unwrap();
        fs::remove_file(b.join("link")).unwrap();
        assert!(verify_copy(&a, &b, &c).is_err());
    }
    #[test]
    fn cross_filesystem_dir_move() {
        let (t, s) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir_in("/dev/shm"),
        );
        let Ok(s) = s else { return };
        if t.path().metadata().unwrap().dev() == s.path().metadata().unwrap().dev() {
            return;
        }
        let (hist, a, b) = (t.path().join("h"), t.path().join("a"), s.path().join("b"));
        tree(&a);
        go(&hist, Job::Run(vec![Op::Move(a.clone(), b.clone())])).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(b.join("sub/deep/leaf")).unwrap(), b"leaf");
        go(&hist, Job::Undo).unwrap();
        assert!(!b.exists() && a.join("top").exists());
        go(&hist, Job::Redo).unwrap();
        assert!(!a.exists() && b.join("top").exists());
        // A change on the far side blocks undo and keeps everything.
        fs::write(b.join("extra"), "x").unwrap();
        assert!(go(&hist, Job::Undo).is_err());
        assert!(b.join("extra").exists() && !a.exists());
        assert!(leftovers(t.path()).is_empty() && leftovers(s.path()).is_empty());
    }
}
