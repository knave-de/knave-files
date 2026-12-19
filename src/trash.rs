//! The Trash as a folder view. Items live in `~/.local/share/Trash/files`, which is
//! listed like any other folder; the `.trashinfo` files supply each item's original
//! location and deletion date. A slim bar above the view empties the Trash, and the
//! item menu restores or permanently deletes.
use super::*;
use crate::{design::glyph, desktop::Trashed};

const BASE: u64 = 3_000_000_000;
const COLUMN: u64 = BASE;
const BAR: u64 = BASE + 1;
const ICON: u64 = BASE + 2;
const TITLE: u64 = BASE + 3;
pub const EMPTY: u64 = BASE + 4;
pub const CANCEL: u64 = BASE + 5;
pub const CONFIRM: u64 = BASE + 6;
pub const RESTORE: u64 = BASE + 7;

/// What the bar is asking the user to confirm.
pub enum Confirm {
    /// Empty the whole Trash.
    Empty,
    /// Permanently delete these items of the Trash.
    Delete(Vec<PathBuf>),
}

#[derive(Default)]
pub struct State {
    pub confirm: Option<Confirm>,
}

/// Is `dir` the home Trash's `files` directory?
pub fn is_files(dir: &Path) -> bool {
    let files = desktop::trash_files();
    dir == files
        || (dir.ends_with("Trash/files")
            && matches!((dir.canonicalize(), files.canonicalize()), (Ok(a), Ok(b)) if a == b))
}

/// Attach the Trash metadata to a listing of the `files` directory. Items without
/// readable metadata cannot be restored and are dropped. Their `modified` and
/// `created` times become the deletion time, so sorting by date sorts by deletion.
pub fn annotate(entries: &mut Vec<Entry>) -> HashMap<PathBuf, Trashed> {
    let mut trashed = HashMap::new();
    entries.retain_mut(|e| {
        let Some(item) = desktop::trash_item(&e.path) else {
            return false;
        };
        e.modified = item.deleted;
        e.created = item.deleted;
        trashed.insert(e.path.clone(), item);
        true
    });
    trashed
}

fn plural(n: usize) -> String {
    format!("{n} {}", if n == 1 { "item" } else { "items" })
}

/// The `.trashinfo` file that goes with an item of `Trash/files`.
fn info_path(stored: &Path) -> Option<PathBuf> {
    let mut name = stored.file_name()?.to_owned();
    name.push(".trashinfo");
    Some(stored.parent()?.parent()?.join("info").join(name))
}

/// `~/Documents` for a path inside the home folder.
fn short(p: &Path) -> String {
    match p.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

pub fn date(ts: u64) -> String {
    if ts == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(ts as i64, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%b %e, %Y  %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// Right-click menu of a trashed item.
pub fn item_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::option(RESTORE, "Restore"),
        MenuItem::option(24, "Delete permanently   Shift+Delete"),
        MenuItem::option(18, "Properties   Ctrl+I"),
    ]
}

/// Right-click menu of the empty space in the Trash view.
pub fn background_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::option(EMPTY, "Empty Trash"),
        MenuItem::option(33, "Select all   Ctrl+A"),
        MenuItem::option(29, "Toggle hidden files   Ctrl+H"),
    ]
}

impl Files {
    /// The Trash view is the home Trash's `files` folder.
    pub fn in_trash(&self) -> bool {
        self.picker.is_none() && is_files(&self.dir)
    }

    /// What the Trash metadata says about an item of the folder on screen.
    pub fn trash_info(&self, path: &Path) -> Option<&Trashed> {
        self.listings.get(&self.dir)?.trashed.get(path)
    }

    /// The name an item had before it was trashed.
    pub fn display_name(&self, e: &Entry) -> String {
        self.trash_info(&e.path)
            .map_or_else(|| name(&e.path), |t| name(&t.original))
    }

    /// The list view's "Original location" and "Deleted" cells of a trashed item.
    pub fn trash_cells(&self, e: &Entry) -> Option<(String, String)> {
        let t = self.trash_info(&e.path)?;
        Some((
            t.original.parent().map(short).unwrap_or_default(),
            date(t.deleted),
        ))
    }

