mod chooser;
mod clipboard;
mod conflict;
mod design;
mod desktop;
mod devices;
mod findbar;
mod marquee;
mod ops;
mod palette;
mod picker;
mod preview;
mod properties;
mod rename;
mod search;
mod selection;
mod theme;
mod thumbnails;
mod trash;
mod undo;
mod viewopts;
mod watch;
use knave_app::{AppContext, AppResult, Application, KeyEvent, WindowOptions};
use knave_ui::toolkit::*;
use ops::{Job, Op};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
const PAGE: usize = 240;
#[derive(Default, Serialize, Deserialize, Clone, Copy)]
struct Pref {
    list: Option<bool>,
    hidden: Option<bool>,
    sort: Option<usize>,
}
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    recent: Vec<u64>,
    defaults: Pref,
    folders: HashMap<PathBuf, Pref>,
    pins: Vec<PathBuf>,
    /// Bookmarks from older versions; they are folded into `pins` on load.
    #[serde(default, skip_serializing)]
    marks: Vec<PathBuf>,
}
#[derive(Clone)]
struct Entry {
    id: u64,
    path: PathBuf,
    folder: bool,
    size: u64,
    modified: u64,
    created: u64,
}
impl Entry {
    fn new(path: PathBuf) -> Self {
        let m = path.symlink_metadata().ok();
        let time = |t: std::io::Result<std::time::SystemTime>| {
            t.ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |t| t.as_secs())
        };
        Self {
            id: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            folder: path.is_dir(),
            size: m.as_ref().map_or(0, |m| m.len()),
            modified: m.as_ref().map_or(0, |m| time(m.modified())),
            created: m.as_ref().map_or(0, |m| time(m.created())),
            path,
        }
    }
}
/// Read a folder's entries without filtering or sorting, with the folder's
/// modification time so a later change on disk can be told apart from our own refresh.
fn list(dir: &Path) -> std::io::Result<Listing> {
    let stamp = fs::metadata(dir).and_then(|m| m.modified()).ok();
    let mut entries = fs::read_dir(dir)?
        .map(|e| e.map(|e| Entry::new(e.path())))
        .collect::<Result<Vec<_>, _>>()?;
    let trashed = if trash::is_files(dir) {
        trash::annotate(&mut entries)
    } else {
        HashMap::new()
    };
    Ok(Listing {
        stamp,
        entries,
        trashed,
    })
}
struct Listing {
    stamp: Option<std::time::SystemTime>,
    entries: Vec<Entry>,
    /// What the Trash knows about each entry, when this is the Trash folder.
    trashed: HashMap<PathBuf, desktop::Trashed>,
}
/// A folder being read on a background thread.
struct Scan {
    dir: PathBuf,
    rx: mpsc::Receiver<std::io::Result<Listing>>,
}
const CHANGED: &str = "Folder changed on disk · F5 to refresh";
const LOADING: &str = "Loading…";
fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn size(n: u64) -> String {
    let mut x = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if x < 1024. {
            return format!("{x:.1} {unit}");
        }
        x /= 1024.
    }
    format!("{x:.1} PiB")
}
fn home() -> PathBuf {
    env::var_os("HOME").map_or_else(|| PathBuf::from("/"), Into::into)
}
// Tests that run jobs keep their undo history out of the real state folder,
// each in its own folder so parallel tests can't undo each other's work.
#[cfg(test)]
thread_local! {
    static TEST_STATE: std::cell::RefCell<Option<tempfile::TempDir>> =
        const { std::cell::RefCell::new(None) };
}
fn state() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_STATE.with(|s| s.borrow().as_ref().map(|d| d.path().to_owned())) {
        return dir;
    }
    env::var_os("XDG_STATE_HOME")
        .map_or_else(|| home().join(".local/state"), PathBuf::from)
        .join("knave-files")
}
/// Context menus on pinned sidebar rows: owner ids and their two choices.
const PIN_MENU: u64 = 7_700_000_000;
const PIN_MENU_END: u64 = PIN_MENU + 499;
const PIN_OPEN: u64 = 1;
const PIN_REMOVE: u64 = 2;
/// Menu rows for command ids; `0` draws a separator between groups.
fn menu(commands: &[u64]) -> Vec<MenuItem> {
    commands
        .iter()
        .filter_map(|command| {
            if *command == 0 {
                return Some(MenuItem::Separator);
            }
            COMMANDS
                .iter()
                .find(|(key, _)| key == command)
                .map(|(key, label)| MenuItem::option(*key, *label))
        })
        .collect()
}
fn context(id: u64, items: Vec<MenuItem>, child: Element, height: f32) -> Element {
    Element::new(
        id,
        Widget::ContextMenu {
            label: String::new(),
            items,
        },
    )
    .without_surface()
    .class("context")
    .layout(Layout {
        width: Length::Fill,
        height: Length::Px(height),
        ..Default::default()
    })
    .children(vec![child])
}
fn btn(id: u64, label: &str) -> Element {
    Element::new(id, Widget::Button(label.into())).layout(Layout::new().width(Length::Px(
        match id {
            10..=13 => 40.,
            15 | 16 | 41 | 40 | 14 | 42 | 43 => 88.,
            100..=107 => 115.,
            _ => 200.,
        },
    )))
}
fn text(id: u64, label: impl Into<String>) -> Element {
    Element::new(id, Widget::Text(label.into()))
}
fn panel(id: u64, flow: Flow, children: Vec<Element>) -> Element {
    Element::new(id, Widget::Panel)
        .without_surface()
        .layout(Layout {
            flow,
            width: Length::Fill,
            gap: 6.,
            ..Default::default()
        })
        .children(children)
}
fn scroll(id: u64, content: Element) -> Element {
    Element::new(id, Widget::Scroll)
        .layout(Layout {
            width: Length::Fill,
            height: Length::Fill,
            ..Default::default()
        })
        .children(vec![content])
}
const SORT: [&str; 5] = ["Name ↑", "Name ↓", "Modified", "Created", "Size"];
const COMMANDS: &[(u64, &str)] = &[
    (15, "New folder\tCtrl+N"),
    (16, "New file"),
    (17, "Rename\tF2"),
    (54, "Sort by name"),
    (29, "Toggle hidden files\tCtrl+H"),
    (18, "Properties\tCtrl+I"),
    (19, "Open terminal here\tCtrl+`"),
    (20, "Copy\tCtrl+C"),
    (21, "Cut\tCtrl+X"),
    (22, "Paste\tCtrl+V"),
    (23, "Move to Trash\tDelete"),
    (24, "Delete permanently\tShift+Delete"),
    (25, "Undo\tCtrl+Z"),
    (26, "Redo\tCtrl+Y"),
    (27, "Pin or unpin folder\tCtrl+D"),
    (30, "Reset folder"),
    (31, "Search contents"),
    (32, "View options"),
    (33, "Select all"),
    (34, "Copy path"),
    (35, "Open"),
    (39, "Quick preview\tSpace"),
    (36, "Create link"),
    (37, "Open with…"),
    (38, "Undo history\tCtrl+Shift+Z"),
    (51, "Open Trash"),
];
struct Search {
    rx: mpsc::Receiver<std::io::Result<Vec<Entry>>>,
    cancel: Arc<AtomicBool>,
    query: String,
}
struct Worker {
    id: u64,
    name: String,
    rx: mpsc::Receiver<std::io::Result<String>>,
    progress: Arc<ops::Progress>,
    history: bool,
    cut: Option<String>,
    follow: Option<rename::Follow>,
}
impl Worker {
    fn label(&self) -> String {
        let item = self.progress.item.load(Ordering::Relaxed);
        let total = self.progress.total.load(Ordering::Relaxed);
        let bytes = self.progress.bytes.load(Ordering::Relaxed);
        let status = if self.progress.cancelled.load(Ordering::Relaxed) {
            "Cancelling…".to_owned()
        } else if total == 0 {
            "Waiting…".to_owned()
        } else if bytes > 0 {
            format!("{item}/{total} · {} written", size(bytes))
        } else {
            format!("{item}/{total}")
        };
        format!("{status}    {}", self.name)
    }
}
struct Files {
    previews: thumbnails::Previews,
    watch: Option<watch::Watch>,
    waker: Option<knave_app::WakeHandle>,
    marquee: Option<marquee::Marquee>,
    /// Folders read before, shown at once when revisited while a fresh read runs.
    listings: HashMap<PathBuf, Listing>,
    scan: Option<Scan>,
    /// The folder whose listing `items` currently shows.
    shown: Option<PathBuf>,
    filtered: bool,
    highlight: usize,
    picker: Option<picker::Picker>,
    save_name: String,
    search: Option<Search>,
    bar: Option<findbar::Bar>,
    pending: Vec<Op>,
    conflict: Option<conflict::Conflict>,
    scene: Scene,
    dir: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    items: Vec<Entry>,
    selected: BTreeSet<usize>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    modifiers: KeyModifiers,
    prefs: Settings,
    mode: u64,
    input: String,
    /// The toolbar's path bar is a text input (`input`) instead of breadcrumbs.
    editing_path: bool,
    /// The path input was just opened and must be selected and focused.
    path_fresh: bool,
    status: String,
    page: usize,
    clip: Vec<PathBuf>,
    cut: bool,
    ownership: Option<Arc<AtomicBool>>,
    clipboard: String,
    workers: Vec<Worker>,
    next_worker: u64,
    places: Vec<PathBuf>,
    wide: bool,
    columns: usize,
    bus: Option<zbus::blocking::Connection>,
    history_error: Option<String>,
    consuming_cut: bool,
    devices: devices::Devices,
    trash: trash::State,
    preview: Option<preview::Preview>,
    properties: Option<properties::Properties>,
    /// The view options popover is open; its scope is open in the scene.
    view_menu: bool,
    inline: rename::Inline,
    undo: Option<undo::Popup>,
}
impl Files {
    fn prefs(&self) -> (bool, bool, usize) {
        let p = self
            .prefs
            .folders
            .get(&self.dir)
            .copied()
            .unwrap_or_default();
        let d = self.prefs.defaults;
        (
            p.list.or(d.list).unwrap_or(false),
            p.hidden.or(d.hidden).unwrap_or(false),
            p.sort.or(d.sort).unwrap_or(0) % 5,
        )
    }
    /// Show the current folder and read it again in the background. A folder
    /// read before appears at once from the cache; nothing reloads on its own.
    fn read(&mut self) -> AppResult {
        let dir = self.dir.clone();
        let Some(wake) = self.waker.clone() else {
            let listing = list(&dir)?;
            self.listings.insert(dir, listing);
            self.arrange(false);
            return Ok(());
        };
        // Opening the folder is cheap and reports unreadable folders right away.
        fs::read_dir(&dir)?;
        let (tx, rx) = mpsc::channel();
        let path = dir.clone();
        std::thread::spawn(move || {
            if tx.send(list(&path)).is_ok() {
                wake.wake();
            }
        });
        self.scan = Some(Scan {
            dir: dir.clone(),
            rx,
        });
        if self.shown.as_ref() != Some(&dir) || self.filtered {
            self.arrange(false);
            if !self.listings.contains_key(&dir) {
                self.status = LOADING.into()
            }
        }
        Ok(())
    }
    /// Filter and sort the cached listing of the current folder into `items`.
    /// With `keep`, selection, cursor and page follow their paths.
    fn arrange(&mut self, keep: bool) {
        let (_, hidden, sort) = self.prefs();
        let matcher = picker::Matcher::new(self.picker.as_ref());
        let needle = self.bar.as_ref().and_then(findbar::Bar::needle);
        let mut items = self
            .listings
            .get(&self.dir)
            .map(|l| l.entries.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|e| hidden || !name(&e.path).starts_with('.'))
            .filter(|e| matcher.as_ref().is_none_or(|m| m.accepts(e)))
            .filter(|e| {
                needle
                    .as_ref()
                    .is_none_or(|n| findbar::matches(&name(&e.path), n))
            })
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by_cached_key(|e| (!e.folder, name(&e.path).to_lowercase()));
        match sort {
            1 => items.reverse(),
            2 => items.sort_by_key(|e| std::cmp::Reverse(e.modified)),
            3 => items.sort_by_key(|e| std::cmp::Reverse(e.created)),
            4 => items.sort_by_key(|e| std::cmp::Reverse(e.size)),
            _ => {}
        }
        self.shown = Some(self.dir.clone());
        if !keep {
            self.items = items;
            self.filtered = false;
            self.reset();
            return;
        }
        let selected: BTreeSet<_> = self.paths().into_iter().collect();
        let cursor = self
            .cursor
            .and_then(|i| self.items.get(i))
            .map(|e| e.path.clone());
        // Rows are about to change under their element IDs.
        let _ = self.scene.event(Input::Cancel);
        self.anchor = None;
        self.items = items;
        self.filtered = false;
        self.selected = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, e)| selected.contains(&e.path).then_some(i))
            .collect();
        self.cursor = cursor.and_then(|c| self.items.iter().position(|e| e.path == c));
        self.page = self.page.min(self.items.len().saturating_sub(1) / PAGE);
    }
    /// Take a finished background read. Returns whether the view changed.
    fn finish_scan(&mut self) -> bool {
        let Some(result) = self.scan.as_ref().and_then(|s| s.rx.try_recv().ok()) else {
            return false;
        };
        let dir = self.scan.take().unwrap().dir;
        let current = dir == self.dir;
        let mut listing = match result {
            Ok(listing) => listing,
            Err(e) => {
                if current {
                    self.status = e.to_string()
                }
                return current;
            }
        };
        let mut changed = true;
        if let Some(old) = self.listings.get(&dir) {
            let same = |a: &Entry, b: &Entry| {
                a.path == b.path && a.size == b.size && a.modified == b.modified
            };
            changed = old.entries.len() != listing.entries.len()
                || old
                    .entries
                    .iter()
                    .zip(&listing.entries)
                    .any(|(a, b)| !same(a, b));
            // Unchanged files keep their IDs, so loaded thumbnails stay.
            let ids: HashMap<&Path, &Entry> =
                old.entries.iter().map(|e| (e.path.as_path(), e)).collect();
            for e in &mut listing.entries {
                if let Some(o) = ids.get(e.path.as_path()).filter(|o| same(o, e)) {
                    e.id = o.id
                }
            }
        }
        self.listings.insert(dir.clone(), listing);
        if self.listings.len() > 32 {
            let stale: Vec<_> = self
                .listings
                .keys()
                .filter(|k| **k != self.dir)
                .take(self.listings.len() - 32)
                .cloned()
                .collect();
            for k in stale {
                self.listings.remove(&k);
            }
        }
        if !current || self.search.is_some() || self.filtered {
            return false;
        }
        let status = matches!(self.status.as_str(), LOADING | CHANGED);
        if status {
            self.status.clear()
        }
        if changed {
            self.arrange(true)
        }
        changed || status
    }
    fn reset(&mut self) {
        // Rebuilt rows reuse element IDs. Never resume a gesture on a replacement row.
        let _ = self.scene.event(Input::Cancel);
        self.anchor = None;
        if let Some(old) = self.search.take() {
            old.cancel.store(true, Ordering::Relaxed)
        }
        self.selected.clear();
        self.cursor = None;
        self.page = 0;
    }
    fn open(&mut self, p: PathBuf, history: bool) -> AppResult {
        // Trashed items are only restored or deleted, never opened in place.
        let trash = desktop::trash_files();
        if p != trash && p.starts_with(&trash) {
            return Err("Restore this item from the Trash to open it".into());
        }
        if !p.is_dir() {
            if self.picker.is_some() {
                return Err("Select the file and confirm".into());
            }
            Command::new("gio").arg("open").arg(p).spawn()?;
            return Ok(());
        }
        // A filter or search belongs to the folder it was started in.
        let had_bar = self.bar.is_some();
        let same = p == self.dir;
        self.close_bar(false);
        let prev = std::mem::replace(&mut self.dir, p);
        let read = self.read();
        if had_bar && (same || read.is_err()) {
            self.arrange(true)
        }
        if let Err(e) = read {
            self.dir = prev;
            return Err(e);
        }
        if history && prev != self.dir {
            self.back.push(prev);
            self.forward.clear()
        }
        Ok(())
    }
    fn paths(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .map(|i| self.items[*i].path.clone())
            .collect()
    }
    fn footer_label(&self) -> String {
        let bytes: u64 = self.selected.iter().map(|i| self.items[*i].size).sum();
        let selection = if self.selected.is_empty() {
            String::new()
        } else {
            format!("   ·   {} selected   {}", self.selected.len(), size(bytes))
        };
        format!("{} items{selection}    {}", self.items.len(), self.status)
    }

    fn update_selection(&mut self, previous: BTreeSet<usize>, ctx: &mut AppContext) -> AppResult {
        for &index in previous.symmetric_difference(&self.selected) {
            if index / PAGE == self.page {
                self.scene.set_widget(
                    ElementId(1000 + index as u64),
                    Widget::Selectable {
                        label: String::new(),
                        selected: self.selected.contains(&index),
                    },
                )?;
            }
        }
        self.scene.set_text(ElementId(82), self.footer_label())?;
        ctx.request_redraw();
        Ok(())
    }
    fn render(&mut self, ctx: &mut AppContext) -> AppResult {
        if self.view_menu
            && (self.preview.is_some() || self.properties.is_some() || self.mode == 42)
        {
            self.close_view_options();
        }
        if let Some(preview) = &self.preview {
            self.scene.replace(preview.view(ctx))?;
            ctx.request_redraw();
            return Ok(());
        }
        if let Some(properties) = &self.properties {
            self.scene.replace(properties.view(ctx))?;
            ctx.request_redraw();
            return Ok(());
        }
        self.settle_rename(ctx);
        if self.mode == 42 {
            let palette = self.palette(ctx)?;
            self.scene.replace(palette)?;
            self.scene.set_focus(Some(ElementId(71)))?;
            ctx.request_redraw();
            return Ok(());
        }
        if self.waker.is_none() {
            self.waker = ctx.wake_handle()
        }
        design::use_theme(&self.scene);
        self.devices.start(ctx.wake_handle());
        if self.watch.as_ref().is_none_or(|w| w.path != self.dir)
            && let Some(wake) = ctx.wake_handle()
        {
            self.watch = Some(watch::Watch::new(self.dir.clone(), wake));
        }
        self.wide = ctx.inner_size()[0] >= 760.;
        self.columns = ((ctx.inner_size()[0] - if self.wide { 222. } else { 30. }) / 126.)
            .floor()
            .clamp(2., 14.) as usize;
        let trash = self.in_trash();
        if !trash {
            self.trash.confirm = None
        }
        ctx.set_title(format!(
            "{} | {}",
            self.picker
                .as_ref()
                .map_or("Knave Files", |p| p.title.as_str()),
            if trash {
                "Trash".to_owned()
            } else {
                self.dir.display().to_string()
            }
        ));
        if self.editing_path && !self.path_fresh && self.scene.focus() != Some(ElementId(109)) {
            // The input lost focus since the last frame: give the crumbs back.
            self.editing_path = false
        }
        let (list, _, sort) = self.prefs();
        let mut root = vec![self.toolbar(ctx.inner_size()[0], list, sort)];
        self.places = vec![home(), home().join("Downloads"), "/".into()];
        self.places.extend(self.prefs.pins.iter().cloned());
        // Mounted devices are places too, listed in the Devices section.
        let saved_end = self.places.len();
        self.places
            .extend(self.devices.mounts().map(Path::to_path_buf));
        let mut side = vec![Element::sidebar_heading(5, "Places")];
        for (i, p) in self.places.iter().take(saved_end.min(500)).enumerate() {
            if i == 2 {
                if self.picker.is_none() {
                    side.push(self.place(51, "Trash", trash).drop_target())
                }
                side.push(Element::sidebar_heading(126, "Devices"));
            }
            if i == 3 {
                side.push(self.saved_heading())
            }
            let label = match i {
                0 => "Home".into(),
                2 => "File system".into(),
                _ => name(p),
            };
            let mut row = self
                .place(500 + i as u64, &label, self.dir == *p && !self.in_trash())
                .drop_target();
            if i >= 3 && self.picker.is_none() {
                row = context(
                    PIN_MENU + i as u64,
                    vec![
                        MenuItem::option(PIN_OPEN, "Open"),
                        MenuItem::Separator,
                        MenuItem::option(PIN_REMOVE, "Unpin"),
                    ],
                    row,
                    36.,
                )
            }
            side.push(row);
            if i == 2 {
                side.extend(self.device_rows(saved_end))
            }
        }
        if saved_end <= 3 {
            side.push(self.saved_heading());
        }
        if self.picker.is_none() {
            side.push(
                text(57, "Drop folders here to pin them")
                    .class("drop-hint")
                    .drop_target(),
            )
        }
        let mut body = vec![];
        if self.wide {
            body.push(
                scroll(
                    6,
                    panel(7, Flow::Column, side).layout(Layout {
                        flow: Flow::Column,
                        width: Length::Fill,
                        gap: 4.,
                        ..Default::default()
                    }),
                )
                .component(knave_ui::toolkit::ComponentKind::Sidebar)
                .semantics(
                    knave_ui::toolkit::Semantics::default()
                        .role(knave_ui::toolkit::Role::Navigation),
                )
                .layout(Layout {
                    width: Length::Px(193.),
                    height: Length::Fill,
                    ..Default::default()
                }),
            )
        }
        if self.mode == 0 {
            // Trashed files keep the previews made at their original location.
            let trashed = self.listings.get(&self.dir).map(|l| &l.trashed);
            self.previews.load(
                self.items.chunks(PAGE).nth(self.page).unwrap_or_default(),
                |e| {
                    trashed
                        .and_then(|t| t.get(&e.path))
                        .map(|t| t.original.clone())
                },
                ctx.wake_handle(),
            );
        }
        let mut entries = vec![];
        if list {
            entries.push(
                panel(
                    130,
                    Flow::Row,
                    vec![
                        text(131, "Name")
                            .class("muted")
                            .layout(Layout::new().width(Length::Fill)),
                        text(132, if trash { "Original location" } else { "Size" })
                            .class("muted")
                            .layout(Layout::new().width(Length::Px(if trash {
                                230.
                            } else {
                                96.
                            }))),
                        text(133, if trash { "Deleted" } else { "Modified" })
                            .class("muted")
                            .layout(Layout::new().width(Length::Px(165.))),
                    ],
                )
                .class("columns"),
            );
        }
        for (i, e) in self
            .items
            .iter()
            .enumerate()
            .skip(self.page * PAGE)
            .take(if self.mode == 0 { PAGE } else { 0 })
        {
            let label = self.display_name(e);
            let preview = self.previews.get(e.id);
            let mut el = Element::new(
                1000 + i as u64,
                Widget::Selectable {
                    label: String::new(),
                    selected: self.selected.contains(&i),
                },
            )
            .class(if e.folder { "folder" } else { "file" })
            .layout(Layout {
                width: Length::Fill,
                flow: if list { Flow::Row } else { Flow::Column },
                align: Align::Center,
                gap: 4.,
                height: Length::Px(if list { 40. } else { 108. }),
                ..Default::default()
            })
            .children(vec![
                design::item(1000000000 + 2 * i as u64, e, list, preview.clone()),
                text(1000000001 + 2 * i as u64, label)
                    .text_wrap(knave_ui::TextWrap::None)
                    .ellipsize(true)
                    .layout(Layout::new().width(Length::Fill))
                    .class(if list { "list-name" } else { "grid-name" }),
            ])
            .drag_source(e.id, name(&e.path))
            .drag_image(design::image(e, preview));
            if self
                .inline
                .rename
                .as_ref()
                .is_some_and(|r| r.path == e.path)
            {
                el.children[1] = self.rename_field(list)?;
            }
            if list {
                let date = chrono::DateTime::from_timestamp(e.modified as i64, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%b %e, %Y  %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                // The Trash shows where an item came from instead of its size.
                let (first, date, first_width) = match self.trash_cells(e) {
                    Some((location, deleted)) => (location, deleted, 230.),
                    None if e.folder => ("—".to_owned(), date, 96.),
                    None => (size(e.size), date, 96.),
                };
                el.children.push(
                    text(2000000000 + 2 * i as u64, first)
                        .class("muted")
                        .text_wrap(knave_ui::TextWrap::None)
                        .ellipsize(true)
                        .layout(Layout::new().width(Length::Px(first_width))),
                );
                el.children.push(
                    text(2000000001 + 2 * i as u64, date)
                        .class("muted")
                        .layout(Layout::new().width(Length::Px(165.))),
                );
            }
            el = el.tooltip(
                self.trash_info(&e.path)
                    .map_or_else(|| name(&e.path), |t| t.original.display().to_string()),
            );
            if e.folder && !trash {
                el = el.drop_target()
            }
            if self.cut && self.clip.contains(&e.path) {
                el = el.class("cut")
            }
            let owner = 60000 + (i % PAGE) as u64;
            let height = if list { 40. } else { 108. };
            if self.picker.is_some() {
                if !e.folder {
                    el = context(owner, menu(&[39]), el, height);
                }
            } else {
                el = if trash {
                    context(owner, trash::item_menu(), el, height)
                } else {
                    let mut items = menu(&[35, 39, 37, 0, 21, 20, 34, 0, 17]);
                    if e.folder {
                        let pinned = self.prefs.pins.contains(&e.path);
                        items.push(MenuItem::option(
                            27,
                            if pinned { "Unpin" } else { "Pin to sidebar" },
                        ));
                    }
                    items.extend(menu(&[0, 23, 24, 0, 18]));
                    context(owner, items, el, height)
                };
            }
            entries.push(el)
        }
        if self.items.is_empty() {
            entries.push(text(8, self.empty_text()))
        }
        let flow = if list {
            Flow::Column
        } else {
            Flow::Grid {
                columns: self.columns,
            }
        };
        let mut content = panel(9, flow, entries).class(if list { "rows" } else { "contents" });
        if self.mode != 0 {
            let prompt = match self.mode {
                53 => "A file with this name exists. Replace it?",
                24 => "Permanently delete selection? Type DELETE",
                48 => "Destination already exists",
                42 => "Commands",
                _ => "Settings",
            };
            let mut fields = vec![text(70, prompt).class("heading")];
            if self.mode == 53 {
                fields.push(text(77, &self.save_name));
                fields.push(btn(98, "Replace"))
            } else if self.mode == 48 {
                if let Some(c) = &self.conflict {
                    fields.push(text(149, c.path.display().to_string()));
                    match c.kind {
                        conflict::Kind::Merge => {
                            fields.push(text(150,"Review matching files individually. Unrelated items stay in place."));
                            fields.push(btn(55, "Merge folders"))
                        }
                        conflict::Kind::Replace => {
                            fields.push(text(
                                150,
                                "Replacing this file makes the entire batch irreversible.",
                            ));
                            fields.push(btn(56, "Replace file"))
                        }
                        _ => {}
                    }
                }
                fields.extend([btn(49, "Keep both"), btn(50, "Skip this item")]);
            } else {
                let mut edit = TextEdit::new(&self.input)?;
                edit.select_all();
                fields.push(
                    Element::new(71, Widget::TextInput(edit))
                        .layout(Layout::new().width(Length::Fill)),
                );
                fields.push(btn(73, "Confirm"))
            }
            fields.push(btn(74, "Cancel"));
            content = panel(75, Flow::Column, fields)
                .class("dialog")
                .layout(Layout {
                    width: Length::Fill,
                    max_width: Some(630.),
                    gap: 8.,
                    ..Default::default()
                })
        }
        let mut viewport = scroll(80, content);
        if self.mode == 0 && self.picker.is_none() {
            let mut container = if trash {
                context(59999, trash::background_menu(), viewport, 0.)
            } else {
                context(
                    59999,
                    menu(&[15, 16, 0, 22, 0, 19, 0, 29, 32]),
                    viewport,
                    0.,
                )
            };
            container.layout.height = Length::Fill;
            viewport = container;
        }
        if self.mode != 0 {
            viewport = viewport.layout(Layout {
                width: Length::Fill,
                height: Length::Fill,
                align: Align::Center,
                padding: 24.,
                ..Default::default()
            })
        }
        if self.mode == 0 && trash {
            viewport = self.with_trash_bar(viewport);
        }
        if self.mode == 0 {
            viewport = self.with_find_bar(viewport)?;
        }
        body.push(viewport);
        root.push(panel(81, Flow::Row, body).layout(Layout {
            flow: Flow::Row,
            width: Length::Fill,
            height: Length::Fill,
            gap: 0.,
            ..Default::default()
        }));
        for task in &self.workers {
            root.push(
                panel(
                    task.id,
                    Flow::Row,
                    vec![
                        text(task.id + 1, task.label())
                            .class("muted")
                            .ellipsize(true)
                            .text_wrap(knave_ui::TextWrap::None)
                            .layout(Layout::new().width(Length::Fill)),
                        btn(task.id + 2, "Cancel").layout(Layout::new().width(Length::Px(88.))),
                    ],
                )
                .class("transfer-row"),
            );
        }
        let free = rustix::fs::statvfs(&self.dir)
            .map(|v| size(v.f_bavail * v.f_frsize))
            .unwrap_or_default();
        let mut footer = vec![
            text(82, self.footer_label())
                .class("muted")
                .layout(Layout::new().width(Length::Fill)),
            text(86, format!("{free} free"))
                .class("muted")
                .layout(Layout::new().width(Length::Px(122.))),
        ];
        if self.items.len() > PAGE {
            footer.extend([btn(83, "Previous"), btn(84, "Next")])
        }
        if let Some(request) = &self.picker
            && self.mode == 0
        {
            if !request.choices.is_empty() {
                root.push(picker::choice_bar(request))
            }
            root.push(self.picker_bar(request)?)
        }
        root.push(panel(85, Flow::Row, footer).class("footer"));
        if self.view_menu {
            root.push(self.view_popover(ctx.inner_size()));
        }
        let main = panel(1, Flow::Column, root)
            .layout(Layout {
                height: Length::Fill,
                width: Length::Fill,
                gap: 0.,
                ..Default::default()
            })
            .class("root");
        self.scene.replace(self.with_undo(main, ctx))?;
        if self.undo.is_some() {
            self.scene.set_focus(None)?
        } else if !matches!(self.mode, 0 | 18 | 48 | 53) {
            self.scene.set_focus(Some(ElementId(71)))?
        } else if self.inline.rename.is_some() {
            self.focus_rename()?
        } else if self.editing_path && self.path_fresh {
            self.scene.set_focus(Some(ElementId(109)))?;
            self.path_fresh = false
        } else if self.mode == 0
            && let Some(bar) = &mut self.bar
            && std::mem::take(&mut bar.focus)
        {
            self.scene.set_focus(Some(ElementId(findbar::INPUT)))?
        }
        ctx.request_redraw();
        Ok(())
    }
    /// The "Pinned" sidebar heading; dropping folders on it pins them.
    fn saved_heading(&self) -> Element {
        let heading = Element::sidebar_heading(127, "Pinned");
        if self.picker.is_none() {
            heading.drop_target()
        } else {
            heading
        }
    }
    fn transfer(&mut self, batch: Vec<Op>, ctx: &AppContext) -> AppResult {
        self.conflict = conflict::Conflict::next(&batch)?;
        if self.conflict.is_some() {
            self.pending = batch;
            self.mode = 48
        } else if !batch.is_empty() {
            self.run(Job::Run(batch), ctx)?
        } else {
            self.consuming_cut = false
        }
        Ok(())
    }
    fn run(&mut self, job: Job, ctx: &AppContext) -> AppResult {
        self.run_in(state(), job, ctx)
    }
    /// Runs `job` against the history kept in `dir`.
    fn run_in(&mut self, dir: PathBuf, job: Job, ctx: &AppContext) -> AppResult {
        let history = matches!(job, Job::Undo | Job::Redo | Job::Branch(_));
        let cut = std::mem::take(&mut self.consuming_cut).then(|| self.clipboard.clone());
        if self.workers.len() >= 3 {
            return Err("Three operations are already running".into());
        }
        if !self.workers.is_empty() && (history || self.workers.iter().any(|w| w.history)) {
            return Err("Wait for current operations before changing history".into());
        }
        let label = match &job {
            Job::Run(ops) => match ops.first() {
                Some(Op::Copy(a, b)) => {
                    format!("Copy {} to {}", name(a), b.parent().unwrap_or(b).display())
                }
                Some(Op::Move(a, b)) => {
                    format!("Move {} to {}", name(a), b.parent().unwrap_or(b).display())
                }
                Some(Op::Trash(a)) => format!("Trash {}", name(a)),
                Some(Op::Delete(a)) => format!("Delete {}", name(a)),
                Some(Op::Restore(a, _)) => format!("Restore {}", name(a)),
                _ => "File operation".into(),
            },
            Job::Desktop(action) => action.label.clone(),
            Job::Undo => "Undo".into(),
            Job::Redo => "Redo".into(),
            Job::Branch(id) => format!("Switch to state #{id}"),
        };
        let (tx, rx) = mpsc::channel();
        self.history_error = None;
        let progress = Arc::new(ops::Progress {
            wake: ctx.wake_handle(),
            ..Default::default()
        });
        self.workers.push(Worker {
            id: self.next_worker,
            name: label,
            rx,
            progress: progress.clone(),
            history,
            cut,
            follow: None,
        });
        self.next_worker += 3;
        let wake = ctx.wake_handle();
        std::thread::spawn(move || {
            let _ = tx.send(ops::work(&dir, job, &progress));
            if let Some(w) = wake {
                w.wake();
            }
        });
        self.status = "Working…".into();
        Ok(())
    }
    fn save(&self) -> AppResult {
        fs::create_dir_all(state())?;
        let mut f = tempfile::NamedTempFile::new_in(state())?;
        serde_json::to_writer(&mut f, &self.prefs)?;
        f.persist(state().join("preferences.json"))?;
        Ok(())
    }
    /// Go to the location typed into the path bar, resolving `~` and relative paths.
    fn go_to(&mut self, s: &str) -> AppResult {
        let p = if s == "~" {
            home()
        } else if let Some(rest) = s.strip_prefix("~/") {
            home().join(rest)
        } else {
            self.dir.join(s)
        };
        self.open(p.canonicalize()?, true)
    }
    fn submit(&mut self, ctx: &mut AppContext) -> AppResult {
        let mode = std::mem::take(&mut self.mode);
        let s = std::mem::take(&mut self.input);
        match mode {
            24 if s == "DELETE" => self.run(
                Job::Run(self.paths().into_iter().map(Op::Delete).collect()),
                ctx,
            )?,
            _ => {}
        }
        Ok(())
    }
    fn command(&mut self, id: u64, ctx: &mut AppContext) -> AppResult {
        if findbar::owns(id) {
            self.bar_command(id, ctx);
            return Ok(());
        }
        if viewopts::opens(id) {
            return self.open_view_options(ctx);
        }
        if viewopts::owns(id) {
            return self.view_command(id);
        }
        if devices::is_mount_row(id) {
            return self.mount_device(id, ctx);
        }
        self.status.clear();
        if self.picker.is_some() {
            match id {
                94 => {
                    ctx.close();
                    return Ok(());
                }
                95 => return self.accept(ctx, false),
                98 if self.mode == 53 => return self.accept(ctx, true),
                35 => {
                    let paths = self.paths();
                    if paths.is_empty() {
                        return Ok(());
                    }
                    let picker = self.picker.as_ref().unwrap();
                    if paths.len() == 1 && paths[0].is_dir() {
                        return self.open(paths.into_iter().next().unwrap(), true);
                    }
                    if picker.directory {
                        if paths.len() > 1 && paths.iter().all(|p| p.is_dir()) {
                            return self.accept(ctx, false);
                        }
                        return Ok(());
                    }
                    return self.accept(ctx, false);
                }
                10..=15
                | 29
                | 31
                | 33
                | 39
                | 40
                | 41
                | 43
                | 44
                | 108
                | 73
                | 74
                | 83
                | 84
                | 100..=107
                | 500.. => {}
                _ => return Ok(()),
            }
        }
        if self.mode == 42 {
            if id == 74 {
                self.mode = 0;
                self.input.clear();
                return Ok(());
            }
            let chosen = if id == 73 {
                self.matches().get(self.highlight).map(|v| v.0)
            } else {
                id.checked_sub(200)
                    .filter(|n| COMMANDS.iter().any(|(k, _)| k == n))
            };
            let Some(chosen) = chosen else { return Ok(()) };
            self.prefs.recent.retain(|n| *n != chosen);
            self.prefs.recent.insert(0, chosen);
            self.prefs.recent.truncate(3);
            self.save()?;
            self.mode = 0;
            return self.command(chosen, ctx);
        }
        if let Some(result) = self.trash_command(id, ctx) {
            return result;
        }
        if id == 42 {
            self.highlight = 0
        }
        if id == 54 {
            self.prefs.folders.entry(self.dir.clone()).or_default().sort = Some(0);
            self.save()?;
            self.arrange(false);
            return Ok(());
        }
        if id == 73 {
            return self.submit(ctx);
        }
        if self.mode == 48 && !matches!(id, 49 | 50 | 55 | 56) {
            self.pending.clear();
            self.conflict = None;
            self.consuming_cut = false
        }
        self.mode = 0;
        self.editing_path = false;
        self.input.clear();
        let paths = self.paths();
        let one = paths.first().cloned().unwrap_or_else(|| self.dir.clone());
        let (list, hidden, _) = self.prefs();
        match id {
            10 => {
                if let Some(p) = self.back.pop() {
                    self.forward.push(self.dir.clone());
                    self.open(p, false)?
                }
            }
            11 => {
                if let Some(p) = self.forward.pop() {
                    self.back.push(self.dir.clone());
                    self.open(p, false)?
                }
            }
            12 => {
                if let Some(p) = self.dir.parent() {
                    self.open(p.to_owned(), true)?
                }
            }
            13 => {
                if let Some(bar) = &mut self.bar {
                    bar.searched = None
                }
                self.read()?
            }
            14 | 31 => {
                self.open_bar(if id == 14 {
                    findbar::Kind::Names
                } else {
                    findbar::Kind::Contents
                });
                if let Some(bar) = &mut self.bar {
                    bar.focus = true
                }
            }
            44 | 108 => {
                self.editing_path = true;
                self.path_fresh = true;
                self.input = self.dir.display().to_string();
            }
            15 | 16 => self.create_inline(id == 15, ctx)?,
            17 => self.start_rename()?,
            24 | 42 => {
                if id == 24 && paths.is_empty() {
                    return Err("Select items to delete".into());
                }
                self.mode = id;
                self.input = String::new()
            }
            18 => {
                let targets = if paths.is_empty() {
                    vec![self.dir.clone()]
                } else {
                    paths
                };
                self.properties = Some(properties::Properties::start(targets, ctx)?);
            }
            39 => self.start_preview(ctx),
            19 => {
                Command::new(env::var_os("TERMINAL").unwrap_or_else(|| "kitty".into()))
                    .current_dir(&self.dir)
                    .spawn()?;
            }
            20 | 21 | 34 => {
                if paths.is_empty() {
                    return Err("Select a file".into());
                }
                self.clipboard = paths
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.ownership = if id != 34 && env::var_os("WAYLAND_DISPLAY").is_some() {
                    clipboard::offer(&paths, id == 21, &self.clipboard, ctx.wake_handle()).ok()
                } else {
                    None
                };
                if self.ownership.is_none() {
                    ctx.clipboard_store(self.clipboard.clone())?;
                }
                self.clip = paths;
                self.cut = id == 21;
                self.status = if self.cut { "Cut" } else { "Copied" }.into()
            }
            22 | 36 => {
                let external = clipboard::read();
                let data = if external.is_some() {
                    String::new()
                } else {
                    ctx.clipboard_load()?
                };
                let local = data == self.clipboard && !self.clip.is_empty();
                let moving = external.as_ref().map_or(local && self.cut, |(_, cut)| *cut);
                let src = if let Some((paths, _)) = external {
                    paths
                } else if local {
                    self.clip.clone()
                } else {
                    data.lines()
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                        .collect()
                };
                if src.is_empty() {
                    return Err("Clipboard contains no files".into());
                }
                let mut batch = vec![];
                for a in src {
                    let mut b = self.dir.join(a.file_name().ok_or("Invalid source")?);
                    if id == 36 {
                        batch.push(Op::Link(a, b))
                    } else if moving {
                        batch.push(Op::Move(a, b))
                    } else {
                        if a == b {
                            b = self.dir.join(format!("Copy of {}", name(&a)))
                        }
                        batch.push(Op::Copy(a, b))
                    }
                }
                self.consuming_cut = moving && id == 22;
                self.transfer(batch, ctx)?
            }
            49 | 50 | 55 | 56 => {
                let mut batch = std::mem::take(&mut self.pending);
                self.conflict
                    .take()
                    .ok_or("No active conflict")?
                    .resolve(&mut batch, id)?;
                self.transfer(batch, ctx)?
            }
            23 => self.run(Job::Run(paths.into_iter().map(Op::Trash).collect()), ctx)?,
            25 => self.run(Job::Undo, ctx)?,
            26 => self.run(Job::Redo, ctx)?,
            27 => {
                let set = &mut self.prefs.pins;
                if set.contains(&one) {
                    set.retain(|p| p != &one)
                } else if one.is_dir() {
                    set.push(one)
                } else {
                    return Err("Only folders can be pinned".into());
                }
                self.save()?
            }
            29 | 30 | 40 => {
                let p = self.prefs.folders.entry(self.dir.clone()).or_default();
                match id {
                    29 => p.hidden = Some(!hidden),
                    30 => *p = Pref::default(),
                    _ => p.list = Some(!list),
                }
                self.save()?;
                self.arrange(false);
            }
            37 => desktop::open_with(&mut self.bus, &one)?,
            38 => self.open_undo(),
            51 => self.open_trash()?,
            33 => {
                if let Some(picker) = &self.picker {
                    if !picker.multiple {
                        return Ok(());
                    }
                    self.selected = self
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.folder == picker.directory)
                        .map(|(i, _)| i)
                        .collect();
                } else {
                    self.selected = (0..self.items.len()).collect();
                }
                self.anchor = self.selected.first().copied();
                self.cursor = self.selected.last().copied();
            }
            35 => {
                if !paths.is_empty() {
                    self.open(one, true)?
                }
            }
            43 => {
                if let Some(s) = self.search.take() {
                    s.cancel.store(true, Ordering::Relaxed);
                    self.status = "Search cancelled".into()
                }
            }
            57 => self.command(27, ctx)?,
            74 => {
                self.selected.clear();
                self.anchor = None;
                self.cursor = None
            }
            83 => self.page = self.page.saturating_sub(1),
            84 => {
                if (self.page + 1) * PAGE < self.items.len() {
                    self.page += 1
                }
            }
            100..=107 => {
                if let Some(p) = self.dir.ancestors().nth((id - 100) as usize) {
                    self.open(p.to_owned(), true)?
                }
            }
            200..=299 => self.command(id - 200, ctx)?,
            500..=999 => self.open(self.places[(id - 500) as usize].clone(), true)?,
            1000.. => {
                let i = (id - 1000) as usize;
                if i >= self.items.len() {
                    return Ok(());
                }
                if self.picker.as_ref().is_none_or(|p| p.multiple)
                    && (self.modifiers.control || self.modifiers.shift)
                {
                    self.select_index(i, self.modifiers.shift, self.modifiers.control);
                } else {
                    let already_only = self.selected.len() == 1 && self.selected.contains(&i);
                    if let Some(picker) = &self.picker {
                        if !self.items[i].folder {
                            if picker.save {
                                if !picker.files.is_empty() {
                                    self.select_index(i, false, false);
                                    return Ok(());
                                }
                                self.save_name = name(&self.items[i].path);
                            } else if picker.directory {
                                self.select_index(i, false, false);
                                return Ok(());
                            }
                            if already_only {
                                return self.accept(ctx, false);
                            }
                        } else if already_only {
                            return self.open(self.items[i].path.clone(), true);
                        }
                        self.select_index(i, false, false);
                    } else if already_only {
                        self.open(self.items[i].path.clone(), true)?
                    } else {
                        self.select_index(i, false, false)
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn dispatch(&mut self, id: u64, ctx: &mut AppContext) -> AppResult {
        if id >= 9000000000 {
            if let Some(worker) = self.workers.iter().find(|w| w.id + 2 == id) {
                worker.progress.cancelled.store(true, Ordering::Relaxed);
                self.scene
                    .set_text(ElementId(worker.id + 1), worker.label())?;
                ctx.request_redraw();
            }
            return Ok(());
        }
        if self.undo.is_some() {
            return self.undo_dispatch(id, ctx);
        }
        if self.preview.take().is_some() {
            self.mode = 0;
            return self.render(ctx);
        }
        if self.properties.take().is_some() {
            return self.render(ctx);
        }
        if self.mode == 0
            && self.picker.is_none()
            && (1000..1000 + self.items.len() as u64).contains(&id)
        {
            let index = (id - 1000) as usize;
            let toggle = self.modifiers.control;
            let extend = self.modifiers.shift;
            if toggle || extend || self.selected.len() != 1 || !self.selected.contains(&index) {
                let previous = self.selected.clone();
                self.select_index(index, extend, toggle);
                return self.update_selection(previous, ctx);
            }
        }
        let picker_item = self.picker.is_some()
            && self.mode == 0
            && (1000..1000 + self.items.len() as u64).contains(&id);
        if let Err(e) = self.command(id, ctx) {
            self.status = e.to_string()
        }
        if picker_item {
            let _ = self.scene.set_focus(None);
        }
        self.render(ctx)
    }
}
impl Application for Files {
    fn drag_uris(&mut self, source: ElementId) -> Option<(Vec<u8>, u8)> {
        if self.picker.is_some() || self.in_trash() {
            return None;
        }
        let i = source.0.checked_sub(1000)? as usize;
        let paths = if self.selected.contains(&i) {
            self.paths()
        } else {
            vec![self.items.get(i)?.path.clone()]
        };
        let bytes = paths
            .iter()
            .map(|p| format!("{}\r\n", clipboard::uri(p)))
            .collect::<String>()
            .into_bytes();
        Some((
            bytes,
            u8::from(self.modifiers.control) | u8::from(self.modifiers.shift) << 1,
        ))
    }
    fn drop_uris(
        &mut self,
        bytes: Vec<u8>,
        private: bool,
        point: [f32; 2],
        ctx: &mut AppContext,
    ) -> AppResult {
        if self.picker.is_some() || self.mode != 0 {
            return Ok(());
        }
        let (flags, data) = if private {
            let Some((&flags, data)) = bytes.split_first() else {
                return Ok(());
            };
            (flags, data)
        } else {
            (1, bytes.as_slice())
        };
        let Ok(data) = std::str::from_utf8(data) else {
            return Ok(());
        };
        let paths = data
            .lines()
            .filter_map(clipboard::decode)
            .collect::<Vec<_>>();
        if paths.is_empty() {
            self.status = "Only local file URLs are supported".into();
            return self.render(ctx);
        }
        let hit = |id| {
            self.scene.bounds(ElementId(id)).is_some_and(|r| {
                point[0] >= r.x
                    && point[0] < r.x + r.width
                    && point[1] >= r.y
                    && point[1] < r.y + r.height
            })
        };
        // Dropping on the Trash view trashes, like dropping on the sidebar's row.
        let on_place = (0..self.places.len().min(500)).any(|i| hit(500 + i as u64));
        if hit(51) || hit(57) || hit(127) || (self.in_trash() && !on_place) {
            if hit(57) || hit(127) {
                for path in paths.into_iter().filter(|p| p.is_dir()) {
                    if !self.prefs.pins.contains(&path) {
                        self.prefs.pins.push(path)
                    }
                }
                if let Err(e) = self.save() {
                    self.status = e.to_string()
                }
            } else if private {
                if let Err(e) = self.run(Job::Run(paths.into_iter().map(Op::Trash).collect()), ctx)
                {
                    self.status = e.to_string()
                }
            } else {
                self.status = "Only Files windows can move items to Trash".into();
            }
            return self.render(ctx);
        }
        let mut dest = self.dir.clone();
        for (i, e) in self
            .items
            .iter()
            .enumerate()
            .skip(self.page * PAGE)
            .take(PAGE)
        {
            if e.folder && hit(1000 + i as u64) {
                dest = e.path.clone();
                break;
            }
        }
        for (i, p) in self.places.iter().enumerate().take(500) {
            if hit(500 + i as u64) && p.is_dir() {
                dest = p.clone();
                break;
            }
        }
        let mods = KeyModifiers {
            control: flags & 1 != 0,
            shift: flags & 2 != 0,
            ..Default::default()
        };
        if let Err(e) =
            selection::drop_batch(paths, &dest, mods).and_then(|batch| self.transfer(batch, ctx))
        {
            self.status = e.to_string()
        }
        self.render(ctx)
    }

    fn modifiers_changed(&mut self, mods: KeyModifiers) {
        self.modifiers = mods
    }
    fn refresh_theme(
        &mut self,
        _text: &mut dyn knave_ui::toolkit::TextMeasurer,
        ctx: &mut AppContext,
    ) -> AppResult {
        self.render(ctx)
    }

    fn resized(&mut self, ctx: &mut AppContext) -> AppResult {
        self.render(ctx)
    }

    fn scene(&mut self) -> &mut Scene {
        &mut self.scene
    }
    fn pointer(&mut self, input: &Input, ctx: &mut AppContext) -> AppResult<bool> {
        if self.undo.is_some() {
            return Ok(false);
        }
        if let Input::PointerDown(p) = input
            && self.rename_pointer(*p, ctx)?
        {
            return Ok(true);
        }
        self.marquee_pointer(input, ctx)
    }
    fn overlay(&mut self) -> Vec<knave_ui::DisplayCommand> {
        self.marquee_overlay()
    }
    fn ready(&mut self, _: &mut dyn TextMeasurer, ctx: &mut AppContext) -> AppResult {
        self.render(ctx)
    }
    fn action(&mut self, a: Action, ctx: &mut AppContext) -> AppResult {
        if self.rename_action(&a, ctx)? {
            return Ok(());
        }
        if self.editing_path
            && self.scene.focus() != Some(ElementId(109))
            && !matches!(&a, Action::Submitted(ElementId(109), _))
        {
            // Anything that happens after the path input lost focus cancels the edit.
            self.editing_path = false;
            self.render(ctx)?
        }
        match a {
            Action::Submitted(ElementId(109), s) => {
                match self.go_to(&s) {
                    Ok(()) => self.editing_path = false,
                    Err(e) => self.status = e.to_string(),
                }
                self.render(ctx)?
            }
            Action::TextChanged(ElementId(96), s)
            | Action::Cut {
                id: ElementId(96),
                text: s,
                ..
            } => self.save_name = s,
            Action::Submitted(ElementId(96), s) => {
                self.save_name = s;
                self.dispatch(95, ctx)?
            }
            Action::Drop { .. } if self.picker.is_some() => {}
            Action::Toggled(ElementId(id @ 8000000000..=8000000031), checked) => {
                if let Some(choice) = self
                    .picker
                    .as_mut()
                    .and_then(|p| p.choices.get_mut((id - 8000000000) as usize))
                    && choice.options.is_empty()
                {
                    choice.value = checked.to_string();
                    self.render(ctx)?;
                }
            }
            Action::Selected(ElementId(id @ 8000000000..=8000000031), selected) => {
                if let Some(choice) = self
                    .picker
                    .as_mut()
                    .and_then(|p| p.choices.get_mut((id - 8000000000) as usize))
                    && let Some((value, _)) = selected
                        .checked_sub(1)
                        .and_then(|n| choice.options.get(n as usize))
                {
                    choice.value = value.clone();
                    self.scene.set_focus(None)?;
                    self.render(ctx)?;
                }
            }
            Action::Selected(ElementId(99), id) => {
                if let Some(picker) = &mut self.picker
                    && id > 0
                    && id as usize <= picker.filters.len()
                {
                    picker.current = Some(id as usize - 1);
                    self.scene.set_focus(None)?;
                    self.arrange(false);
                    self.render(ctx)?;
                }
            }
            Action::Selected(ElementId(owner), devices::UNMOUNT)
                if devices::menu_owner(owner).is_some() =>
            {
                if let Some(k) = devices::menu_owner(owner)
                    && let Err(e) = self.unmount_device(k, ctx)
                {
                    self.status = e.to_string()
                }
                self.render(ctx)?
            }
            Action::Selected(ElementId(owner @ PIN_MENU..=PIN_MENU_END), id) => {
                let place = self.places.get((owner - PIN_MENU) as usize).cloned();
                if let Some(place) = place {
                    if id == PIN_REMOVE {
                        self.prefs.pins.retain(|p| *p != place);
                        if let Err(e) = self.save() {
                            self.status = e.to_string()
                        }
                    } else if let Err(e) = self.open(place, true) {
                        self.status = e.to_string()
                    }
                }
                self.render(ctx)?
            }
            Action::Selected(ElementId(owner @ 59999..=60239), id) => {
                if owner != 59999 {
                    let i = self.page * PAGE + (owner - 60000) as usize;
                    if i >= self.items.len() {
                        return Ok(());
                    }
                    if !self.selected.contains(&i) {
                        self.selected = BTreeSet::from([i]);
                        self.cursor = Some(i)
                    }
                }
                self.dispatch(id, ctx)?
            }
            Action::DragBegan { source, payload } => {
                // Dragging part of a multi-selection carries the whole selection.
                if let Some(i) = source.0.checked_sub(1000).map(|i| i as usize)
                    && self.selected.len() > 1
                    && self.selected.contains(&i)
                    && let Some(e) = self.items.get(i)
                {
                    let image = design::image(e, self.previews.get(e.id));
                    self.scene.set_drag_source(
                        source,
                        Some(
                            DragSource::new(payload, format!("{} items", self.selected.len()))
                                .with_image(image),
                        ),
                    )?;
                    ctx.request_redraw();
                }
            }
            Action::Toggled(ElementId(id), _) if viewopts::owns(id) => self.dispatch(id, ctx)?,
            Action::PopupClosed(ElementId(viewopts::POPUP)) => {
                self.view_menu = false;
                self.render(ctx)?
            }
            Action::Activated(ElementId(id)) => self.dispatch(id, ctx)?,
            Action::TextChanged(ElementId(findbar::INPUT), s)
            | Action::Cut {
                id: ElementId(findbar::INPUT),
                text: s,
                ..
            } => {
                self.bar_text(s);
                self.render(ctx)?
            }
            Action::Submitted(ElementId(findbar::INPUT), s) => {
                self.bar_submit(s, ctx);
                self.render(ctx)?
            }
            Action::TextChanged(_, s) | Action::Cut { text: s, .. } => {
                self.input = s;
                if self.mode == 42 {
                    self.highlight = 0;
                    self.render(ctx)?
                }
            }
            Action::Submitted(_, s) => {
                self.input = s;
                self.dispatch(73, ctx)?
            }
            Action::Drop {
                payload,
                target: Some(ElementId(id)),
                ..
            } => {
                if let Err(e) = self.drop_items(payload, id, ctx) {
                    self.status = e.to_string()
                }
                self.render(ctx)?
            }
            _ => {}
        }
        Ok(())
    }
    fn wake(&mut self, text: &mut dyn TextMeasurer, ctx: &mut AppContext) -> AppResult {
        self.marquee_tick(text, ctx)?;
        if self.preview.as_mut().is_some_and(preview::Preview::collect)
            || self
                .properties
                .as_mut()
                .is_some_and(properties::Properties::collect)
        {
            self.render(ctx)?
        }
        if self.devices_wake(ctx) {
            self.render(ctx)?
        }
        if self.previews.collect() && self.mode == 0 {
            self.render(ctx)?
        }
        if self.finish_scan() && self.mode == 0 {
            self.render(ctx)?
        }
        // A change on disk only offers a refresh; the user decides when to reload.
        if self.watch.as_ref().is_some_and(|w| w.take())
            && self.scan.is_none()
            && self.search.is_none()
            && !self.filtered
            && self.status != LOADING
            && fs::metadata(&self.dir).and_then(|m| m.modified()).ok()
                != self.listings.get(&self.dir).and_then(|l| l.stamp)
        {
            self.status = CHANGED.into();
            if self.mode == 0 {
                self.scene.set_text(ElementId(82), self.footer_label())?;
                ctx.request_redraw();
            }
        }
        if self
            .ownership
            .as_ref()
            .is_some_and(|o| !o.load(Ordering::Acquire))
        {
            self.ownership = None;
            self.cut = false;
            self.clip.clear();
            self.render(ctx)?;
        }
        if let Some(result) = self.search.as_ref().and_then(|s| s.rx.try_recv().ok()) {
            let query = self.search.take().unwrap().query;
            match result {
                Ok(mut items) => {
                    if let Some(matcher) = picker::Matcher::new(self.picker.as_ref()) {
                        items.retain(|e| matcher.accepts(e));
                    }
                    self.items = items;
                    self.filtered = true;
                    self.reset();
                    self.status.clear();
                    if let Some(bar) = &mut self.bar {
                        bar.searched = Some(query)
                    }
                }
                Err(e) => self.status = e.to_string(),
            }
            self.render(ctx)?;
        }
        let mut completed = Vec::new();
        let mut followed = Vec::new();
        self.workers.retain(|w| {
            let result = match w.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(std::io::Error::other("Operation interrupted"))
                }
                Err(mpsc::TryRecvError::Empty) => return true,
            };
            if result.is_ok() {
                followed.push(w.follow.clone())
            }
            completed.push((
                w.history,
                w.progress.cancelled.load(Ordering::Relaxed),
                w.cut.clone(),
                result,
            ));
            false
        });
        if self.mode != 42 && self.preview.is_none() && self.properties.is_none() {
            for w in &self.workers {
                let id = ElementId(w.id + 1);
                let label = w.label();
                if matches!(self.scene.widget(id),Some(Widget::Text(old)) if *old!=label) {
                    self.scene.set_text(id, label)?;
                    ctx.request_redraw();
                }
            }
        }
        let refresh = !completed.is_empty();
        for follow in followed {
            self.followed(follow)
        }
        for (history, cancelled, cut, r) in completed {
            if history
                && let Err(e) = &r
                && !cancelled
            {
                self.history_error = Some(e.to_string());
                if self.mode == 0 {
                    self.open_undo();
                }
            }
            if cut.as_ref() == Some(&self.clipboard) && self.cut {
                self.clip.retain(|p| p.symlink_metadata().is_ok());
                if self.clip.is_empty() {
                    self.cut = false;
                    if ctx.clipboard_load().ok().as_ref() == Some(&self.clipboard) {
                        let _ = ctx.clipboard_store(String::new());
                    }
                }
            }
            if r.is_err() || self.status == "Working…" {
                self.status = r.unwrap_or_else(|e| e.to_string());
            }
        }
        if refresh {
            if self.mode == 0
                && self.search.is_none()
                && !self.filtered
                && let Err(e) = self.read()
            {
                self.status = e.to_string()
            }
            self.render(ctx)?
        }
        self.rename_wake(text, ctx)
    }
    fn file_dropped(&mut self, p: PathBuf, ctx: &mut AppContext) -> AppResult {
        if self.picker.is_some() || self.in_trash() {
            return Ok(());
        }
        if let Some(n) = p.file_name() {
            let b = self.dir.join(n);
            if let Err(e) = self.transfer(vec![Op::Copy(p, b)], ctx) {
                self.status = e.to_string()
            }
            self.render(ctx)?
        }
        Ok(())
    }
    fn close_requested(&mut self, ctx: &mut AppContext) -> AppResult<bool> {
        if !self.workers.is_empty() {
            self.status = "Wait for the operation or cancel it".into();
            self.render(ctx)?;
            return Ok(false);
        }
        Ok(true)
    }
    fn shortcut(&mut self, e: &KeyEvent, ctx: &mut AppContext) -> AppResult<bool> {
        if !e.pressed {
            return Ok(false);
        }
        use Key::*;
        if self.preview.is_some() {
            if matches!(e.key, Escape | Space) {
                if !e.repeat {
                    self.dispatch(74, ctx)?;
                }
                return Ok(true);
            }
            return Ok(false);
        }
        // Focused file rows consume Space in the scene before key_event runs.
        if e.key == Space
            && !e.modifiers.control
            && !e.modifiers.alt
            && !e.modifiers.logo
            && self.mode == 0
            && !self.view_menu
            && !self.editing_path
            && self.undo.is_none()
            && self.properties.is_none()
            && self.inline.rename.is_none()
            && matches!(
                self.scene.focus(),
                Some(ElementId(id)) if (1000..1000 + self.items.len() as u64).contains(&id)
            )
        {
            if !e.repeat {
                self.start_preview(ctx);
                self.render(ctx)?;
            }
            return Ok(true);
        }
        Ok(false)
    }
    fn key_event(&mut self, e: &KeyEvent, ctx: &mut AppContext) -> AppResult<bool> {
        if !e.pressed {
            return Ok(false);
        }
        use Key::*;
        if self.preview.is_some() {
            if !e.repeat && matches!(e.key, Escape | Space) {
                self.dispatch(74, ctx)?
            }
            return Ok(true);
        }
        if self.properties.is_some() {
            if !e.repeat && e.key == Escape {
                self.dispatch(74, ctx)?
            }
            return Ok(true);
        }
        if self.view_menu && !e.repeat && e.key == Escape {
            self.close_view_options();
            self.render(ctx)?;
            return Ok(true);
        }
        if self.undo.is_some() && self.undo_key(e, ctx)? {
            return Ok(true);
        }
        if let Some(handled) = self.rename_key(e, ctx)? {
            return Ok(handled);
        }
        let shift = e.modifiers.shift;
        if self.mode == 42 {
            let n = self.matches().len().max(1);
            match e.key {
                Up => self.highlight = (self.highlight + n - 1) % n,
                Down => self.highlight = (self.highlight + 1) % n,
                Enter | Escape => {
                    self.dispatch(if e.key == Escape { 74 } else { 73 }, ctx)?;
                    return Ok(true);
                }
                _ => return Ok(false),
            }
            self.render(ctx)?;
            return Ok(true);
        }
        if self.editing_path {
            if self.scene.focus() != Some(ElementId(109)) {
                self.editing_path = false;
                self.render(ctx)?
            } else {
                if e.key == Escape {
                    self.editing_path = false;
                    self.render(ctx)?;
                    self.scene.set_focus(None)?;
                    return Ok(true);
                }
                // Typing, Enter and the clipboard belong to the path input.
                return Ok(false);
            }
        }
        if self.mode == 0 && self.bar.is_some() && e.key == Escape {
            if !e.repeat {
                self.close_bar(true);
                self.render(ctx)?
            }
            return Ok(true);
        }
        if self.mode == 0
            && !e.modifiers.control
            && !e.modifiers.alt
            && !e.modifiers.logo
            && !matches!(e.key, Space)
            && let Some(typed) = findbar::typed(e.text.as_deref())
            && !self
                .scene
                .focus()
                .and_then(|id| self.scene.widget(id))
                .is_some_and(|w| matches!(w, Widget::TextInput(_)))
        {
            // Typing in the file view filters the folder, like Nautilus.
            self.bar_type(typed);
            self.render(ctx)?;
            return Ok(true);
        }
        if self.picker.is_some() && self.mode == 0 {
            if e.key == Escape {
                ctx.close();
                return Ok(true);
            }
            if self.scene.focus() == Some(ElementId(96)) {
                return Ok(false);
            }
        }
        let id = if e.key == Escape {
            74
        } else if self.mode != 0 {
            return Ok(false);
        } else if e.modifiers.control {
            match e.key {
                Left => 10,
                Right => 11,
                Character(c) => match c {
                    'r' => 13,
                    'f' => 14,
                    'n' => 15,
                    'l' => 44,
                    'k' => 42,
                    'h' => 29,
                    'a' => 33,
                    'c' if shift => 34,
                    'c' => 20,
                    'x' => 21,
                    'v' => 22,
                    'z' | 'Z' if shift => 38,
                    'z' => 25,
                    'y' => 26,
                    'd' => 27,
                    'i' => 18,
                    '`' => 19,
                    _ => return Ok(false),
                },
                _ => return Ok(false),
            }
        } else {
            match e.key {
                Backspace => 12,
                Enter => 35,
                F5 => 13,
                F2 => 17,
                Delete if shift => 24,
                Delete => 23,
                ContextMenu => 42,
                Space => {
                    if e.repeat {
                        return Ok(true);
                    }
                    self.start_preview(ctx);
                    self.render(ctx)?;
                    return Ok(true);
                }
                Left | Right | Up | Down => {
                    let step = if self.prefs().0 {
                        1
                    } else {
                        self.columns as isize
                    };
                    let delta = match e.key {
                        Left => -1,
                        Right => 1,
                        Up => -step,
                        _ => step,
                    };
                    if !self.items.is_empty() {
                        let i = self.cursor.map_or(0, |i| {
                            i.saturating_add_signed(delta).min(self.items.len() - 1)
                        });
                        let previous = self.selected.clone();
                        let extend = shift && self.picker.as_ref().is_none_or(|p| p.multiple);
                        self.select_index(i, extend, false);
                        if self.page == i / PAGE && self.picker.is_none() && self.mode == 0 {
                            self.update_selection(previous, ctx)?
                        } else {
                            self.page = i / PAGE;
                            self.render(ctx)?
                        }
                        if self.mode == 0
                            && self.picker.is_none()
                            && let (Some(view), Some(item)) = (
                                self.scene.bounds(ElementId(80)),
                                self.scene.bounds(ElementId(1000 + i as u64)),
                            )
                        {
                            let delta = if item.y < view.y {
                                item.y - view.y
                            } else if item.y + item.height > view.y + view.height {
                                item.y + item.height - view.y - view.height
                            } else {
                                0.0
                            };
                            if delta != 0.0 {
                                self.scene.event(Input::Scroll {
                                    position: [view.x + 1.0, view.y + 1.0],
                                    delta: [0.0, delta],
                                });
                            }
                        }
                    }
                    return Ok(true);
                }
                _ => return Ok(false),
            }
        };
        self.dispatch(id, ctx)?;
        Ok(true)
    }
}
fn new_files(dir: PathBuf, picker: Option<picker::Picker>) -> AppResult<Files> {
    let save_name = picker
        .as_ref()
        .and_then(|r| r.name.clone())
        .unwrap_or_default();
    let mut scene = Scene::new(text(1, "Loading…"))?;
    scene.set_stylesheet(include_str!("style.css"))?;
    let mut app = Files {
        previews: Default::default(),
        watch: None,
        waker: None,
        marquee: None,
        listings: HashMap::new(),
        scan: None,
        shown: None,
        filtered: false,
        highlight: 0,
        picker,
        save_name,
        search: None,
        bar: None,
        pending: vec![],
        conflict: None,
        scene,
        dir,
        back: vec![],
        forward: vec![],
        items: vec![],
        selected: BTreeSet::new(),
        cursor: None,
        anchor: None,
        modifiers: KeyModifiers::default(),
        prefs: {
            let mut prefs: Settings = fs::read(state().join("preferences.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            // Bookmarks and pins were two lists; there is only "Pinned" now.
            for mark in std::mem::take(&mut prefs.marks) {
                if !prefs.pins.contains(&mark) {
                    prefs.pins.push(mark)
                }
            }
            prefs
        },
        mode: 0,
        input: String::new(),
        editing_path: false,
        path_fresh: false,
        status: String::new(),
        page: 0,
        clip: vec![],
        cut: false,
        ownership: None,
        clipboard: String::new(),
        workers: vec![],
        next_worker: 9000000000,
        places: vec![],
        wide: true,
        columns: 5,
        bus: None,

        history_error: None,
        consuming_cut: false,
        devices: Default::default(),
        trash: Default::default(),
        preview: None,
        properties: None,
        view_menu: false,
        inline: Default::default(),
        undo: None,
    };
    if let Err(e) = app.read() {
        app.status = e.to_string()
    }
    Ok(app)
}
/// The folder to open for a launch argument: a path or a `file://` URI, as
/// launchers pass with `%U`. A file opens the folder that holds it.
fn launch_dir(arg: &std::ffi::OsStr) -> PathBuf {
    let path = arg
        .to_str()
        .filter(|s| s.starts_with("file://"))
        .and_then(clipboard::decode)
        .unwrap_or_else(|| PathBuf::from(arg));
    if path.is_file() {
        path.parent().map_or_else(home, Path::to_path_buf)
    } else {
        path
    }
}
fn main() -> AppResult {
    let arg = env::args_os().nth(1);
    match arg.as_deref().and_then(|s| s.to_str()) {
        Some("--portal") => return chooser::serve(),
        Some("--version" | "-V") => {
            println!("knave-files {}", env!("KNAVE_DISPLAY_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!("knave-files [DIRECTORY | FILE | file:// URI]");
            return Ok(());
        }
        _ => {}
    }
    let picker: Option<picker::Picker> = if arg.as_deref() == Some(std::ffi::OsStr::new("--choose"))
    {
        Some(serde_json::from_reader(std::io::stdin().lock())?)
    } else {
        None
    };
    let dir = if let Some(request) = &picker {
        request
            .folder
            .clone()
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(home)
    } else {
        arg.map_or_else(home, |a| launch_dir(&a))
    }
    .canonicalize()?;
    let app = new_files(dir, picker)?;
    knave_app::run_with_options(
        theme::configure(
            WindowOptions::new("Knave Files", [1000., 670.])
                .min_size([680., 400.])
                .app_id("knave-files")
                .file_drag(app.picker.is_none())
                .portal_parent(app.picker.as_ref().and_then(|picker| picker.parent.clone())),
        ),
        app,
    )
}

#[cfg(test)]
mod perf {
    use super::*;
    use std::time::{Duration, Instant};

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
        view: wgpu::TextureView,
        painter: knave_renderer::WgpuPainter,
    }
    fn gpu(size: [u32; 2]) -> Gpu {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&Default::default())).expect("adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("device");
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let painter = knave_renderer::WgpuPainter::new(&device, &queue, format).expect("painter");
        Gpu {
            device,
            queue,
            view,
            painter,
        }
    }
    #[derive(Default)]
    struct Cost {
        event: Duration,
        paint: Duration,
        encode: Duration,
    }
    /// Mirrors the window host: event, layout + display list, GPU encode.
    fn frame(app: &mut Files, gpu: &mut Gpu, size: [f32; 2], input: Input, cost: &mut Cost) {
        let t = Instant::now();
        app.scene.layout(size, &mut gpu.painter);
        let _ = app.scene.event(input);
        cost.event += t.elapsed();
        let t = Instant::now();
        let list = app.scene.display_list(size, &mut gpu.painter).clone();
        cost.paint += t.elapsed();
        let t = Instant::now();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.painter
            .encode(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &gpu.view,
                (size[0] as u32, size[1] as u32),
                &list,
            )
            .unwrap();
        gpu.queue.submit([encoder.finish()]);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        cost.encode += t.elapsed();
    }
    fn report(name: &str, n: u32, c: &Cost, app: &Files) {
        let ms = |d: Duration| d.as_secs_f64() * 1000. / n as f64;
        let s = app.scene.stats();
        println!(
            "{name:12} per frame: event {:.2} ms  paint {:.2} ms  encode {:.2} ms   (layouts {} paints {} measured {} visible {})",
            ms(c.event),
            ms(c.paint),
            ms(c.encode),
            s.layouts,
            s.paints,
            s.measured_texts,
            s.visible_elements
        );
    }

    /// `KNAVE_FILES_BENCH_DIR=~/Downloads cargo test --release perf -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn interaction_cost() {
        let tmp;
        let dir = match env::var_os("KNAVE_FILES_BENCH_DIR") {
            Some(d) => PathBuf::from(d),
            None => {
                tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
                for i in 0..env::var("KNAVE_FILES_BENCH_N")
                    .ok()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(400)
                {
                    fs::write(tmp.path().join(format!("file number {i:04}.txt")), b"x").unwrap();
                }
                tmp.path().to_path_buf()
            }
        };
        let size = [1000f32, 670.];
        let mut gpu = gpu([1000, 670]);
        let mut app = new_files(dir.canonicalize().unwrap(), None).unwrap();
        if env::var_os("KNAVE_FILES_BENCH_LIST").is_some() {
            app.prefs.defaults.list = Some(true);
            app.prefs.folders.clear();
        }
        let mut ctx = AppContext::headless(size, 1.0);
        let t = Instant::now();
        app.render(&mut ctx).unwrap();
        let mut c = Cost::default();
        frame(
            &mut app,
            &mut gpu,
            size,
            Input::PointerMove([600., 300.]),
            &mut c,
        );
        println!(
            "items {}  initial render {:.1} ms",
            app.items.len(),
            t.elapsed().as_secs_f64() * 1000.
        );
        let n = 60;
        for (name, make) in [
            (
                "scroll",
                &(|i: u32| Input::Scroll {
                    position: [600., 300.],
                    delta: [0., if i % 40 < 20 { 30. } else { -30. }],
                }) as &dyn Fn(u32) -> Input,
            ),
            ("hover", &|i| {
                Input::PointerMove([300. + (i % 50) as f32 * 12., 200. + (i % 7) as f32 * 40.])
            }),
            ("idle", &|_| Input::PointerMove([600., 300.])),
            ("fling", &|i| Input::Scroll {
                position: [600., 300.],
                delta: [0., if i < 30 { 400. } else { -400. }],
            }),
        ] {
            let mut c = Cost::default();
            for i in 0..n {
                frame(&mut app, &mut gpu, size, make(i), &mut c);
            }
            report(name, n, &c, &app);
        }
        let mut c = Cost::default();
        for _ in 0..10 {
            frame(
                &mut app,
                &mut gpu,
                size,
                Input::ContextMenu([400., 200.]),
                &mut c,
            );
            frame(
                &mut app,
                &mut gpu,
                size,
                Input::Key {
                    key: Key::Escape,
                    pressed: true,
                    repeat: false,
                    modifiers: KeyModifiers::default(),
                },
                &mut c,
            );
        }
        report("context menu", 20, &c, &app);
        let mut c = Cost::default();
        frame(
            &mut app,
            &mut gpu,
            size,
            Input::PointerMove([400., 150.]),
            &mut c,
        );
        frame(
            &mut app,
            &mut gpu,
            size,
            Input::PointerDown([400., 150.]),
            &mut c,
        );
        let mut c = Cost::default();
        for i in 0..60 {
            let p = [400. + (i % 30) as f32 * 9., 150. + i as f32 * 6.];
            frame(&mut app, &mut gpu, size, Input::PointerMove(p), &mut c);
        }
        report("drag", 60, &c, &app);
        println!("dragging: {:?}", app.scene.dragging());
        frame(
            &mut app,
            &mut gpu,
            size,
            Input::Cancel,
            &mut Cost::default(),
        );
        // Resorting rebuilds the whole scene, like most state changes in Files.
        let t = Instant::now();
        let (mut read, mut build, mut layout, mut paint) = Default::default();
        for sort in [1, 2, 0] {
            app.prefs.defaults.sort = Some(sort);
            app.prefs.folders.clear();
            let s = Instant::now();
            app.read().unwrap();
            read += s.elapsed();
            let s = Instant::now();
            app.render(&mut ctx).unwrap();
            build += s.elapsed();
            let s = Instant::now();
            app.scene.layout(size, &mut gpu.painter);
            layout += s.elapsed();
            let s = Instant::now();
            let mut c = Cost::default();
            frame(
                &mut app,
                &mut gpu,
                size,
                Input::PointerMove([600., 300.]),
                &mut c,
            );
            paint += s.elapsed();
        }
        let ms = |d: Duration| d.as_secs_f64() * 1000. / 3.;
        println!(
            "resort parts: read {:.1} ms  build+replace {:.1} ms  layout {:.1} ms  paint+encode {:.1} ms",
            ms(read),
            ms(build),
            ms(layout),
            ms(paint)
        );
        println!(
            "resort       per change: {:.1} ms",
            t.elapsed().as_secs_f64() * 1000. / 3.
        );
    }
}
#[cfg(test)]
mod pin_tests {
    use super::*;
    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap()
    }
    #[test]
    fn bookmarks_become_pins_and_a_pinned_row_can_be_unpinned() {
        let state = scratch();
        let root = scratch();
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(
            state.path().join("preferences.json"),
            serde_json::json!({
                "recent": [], "defaults": {}, "folders": {},
                "pins": [a], "marks": [b, a],
            })
            .to_string(),
        )
        .unwrap();
        TEST_STATE.with(|s| *s.borrow_mut() = Some(state));
        let mut app = new_files(root.path().to_owned(), None).unwrap();
        assert_eq!(app.prefs.pins, vec![a.clone(), b.clone()]);
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        assert!(matches!(
            app.scene.widget(ElementId(127)),
            Some(Widget::Text(t)) if t == "Pinned"
        ));
        // Places are Home, Downloads, File system, then the pins: "b" is the fifth.
        assert_eq!(app.places[4], b);
        app.action(
            Action::Selected(ElementId(PIN_MENU + 4), PIN_REMOVE),
            &mut ctx,
        )
        .unwrap();
        assert_eq!(app.prefs.pins, vec![a]);
        let saved = fs::read_to_string(super::state().join("preferences.json")).unwrap();
        assert!(!saved.contains("marks"), "{saved}");
    }
    #[test]
    fn folders_can_be_dropped_to_pin_when_empty_and_when_populated() {
        struct Metrics;
        impl TextMeasurer for Metrics {
            fn measure(
                &mut self,
                text: &str,
                style: &knave_ui::TextStyle,
                width: f32,
            ) -> TextLayout {
                TextLayout {
                    size: [
                        (text.chars().count() as f32 * 8.0).min(width),
                        style.line_height,
                    ],
                    carets: vec![],
                }
            }
            fn measure_spans(
                &mut self,
                spans: &[knave_ui::TextSpan],
                style: &knave_ui::TextStyle,
                width: f32,
            ) -> TextLayout {
                let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                self.measure(&text, style, width)
            }
        }
        let state = scratch();
        let root = scratch();
        let (a, b, c) = (
            root.path().join("a"),
            root.path().join("b"),
            root.path().join("c"),
        );
        let file = root.path().join("note.txt");
        for dir in [&a, &b, &c] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(&file, "x").unwrap();
        TEST_STATE.with(|s| *s.borrow_mut() = Some(state));
        let mut app = new_files(root.path().to_owned(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);

        let id_of = |app: &Files, path: &Path| {
            app.items
                .iter()
                .find(|e| e.path == path)
                .expect("item present")
                .id
        };
        let drag_onto = |app: &mut Files, ctx: &mut AppContext, path: &Path, target: u64| {
            app.scene.layout(ctx.inner_size(), &mut Metrics);
            let item = app
                .items
                .iter()
                .position(|e| e.path == path)
                .expect("item present");
            let from = app.scene.bounds(ElementId(1000 + item as u64)).unwrap();
            let to = app.scene.bounds(ElementId(target)).unwrap();
            let start = [from.x + from.width / 2., from.y + from.height / 2.];
            let end = [to.x + to.width / 2., to.y + to.height / 2.];
            for input in [
                Input::PointerDown(start),
                Input::PointerMove(end),
                Input::PointerUp(end),
            ] {
                if let Some(action) = app.scene.event(input).action {
                    app.action(action, ctx).unwrap();
                }
            }
            app.scene.layout(ctx.inner_size(), &mut Metrics);
        };

        // Empty state: drop hint (57) and heading (127) are both present.
        assert!(app.scene.bounds(ElementId(57)).is_some());
        assert!(app.scene.bounds(ElementId(127)).is_some());

        // Drop first folder onto the drop hint via real pointer drag.
        drag_onto(&mut app, &mut ctx, &a, 57);
        assert_eq!(app.prefs.pins, vec![a.clone()]);

        // Populated state: drop hint (57) stays visible.
        assert!(app.scene.bounds(ElementId(57)).is_some());
        assert!(app.scene.bounds(ElementId(127)).is_some());

        // Drop second folder onto the "Pinned" heading (127) via real pointer drag.
        drag_onto(&mut app, &mut ctx, &b, 127);
        assert_eq!(app.prefs.pins, vec![a.clone(), b.clone()]);

        // Drop third folder onto the drop hint (57) via real pointer drag.
        drag_onto(&mut app, &mut ctx, &c, 57);
        assert_eq!(app.prefs.pins, vec![a.clone(), b.clone(), c.clone()]);

        // Files are rejected on both targets.
        let file_id = id_of(&app, &file);
        assert!(app.drop_items(file_id, 57, &ctx).is_err());
        assert!(app.drop_items(file_id, 127, &ctx).is_err());
        assert_eq!(app.prefs.pins, vec![a, b, c]);
    }
}
#[cfg(test)]
mod launch_tests {
    use super::*;
    #[test]
    fn launchers_can_pass_folders_files_and_file_uris() {
        let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let dir = root.path().join("a b");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("c.txt"), b"x").unwrap();
        assert_eq!(launch_dir(dir.as_os_str()), dir);
        assert_eq!(launch_dir(dir.join("c.txt").as_os_str()), dir);
        let uri = clipboard::uri(&dir.join("c.txt"));
        assert!(uri.contains("%20"), "{uri}");
        assert_eq!(launch_dir(std::ffi::OsStr::new(&uri)), dir);
    }
}