    /// Show the Trash, creating its folders when nothing was ever trashed.
    pub fn open_trash(&mut self) -> AppResult {
        let files = desktop::trash_files();
        if !files.is_dir() {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&files)?
        }
        self.trash.confirm = None;
        self.open(files, true)
    }

    /// Items of the Trash that were selected, with their metadata.
    fn selected_trash(&self) -> AppResult<Vec<Trashed>> {
        let paths = self.paths();
        if paths.is_empty() {
            return Err("Select items first".into());
        }
        paths
            .iter()
            .map(|p| {
                self.trash_info(p)
                    .cloned()
                    .ok_or_else(|| "This item has no Trash information".into())
            })
            .collect()
    }

    /// The jobs that restore the selection. They are the ordinary, undoable `Op::Restore`.
    fn restore_ops(&self) -> AppResult<Vec<Op>> {
        Ok(self
            .selected_trash()?
            .into_iter()
            .map(|t| Op::Restore(t.original, t.uri))
            .collect())
    }

    /// The jobs that delete `paths` for good, each with its `.trashinfo` file.
    /// Only items listed in the Trash qualify.
    fn delete_ops(&self, paths: Vec<PathBuf>) -> AppResult<Vec<Op>> {
        let mut ops = vec![];
        for p in paths {
            if self.trash_info(&p).is_none() || p.parent() != Some(self.dir.as_path()) {
                return Err("This item is no longer in the Trash".into());
            }
            let info = info_path(&p).ok_or("Invalid Trash item")?;
            ops.push(Op::Delete(p));
            ops.push(Op::Delete(info));
        }
        Ok(ops)
    }

    fn confirmed(&mut self, ctx: &AppContext) -> AppResult {
        let Some(confirm) = self.trash.confirm.take() else {
            return Ok(());
        };
        match confirm {
            Confirm::Empty => self.run(
                Job::Desktop(desktop::Place {
                    label: "Empty Trash".into(),
                    args: vec!["trash".into(), "--empty".into()],
                }),
                ctx,
            ),
            Confirm::Delete(paths) => {
                let ops = self.delete_ops(paths)?;
                self.run(Job::Run(ops), ctx)
            }
        }
    }

    /// Commands that mean something different in the Trash. `None` leaves them to the
    /// regular handler. Nothing here changes the `files` folder except through ops.
    pub fn trash_command(&mut self, id: u64, ctx: &AppContext) -> Option<AppResult> {
        if !self.in_trash() {
            return None;
        }
        let selected = !self.selected.is_empty();
        Some(match id {
            RESTORE => self
                .restore_ops()
                .and_then(|ops| self.run(Job::Run(ops), ctx)),
            EMPTY => {
                if self
                    .listings
                    .get(&self.dir)
                    .is_none_or(|l| l.entries.is_empty())
                {
                    Err("Trash is empty".into())
                } else {
                    self.trash.confirm = Some(Confirm::Empty);
                    Ok(())
                }
            }
            CONFIRM => self.confirmed(ctx),
            CANCEL | 74 if self.trash.confirm.is_some() => {
                self.trash.confirm = None;
                Ok(())
            }
            // Delete and Shift+Delete both mean "delete permanently" here.
            23 | 24 => {
                if selected {
                    self.trash.confirm = Some(Confirm::Delete(self.paths()));
                    Ok(())
                } else {
                    Err("Select items to delete".into())
                }
            }
            18 => self.selected_trash().and_then(|items| {
                let mut p = properties::Properties::start(self.paths(), ctx)?;
                if let [item] = items.as_slice() {
                    p.trashed(&item.original, item.deleted)
                }
                self.properties = Some(p);
                Ok(())
            }),
            14 | 31 => {
                // The Trash is filtered, not searched.
                self.open_bar(findbar::Kind::Filter);
                if let Some(bar) = &mut self.bar {
                    bar.focus = true
                }
                Ok(())
            }
            12 => Ok(()),
            15 | 16 => Err("Items can't be created in the Trash".into()),
            17 => Err("Restore the item to rename it".into()),
            21 | 22 | 36 => Err("Restore items to move them".into()),
            27 | 28 | 37 if selected => Err("Restore the item first".into()),
            _ => return None,
        })
    }

    /// The slim bar above the Trash view.
    fn trash_bar(&self) -> Element {
        let total = self.listings.get(&self.dir).map_or(0, |l| l.entries.len());
        let small = |id, label: &str| {
            btn(id, label).layout(
                Layout::new()
                    .width(Length::Px(104.))
                    .height(Length::Px(30.)),
            )
        };
        let (title, buttons) = match &self.trash.confirm {
            None => {
                let mut empty = small(EMPTY, "Empty Trash");
                empty.enabled = total > 0;
                ("Trash".to_owned(), vec![empty])
            }
            Some(confirm) => {
                let (n, label) = match confirm {
                    Confirm::Empty => (total, "Empty"),
                    Confirm::Delete(paths) => (paths.len(), "Delete"),
                };
                (
                    format!("Permanently delete {}?", plural(n)),
                    vec![small(CANCEL, "Cancel"), small(CONFIRM, label)],
                )
            }
        };
        let mut row = vec![
            glyph(ICON, "Trash", self.ink(), 18.),
            text(TITLE, title)
                .class("trash-title")
                .text_wrap(knave_ui::TextWrap::None)
                .ellipsize(true)
                .layout(Layout::new().width(Length::Fill)),
        ];
        row.extend(buttons);
        panel(BAR, Flow::Row, row).class("trashbar").layout(Layout {
            flow: Flow::Row,
            width: Length::Fill,
            align: Align::Center,
            gap: 10.,
            ..Default::default()
        })
    }

    /// Stack the Trash bar above the view.
    pub fn with_trash_bar(&mut self, viewport: Element) -> Element {
        panel(COLUMN, Flow::Column, vec![self.trash_bar(), viewport]).layout(Layout {
            flow: Flow::Column,
            width: Length::Fill,
            height: Length::Fill,
            gap: 0.,
            ..Default::default()
        })
    }

    /// What an empty view says.
    pub fn empty_text(&self) -> &'static str {
        if self.in_trash() && self.bar.is_none() && self.status != LOADING {
            "Trash is empty"
        } else {
            "No items to display"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that point `XDG_DATA_HOME` somewhere take turns.
    static ENV: Mutex<()> = Mutex::new(());

    struct Metrics;
    impl TextMeasurer for Metrics {
        fn measure(&mut self, text: &str, style: &knave_ui::TextStyle, width: f32) -> TextLayout {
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

    /// A Trash holding `a.txt`, a folder and an item without metadata, under a data
    /// home that stays in effect while the guard lives.
    struct Fixture {
        _guard: std::sync::MutexGuard<'static, ()>,
        _tmp: tempfile::TempDir,
        old: Option<std::ffi::OsString>,
        files: PathBuf,
        /// Where the file and the folder came from.
        file_origin: PathBuf,
        folder_origin: PathBuf,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            // SAFETY: every test touching the environment holds `ENV`.
            unsafe {
                match &self.old {
                    Some(v) => env::set_var("XDG_DATA_HOME", v),
                    None => env::remove_var("XDG_DATA_HOME"),
                }
            }
        }
    }
    fn fixture() -> Fixture {
        let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let data = tmp.path().canonicalize().unwrap();
        let old = env::var_os("XDG_DATA_HOME");
        // SAFETY: every test touching the environment holds `ENV`.
        unsafe { env::set_var("XDG_DATA_HOME", &data) };
        let root = data.join("Trash");
        fs::create_dir_all(root.join("files/old folder")).unwrap();
        fs::create_dir_all(root.join("info")).unwrap();
        fs::write(root.join("files/a.2.txt"), "hello").unwrap();
        fs::write(root.join("files/orphan"), "x").unwrap();
        let file_origin = data.join("elsewhere/Documents/a b.txt");
        let folder_origin = data.join("elsewhere/old folder");
        let encoded = |p: &Path| clipboard::uri(p).trim_start_matches("file://").to_owned();
        fs::write(
            root.join("info/a.2.txt.trashinfo"),
            format!(
                "[Trash Info]\nPath={}\nDeletionDate=2024-05-01T12:34:56\n",
                encoded(&file_origin)
            ),
        )
        .unwrap();
        fs::write(
            root.join("info/old folder.trashinfo"),
            format!(
                "[Trash Info]\nPath={}\nDeletionDate=2023-01-02T03:04:05\n",
                encoded(&folder_origin)
            ),
        )
        .unwrap();
        Fixture {
            file_origin,
            folder_origin,
            _guard: guard,
            _tmp: tmp,
            old,
            files: root.join("files"),
        }
    }

    #[test]
    fn trashinfo_files_become_entries() {
        let f = fixture();
        assert!(is_files(&f.files));
        let entries = list(&f.files).unwrap();
        let names = |l: &Listing| {
            let mut n: Vec<_> = l.entries.iter().map(|e| name(&e.path)).collect();
            n.sort();
            n
        };
        // The item without a .trashinfo file is not shown: it could not be restored.
        assert_eq!(names(&entries), ["a.2.txt", "old folder"]);
        let file = entries
            .entries
            .iter()
            .find(|e| name(&e.path) == "a.2.txt")
            .unwrap();
        let t = &entries.trashed[&file.path];
        assert_eq!(t.original, f.file_origin);
        assert_eq!(t.uri, clipboard::uri(&f.files.join("a.2.txt")));
        assert_eq!(file.modified, t.deleted);
        let folder = entries
            .entries
            .iter()
            .find(|e| name(&e.path) == "old folder")
            .unwrap();
        assert!(t.deleted > entries.trashed[&folder.path].deleted);
        // Ordinary folders get no Trash metadata.
        assert!(list(f._tmp.path()).unwrap().trashed.is_empty());
    }

    #[test]
    fn the_trash_listing_uses_original_names_and_locations() {
        let f = fixture();
        let app = new_files(f.files.clone(), None).unwrap();
        assert!(app.in_trash());
        assert_eq!(app.items.len(), 2);
        let file = app.items.iter().find(|e| !e.folder).unwrap().clone();
        assert_eq!(app.display_name(&file), "a b.txt");
        let (location, deleted) = app.trash_cells(&file).unwrap();
        assert_eq!(location, short(f.file_origin.parent().unwrap()));
        assert!(deleted.contains("2024"));
        let folder = app.items.iter().find(|e| e.folder).unwrap().clone();
        assert_eq!(
            app.trash_cells(&folder).unwrap().0,
            short(f.folder_origin.parent().unwrap())
        );
    }

    fn texts(app: &Files) -> Vec<String> {
        (0..40)
            .filter_map(|i| match app.scene.widget(ElementId(1000000001 + 2 * i)) {
                Some(Widget::Text(t)) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn rendering_the_trash_makes_item_elements_and_a_bar() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        for i in 0..2u64 {
            assert!(matches!(
                app.scene.widget(ElementId(1000 + i)),
                Some(Widget::Selectable { .. })
            ));
            assert!(app.scene.bounds(ElementId(1000 + i)).is_some());
        }
        assert!(app.scene.widget(ElementId(1002)).is_none());
        let mut shown = texts(&app);
        shown.sort();
        assert_eq!(shown, ["a b.txt", "old folder"]);
        // The slim bar with its button replaces the old page of wide buttons.
        assert!(matches!(
            app.scene.widget(ElementId(TITLE)),
            Some(Widget::Text(t)) if t == "Trash"
        ));
        assert!(matches!(
            app.scene.widget(ElementId(EMPTY)),
            Some(Widget::Button(_))
        ));
        assert!(app.scene.widget(ElementId(70)).is_none(), "no page heading");
        assert!(
            app.scene.widget(ElementId(4000000000)).is_none(),
            "no device rows"
        );
        // The sidebar's Trash row is highlighted.
        assert!(matches!(
            app.scene.widget(ElementId(51)),
            Some(Widget::Selectable { selected: true, .. })
        ));
    }

    #[test]
    fn list_view_shows_original_location_and_deleted() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        app.prefs.defaults.list = Some(true);
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        let label = |id| match app.scene.widget(ElementId(id)) {
            Some(Widget::Text(t)) => t.clone(),
            _ => String::new(),
        };
        assert_eq!(label(132), "Original location");
        assert_eq!(label(133), "Deleted");
        let cells: Vec<_> = (0..2).map(|i| label(2000000000 + 2 * i)).collect();
        let want = short(f.file_origin.parent().unwrap());
        assert!(cells.contains(&want), "{cells:?}");
    }

    #[test]
    fn an_empty_trash_says_so() {
        let f = fixture();
        for e in fs::read_dir(&f.files).unwrap() {
            let p = e.unwrap().path();
            let _ = fs::remove_dir_all(&p).or_else(|_| fs::remove_file(&p));
        }
        let mut app = new_files(f.files.clone(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        assert!(matches!(
            app.scene.widget(ElementId(8)),
            Some(Widget::Text(t)) if t == "Trash is empty"
        ));
        // There is nothing to empty.
        assert!(app.command(EMPTY, &mut ctx).is_err());
        assert!(app.trash.confirm.is_none());
    }

    #[test]
    fn emptying_asks_inline_and_cancel_backs_out() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.command(EMPTY, &mut ctx).unwrap();
        assert!(matches!(app.trash.confirm, Some(Confirm::Empty)));
        app.render(&mut ctx).unwrap();
        assert!(matches!(
            app.scene.widget(ElementId(TITLE)),
            Some(Widget::Text(t)) if t == "Permanently delete 2 items?"
        ));
        assert!(app.scene.widget(ElementId(CANCEL)).is_some());
        assert!(app.scene.widget(ElementId(CONFIRM)).is_some());
        assert_eq!(app.mode, 0, "no separate page");
        app.command(CANCEL, &mut ctx).unwrap();
        assert!(app.trash.confirm.is_none());
        assert_eq!(fs::read_dir(&f.files).unwrap().count(), 3);
    }

    #[test]
    fn deleting_asks_about_the_selection_and_removes_the_metadata_too() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        assert!(app.command(24, &mut ctx).is_err(), "nothing selected");
        let i = app.items.iter().position(|e| !e.folder).unwrap();
        app.selected = BTreeSet::from([i]);
        app.command(24, &mut ctx).unwrap();
        assert!(matches!(&app.trash.confirm, Some(Confirm::Delete(p)) if p.len() == 1));
        assert_eq!(app.mode, 0);
        app.render(&mut ctx).unwrap();
        assert!(matches!(
            app.scene.widget(ElementId(TITLE)),
            Some(Widget::Text(t)) if t == "Permanently delete 1 item?"
        ));
        // Running the job needs the app's wake handle: check the operations it plans.
        let stored = f.files.join("a.2.txt");
        assert_eq!(
            info_path(&stored).unwrap(),
            f.files.parent().unwrap().join("info/a.2.txt.trashinfo")
        );
    }

    #[test]
    fn items_cannot_be_created_or_opened_in_the_trash() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        for id in [15, 16, 22, 36] {
            assert!(app.command(id, &mut ctx).is_err(), "command {id}");
        }
        let folder = app.items.iter().position(|e| e.folder).unwrap();
        assert!(app.open(app.items[folder].path.clone(), true).is_err());
        assert_eq!(fs::read_dir(&f.files).unwrap().count(), 3);
    }

    #[test]
    fn the_sidebar_row_opens_the_trash_and_the_path_bar_says_trash() {
        let f = fixture();
        let other = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let mut app = new_files(other.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        assert!(!app.in_trash());
        app.command(51, &mut ctx).unwrap();
        assert!(app.in_trash());
        assert_eq!(app.dir, f.files);
        assert_eq!(app.mode, 0, "the Trash is a folder view, not a page");
        assert_eq!(app.items.len(), 2);
        app.render(&mut ctx).unwrap();
        assert!(matches!(
            app.scene.widget(ElementId(100)),
            Some(Widget::Button(t)) if t == "Trash"
        ));
        assert!(
            app.scene.widget(ElementId(101)).is_none(),
            "no parent crumbs"
        );
        // Up has nowhere to go, and Back returns to the folder we came from.
        app.command(12, &mut ctx).unwrap();
        assert!(app.in_trash());
        app.command(10, &mut ctx).unwrap();
        assert!(!app.in_trash());
        app.command(11, &mut ctx).unwrap();
        assert!(app.in_trash());
    }

    #[test]
    fn restore_and_permanent_delete_run_as_ordinary_jobs() {
        let f = fixture();
        let mut app = new_files(f.files.clone(), None).unwrap();
        let file = app.items.iter().position(|e| !e.folder).unwrap();
        let folder = app.items.iter().position(|e| e.folder).unwrap();
        let state = tempfile::tempdir().unwrap();
        let run = |ops: Vec<Op>| {
            ops::work(state.path(), Job::Run(ops), &ops::Progress::default()).unwrap()
        };
        let info = f.files.parent().unwrap().join("info");
        // Restoring recreates a missing parent folder and consumes the metadata.
        app.selected = BTreeSet::from([file]);
        let ops = app.restore_ops().unwrap();
        assert!(matches!(&ops[..], [Op::Restore(p, _)] if *p == f.file_origin));
        run(ops);
        assert_eq!(fs::read_to_string(&f.file_origin).unwrap(), "hello");
        assert!(!f.files.join("a.2.txt").exists());
        assert!(!info.join("a.2.txt.trashinfo").exists());
        // Deleting for good takes the item and its metadata, and nothing else.
        let folder_path = app.items[folder].path.clone();
        run(app.delete_ops(vec![folder_path]).unwrap());
        assert!(!f.files.join("old folder").exists());
        assert!(!info.join("old folder.trashinfo").exists());
        assert!(f.files.join("orphan").exists());
        assert!(app.delete_ops(vec![f.files.join("orphan")]).is_err());
        assert!(app.delete_ops(vec![f.file_origin.clone()]).is_err());
        let _ = f.folder_origin;
    }
}
