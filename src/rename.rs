//! Inline editing of names, like Nautilus and Thunar: New folder and New file
//! create an item with a temporary name and drop straight into rename mode on
//! it; F2 turns the name label of the selected item into a text field.
use super::*;
use knave_ui::Rect;

/// The text field that replaces the name label of the item being renamed.
pub const INPUT: u64 = 7_600_000_000;
const FOLDER: &str = "New Folder";
const FILE: &str = "New File";

/// The item whose name is being edited in place.
pub struct Rename {
    pub path: PathBuf,
    /// The name when editing began; committing it unchanged does nothing.
    name: String,
    folder: bool,
    /// The field was just opened: it must be focused with the name selected.
    fresh: bool,
    /// Editing goes on after a failed commit: the field must take focus back.
    refocus: bool,
}

/// What to do with an item once the job that creates or renames it has finished.
#[derive(Clone)]
pub struct Follow {
    pub path: PathBuf,
    /// Start renaming it (a freshly created item) instead of only selecting it.
    pub edit: bool,
}

#[derive(Default)]
pub struct Inline {
    pub rename: Option<Rename>,
    follow: Option<Follow>,
    /// The field was closed while its tile is still on screen: draw the next frame.
    stale: bool,
}

/// `base`, or `base 2`, `base 3`… for the first name not taken in `dir`.
pub fn unique(dir: &Path, base: &str) -> String {
    let taken = |n: &str| dir.join(n).symlink_metadata().is_ok();
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !taken(n))
        .expect("an unbounded range ends at a free name")
}

/// Length in bytes of the part of `name` that is selected when editing starts:
/// all of a folder's name, a file's name without its extension.
fn selected_len(name: &str, folder: bool) -> usize {
    match name.rfind('.') {
        Some(dot) if !folder && dot > 0 => dot,
        _ => name.len(),
    }
}

fn contains(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.width && p[1] >= r.y && p[1] < r.y + r.height
}

impl Files {
    /// New folder (`folder`) or New file: create it under a temporary name now,
    /// and rename it in place once the job has finished.
    pub fn create_inline(&mut self, folder: bool, ctx: &AppContext) -> AppResult {
        // A filter or search would hide or replace the item that is about to appear.
        self.close_bar(true);
        let path = self
            .dir
            .join(unique(&self.dir, if folder { FOLDER } else { FILE }));
        self.run_following(
            Job::Run(vec![Op::Create(path.clone(), folder)]),
            ctx,
            Follow { path, edit: true },
        )
    }
    /// F2: edit the name of the one selected item in place.
    pub fn start_rename(&mut self) -> AppResult {
        let (Some(&i), 1) = (self.selected.iter().next(), self.selected.len()) else {
            return Err("Select one item".into());
        };
        let e = &self.items[i];
        self.begin_rename(e.path.clone(), e.folder);
        self.page = i / PAGE;
        Ok(())
    }
    fn begin_rename(&mut self, path: PathBuf, folder: bool) {
        self.inline.rename = Some(Rename {
            name: name(&path),
            path,
            folder,
            fresh: true,
            refocus: false,
        });
    }
    /// Run a job and, once it has succeeded, select (and maybe rename) `follow.path`.
    pub fn run_following(&mut self, job: Job, ctx: &AppContext, follow: Follow) -> AppResult {
        self.run(job, ctx)?;
        if let Some(w) = self.workers.last_mut() {
            w.follow = Some(follow)
        }
        Ok(())
    }
    /// A job finished: remember what to show once the folder has been read again.
    pub fn followed(&mut self, follow: Option<Follow>) {
        if follow.is_some() {
            self.inline.follow = follow
        }
    }
    /// The tile of the item being renamed holds its text field.
    pub fn rename_field(&self, list: bool) -> AppResult<Element> {
        let Some(r) = &self.inline.rename else {
            return Err("Nothing is being renamed".into());
        };
        let edit = match self.scene.widget(ElementId(INPUT)) {
            // Keep the caret and selection while the folder redraws around the field.
            Some(Widget::TextInput(edit)) if !r.fresh => edit.clone(),
            _ => {
                let mut edit = TextEdit::new(&r.name)?;
                edit.place(0, false);
                edit.place(selected_len(&r.name, r.folder), true);
                edit
            }
        };
        Ok(Element::new(INPUT, Widget::TextInput(edit))
            .class(if list { "rename-list" } else { "rename-grid" })
            .tooltip("Enter to rename · Esc to cancel")
            .layout(Layout {
                width: Length::Fill,
                height: Length::Px(if list { 30. } else { 28. }),
                ..Default::default()
            }))
    }
    /// Whether `p` is inside the open rename field.
    pub fn in_rename_field(&self, p: [f32; 2]) -> bool {
        self.inline.rename.is_some()
            && self
                .scene
                .bounds(ElementId(INPUT))
                .is_some_and(|b| contains(b, p))
    }
    /// The text typed into the field so far.
    fn rename_text(&self) -> Option<String> {
        match self.scene.widget(ElementId(INPUT)) {
            Some(Widget::TextInput(edit)) => Some(edit.text().to_owned()),
            _ => None,
        }
    }
    /// Give the field the keyboard after a frame was built. Without a field on
    /// screen (its item is gone or on another page) editing ends.
    pub fn focus_rename(&mut self) -> AppResult {
        let Some(r) = &mut self.inline.rename else {
            return Ok(());
        };
        if !(r.fresh || r.refocus) {
            return Ok(());
        }
        r.fresh = false;
        r.refocus = false;
        if self.scene.widget(ElementId(INPUT)).is_none() {
            self.inline.rename = None;
            return Ok(());
        }
        Ok(self.scene.set_focus(Some(ElementId(INPUT)))?)
    }
    /// Stop editing and keep the old name.
    pub fn cancel_rename(&mut self) {
        self.inline.rename = None;
        let _ = self.scene.set_focus(None);
    }
    /// Rename through the undoable move job. Nothing happens for an empty or
    /// unchanged name; an invalid name or a conflict is an error and editing goes on.
    fn try_commit(&mut self, ctx: &AppContext) -> AppResult {
        let Some(r) = &self.inline.rename else {
            return Ok(());
        };
        let new = self.rename_text().unwrap_or_else(|| r.name.clone());
        if new.is_empty() || new == r.name {
            self.inline.rename = None;
            return Ok(());
        }
        let from = r.path.clone();
        let to = ops::child(from.parent().ok_or("Cannot rename this item")?, &new)?;
        if to.symlink_metadata().is_ok() {
            return Err(format!("\"{new}\" already exists").into());
        }
        self.run_following(
            Job::Run(vec![Op::Move(from, to.clone())]),
            ctx,
            Follow {
                path: to,
                edit: false,
            },
        )?;
        self.inline.rename = None;
        Ok(())
    }
    /// Commit the open rename field. Returns whether editing goes on, which it
    /// does after a failure whose reason is then in the status line.
    pub fn commit_rename(&mut self, ctx: &AppContext) -> bool {
        match self.try_commit(ctx) {
            Ok(()) => false,
            Err(e) => {
                self.status = e.to_string();
                if let Some(r) = &mut self.inline.rename {
                    r.refocus = true
                }
                true
            }
        }
    }
    /// The field is open but no longer holds the keyboard (or its item is gone):
    /// like Nautilus, losing focus commits. Returns whether editing goes on.
    pub fn settle_rename(&mut self, ctx: &AppContext) -> bool {
        let Some(r) = &self.inline.rename else {
            return false;
        };
        if r.fresh || r.refocus || self.scene.focus() == Some(ElementId(INPUT)) {
            return true;
        }
        if !self.items.iter().any(|e| e.path == r.path) {
            self.inline.rename = None;
            return false;
        }
        self.commit_rename(ctx)
    }
    /// A press of the pointer: outside the field it ends the edit. The press
    /// is only swallowed when the edit could not end or it hit the item itself.
    pub fn rename_pointer(&mut self, p: [f32; 2], ctx: &mut AppContext) -> AppResult<bool> {
        let Some(r) = &self.inline.rename else {
            return Ok(false);
        };
        if self.in_rename_field(p) {
            return Ok(false);
        }
        let tile = self
            .items
            .iter()
            .position(|e| e.path == r.path)
            .and_then(|i| self.scene.bounds(ElementId(1000 + i as u64)));
        let on_tile = tile.is_some_and(|b| contains(b, p));
        if self.commit_rename(ctx) {
            self.render(ctx)?;
            return Ok(true);
        }
        if on_tile {
            // Clicking the renamed item itself must not open it.
            self.render(ctx)?;
            return Ok(true);
        }
        // The press goes on to whatever is under it; the field is replaced by
        // the next frame, which `wake` draws.
        self.inline.stale = true;
        if let Some(wake) = ctx.wake_handle() {
            wake.wake();
        }
        Ok(false)
    }
    /// Keys while a rename field is open belong to it. Returns the answer for
    /// `key_event`, or `None` to carry on as usual.
    pub fn rename_key(&mut self, e: &KeyEvent, ctx: &mut AppContext) -> AppResult<Option<bool>> {
        if self.inline.rename.is_none() {
            return Ok(None);
        }
        if !self.settle_rename(ctx) {
            // Focus had left the field and the edit ended; the key is for the file view.
            self.render(ctx)?;
            return Ok(None);
        }
        if self.scene.focus() != Some(ElementId(INPUT)) {
            self.render(ctx)?;
            return Ok(Some(true));
        }
        if e.key == Key::Escape {
            if !e.repeat {
                self.cancel_rename();
                self.render(ctx)?
            }
            return Ok(Some(true));
        }
        // Typing, Enter and the clipboard are the field's; shortcuts do nothing.
        Ok(Some(false))
    }
    /// The rename field's own actions. Returns whether `a` was handled.
    pub fn rename_action(&mut self, a: &Action, ctx: &mut AppContext) -> AppResult<bool> {
        if self.inline.rename.is_none() {
            return Ok(false);
        }
        let own = matches!(
            a,
            Action::TextChanged(ElementId(INPUT), _)
                | Action::Submitted(ElementId(INPUT), _)
                | Action::ValidationFailed(ElementId(INPUT), _)
                | Action::Cut {
                    id: ElementId(INPUT),
                    ..
                }
                | Action::RequestPaste(ElementId(INPUT))
                | Action::Copy(_)
        );
        if matches!(a, Action::Submitted(ElementId(INPUT), _)) {
            self.commit_rename(ctx);
            self.render(ctx)?;
            return Ok(true);
        }
        if own {
            return Ok(true);
        }
        // Anything else after the field lost focus commits the edit first, and
        // is dropped when that fails.
        if self.scene.focus() != Some(ElementId(INPUT)) && self.settle_rename(ctx) {
            self.render(ctx)?;
            return Ok(true);
        }
        Ok(false)
    }
    /// Run from `wake`: redraw after a click away from the field, and show the
    /// item a finished job created or renamed once the folder lists it.
    pub fn rename_wake(&mut self, text: &mut dyn TextMeasurer, ctx: &mut AppContext) -> AppResult {
        if std::mem::take(&mut self.inline.stale) {
            self.render(ctx)?
        }
        let Some(follow) = self.inline.follow.clone() else {
            return Ok(());
        };
        // Wait for the read that follows the job; give up when the view moved on.
        if self.scan.is_some() || self.workers.iter().any(|w| w.follow.is_some()) {
            return Ok(());
        }
        self.inline.follow = None;
        if self.mode != 0 || self.preview.is_some() || self.properties.is_some() {
            return Ok(());
        }
        let Some(i) = self.items.iter().position(|e| e.path == follow.path) else {
            return Ok(());
        };
        self.select_index(i, false, false);
        self.page = i / PAGE;
        if follow.edit {
            self.begin_rename(follow.path, self.items[i].folder);
        }
        self.render(ctx)?;
        if follow.edit {
            // Only a laid-out scene can scroll the field into view.
            self.scene.layout(ctx.inner_size(), text);
            let _ = self.scene.set_focus(None);
            let _ = self.scene.set_focus(Some(ElementId(INPUT)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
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
    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap()
    }
    /// An app showing a folder holding `names` (a trailing `/` makes a folder).
    fn app(names: &[&str]) -> (tempfile::TempDir, Files, AppContext<'static>) {
        crate::TEST_STATE.with(|s| *s.borrow_mut() = Some(scratch()));
        let tmp = scratch();
        for n in names {
            match n.strip_suffix('/') {
                Some(d) => fs::create_dir(tmp.path().join(d)).unwrap(),
                None => fs::write(tmp.path().join(n), b"x").unwrap(),
            }
        }
        let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        (tmp, app, ctx)
    }
    /// Mirrors the window host: the scene sees a key first, then the app, then typing.
    fn key(app: &mut Files, ctx: &mut AppContext, key: Key, text: Option<&str>, control: bool) {
        let modifiers = KeyModifiers {
            control,
            ..Default::default()
        };
        let result = app.scene.event(Input::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
        });
        if let Some(action) = result.action {
            app.action(action, ctx).unwrap();
        }
        let mut event = KeyEvent::new(key, true, false, modifiers);
        event.text = text.map(str::to_owned);
        let handled = !result.handled && app.key_event(&event, ctx).unwrap();
        if !handled
            && !control
            && let Some(t) = text
            && let Some(action) = app.scene.event(Input::Text(t.into())).action
        {
            app.action(action, ctx).unwrap();
        }
        app.scene.layout(ctx.inner_size(), &mut Metrics);
    }
    fn typed(app: &mut Files, ctx: &mut AppContext, s: &str) {
        for c in s.chars() {
            key(app, ctx, Key::Character(c), Some(&c.to_string()), false)
        }
    }
    /// Run `wake` until the jobs and the reads after them are done.
    fn settle(app: &mut Files, ctx: &mut AppContext) {
        for _ in 0..500 {
            std::thread::sleep(Duration::from_millis(10));
            app.wake(&mut Metrics, ctx).unwrap();
            app.scene.layout(ctx.inner_size(), &mut Metrics);
            if app.workers.is_empty() && app.inline.follow.is_none() {
                return;
            }
        }
        panic!("the job did not finish")
    }
    fn names(dir: &Path) -> BTreeSet<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| name(&e.unwrap().path()))
            .collect()
    }
    fn field_text(app: &Files) -> String {
        match app.scene.widget(ElementId(INPUT)) {
            Some(Widget::TextInput(e)) => e.text().to_owned(),
            other => panic!("no rename field: {other:?}"),
        }
    }
    #[test]
    fn unique_names_count_up() {
        let tmp = scratch();
        assert_eq!(unique(tmp.path(), FOLDER), "New Folder");
        fs::create_dir(tmp.path().join("New Folder")).unwrap();
        assert_eq!(unique(tmp.path(), FOLDER), "New Folder 2");
        fs::write(tmp.path().join("New Folder 2"), b"").unwrap();
        assert_eq!(unique(tmp.path(), FOLDER), "New Folder 3");
        assert_eq!(unique(tmp.path(), FILE), "New File");
    }
    #[test]
    fn extensions_stay_out_of_the_initial_selection() {
        assert_eq!(selected_len("notes.txt", false), 5);
        assert_eq!(selected_len("archive.tar.gz", false), 11);
        assert_eq!(selected_len(".bashrc", false), 7);
        assert_eq!(selected_len("README", false), 6);
        assert_eq!(selected_len("v1.2", true), 4);
    }
    #[test]
    fn new_folder_gets_a_unique_name_and_opens_for_renaming() {
        let (tmp, mut app, mut ctx) = app(&["New Folder/", "a.txt"]);
        key(&mut app, &mut ctx, Key::Character('n'), None, true);
        assert_eq!(app.mode, 0, "no dialog page opens");
        settle(&mut app, &mut ctx);
        let made = tmp.path().join("New Folder 2");
        assert!(made.is_dir(), "{:?}", names(tmp.path()));
        let i = app.items.iter().position(|e| e.path == made).unwrap();
        assert_eq!(app.selected, BTreeSet::from([i]));
        assert_eq!(app.cursor, Some(i));
        let r = app.inline.rename.as_ref().expect("rename mode");
        assert_eq!(r.path, made);
        assert_eq!(app.scene.focus(), Some(ElementId(INPUT)));
        assert_eq!(field_text(&app), "New Folder 2");
        let Some(Widget::TextInput(edit)) = app.scene.widget(ElementId(INPUT)) else {
            panic!()
        };
        assert_eq!(edit.selected_text(), "New Folder 2", "the whole name");
        // The field sits in the item's tile.
        let tile = app.scene.bounds(ElementId(1000 + i as u64)).unwrap();
        let field = app.scene.bounds(ElementId(INPUT)).unwrap();
        assert!(field.y >= tile.y && field.y + field.height <= tile.y + tile.height + 0.5);
    }
    #[test]
    fn new_file_has_no_extension_and_a_page_far_down_is_shown() {
        let many: Vec<String> = (0..300).map(|i| format!("a{i:03}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (tmp, mut app, mut ctx) = app(&many);
        app.command(16, &mut ctx).unwrap();
        app.render(&mut ctx).unwrap();
        settle(&mut app, &mut ctx);
        assert!(tmp.path().join("New File").is_file());
        // "New File" sorts after the a-names, on the second page.
        assert_eq!(app.page, 1);
        assert_eq!(field_text(&app), "New File");
    }
    #[test]
    fn enter_renames_through_the_undoable_move() {
        let (tmp, mut app, mut ctx) = app(&["old.txt", "other"]);
        app.select_index(0, false, false);
        key(&mut app, &mut ctx, Key::F2, None, false);
        assert_eq!(app.mode, 0);
        assert_eq!(app.scene.focus(), Some(ElementId(INPUT)));
        let Some(Widget::TextInput(edit)) = app.scene.widget(ElementId(INPUT)) else {
            panic!()
        };
        assert_eq!(edit.selected_text(), "old", "without the extension");
        typed(&mut app, &mut ctx, "new");
        assert_eq!(field_text(&app), "new.txt");
        key(&mut app, &mut ctx, Key::Enter, None, false);
        assert!(app.inline.rename.is_none());
        settle(&mut app, &mut ctx);
        assert!(tmp.path().join("new.txt").is_file());
        assert!(!tmp.path().join("old.txt").exists());
        assert_eq!(
            app.paths(),
            vec![tmp.path().canonicalize().unwrap().join("new.txt")]
        );
        // It was recorded in the history, so it can be undone.
        app.command(25, &mut ctx).unwrap();
        settle(&mut app, &mut ctx);
        assert!(tmp.path().join("old.txt").is_file());
    }
    #[test]
    fn escape_cancels_and_a_new_folder_keeps_its_temporary_name() {
        let (tmp, mut app, mut ctx) = app(&["keep.txt"]);
        app.select_index(0, false, false);
        key(&mut app, &mut ctx, Key::F2, None, false);
        typed(&mut app, &mut ctx, "zzz");
        key(&mut app, &mut ctx, Key::Escape, None, false);
        assert!(app.inline.rename.is_none());
        assert!(app.scene.widget(ElementId(INPUT)).is_none());
        assert!(app.workers.is_empty());
        assert_eq!(names(tmp.path()), BTreeSet::from(["keep.txt".to_owned()]));
        key(&mut app, &mut ctx, Key::Character('n'), None, true);
        settle(&mut app, &mut ctx);
        typed(&mut app, &mut ctx, "x");
        key(&mut app, &mut ctx, Key::Escape, None, false);
        assert!(app.inline.rename.is_none());
        assert!(tmp.path().join("New Folder").is_dir());
        assert_eq!(app.workers.len(), 0);
    }
    #[test]
    fn typing_while_renaming_does_not_filter_the_folder() {
        let (_tmp, mut app, mut ctx) = app(&["alpha", "beta"]);
        app.select_index(0, false, false);
        key(&mut app, &mut ctx, Key::F2, None, false);
        typed(&mut app, &mut ctx, "qb ");
        assert!(app.bar.is_none(), "type-to-filter stayed off");
        assert_eq!(app.items.len(), 2);
        assert_eq!(field_text(&app), "qb ");
        // Shortcuts are the field's too: Ctrl+A selects its text, Delete edits it.
        key(&mut app, &mut ctx, Key::Character('a'), None, true);
        key(&mut app, &mut ctx, Key::Delete, None, false);
        assert_eq!(field_text(&app), "");
        assert!(app.workers.is_empty(), "Delete did not trash the item");
        key(&mut app, &mut ctx, Key::Space, Some(" "), false);
        assert!(app.preview.is_none(), "Space did not open the preview");
        key(&mut app, &mut ctx, Key::Character('n'), Some("n"), true);
        key(&mut app, &mut ctx, Key::F2, None, false);
        assert!(app.workers.is_empty());
        assert!(app.inline.rename.is_some());
        key(&mut app, &mut ctx, Key::Down, None, false);
        assert_eq!(
            app.selected,
            BTreeSet::from([0]),
            "arrows stayed in the field"
        );
    }
    #[test]
    fn empty_unchanged_invalid_and_taken_names() {
        let (tmp, mut app, mut ctx) = app(&["a", "b"]);
        app.select_index(0, false, false);
        let set = |app: &mut Files, ctx: &mut AppContext, text: &str| {
            key(app, ctx, Key::Character('a'), None, true);
            key(app, ctx, Key::Delete, None, false);
            typed(app, ctx, text);
        };
        // Unchanged: nothing runs.
        key(&mut app, &mut ctx, Key::F2, None, false);
        key(&mut app, &mut ctx, Key::Enter, None, false);
        assert!(app.inline.rename.is_none() && app.workers.is_empty());
        // Empty: nothing runs either.
        key(&mut app, &mut ctx, Key::F2, None, false);
        set(&mut app, &mut ctx, "");
        key(&mut app, &mut ctx, Key::Enter, None, false);
        assert!(app.inline.rename.is_none() && app.workers.is_empty());
        // Invalid and taken names keep the field open with the reason in the footer.
        for (bad, reason) in [("x/y", "one filename"), ("b", "already exists")] {
            key(&mut app, &mut ctx, Key::F2, None, false);
            set(&mut app, &mut ctx, bad);
            key(&mut app, &mut ctx, Key::Enter, None, false);
            assert!(app.inline.rename.is_some(), "{bad}");
            assert!(app.status.contains(reason), "{}", app.status);
            assert!(app.footer_label().contains(reason));
            assert_eq!(app.scene.focus(), Some(ElementId(INPUT)));
            assert_eq!(field_text(&app), bad);
            assert!(app.workers.is_empty());
            key(&mut app, &mut ctx, Key::Escape, None, false);
        }
        assert_eq!(
            names(tmp.path()),
            BTreeSet::from(["a".to_owned(), "b".to_owned()])
        );
    }
    #[test]
    fn clicking_away_commits_and_the_marquee_stays_out_of_the_field() {
        let (tmp, mut app, mut ctx) = app(&["a", "b"]);
        app.select_index(0, false, false);
        key(&mut app, &mut ctx, Key::F2, None, false);
        typed(&mut app, &mut ctx, "c");
        let field = app.scene.bounds(ElementId(INPUT)).unwrap();
        let inside = [field.x + 4.0, field.y + 4.0];
        assert!(!app.pointer(&Input::PointerDown(inside), &mut ctx).unwrap());
        assert!(app.marquee.is_none(), "no rubber band in the field");
        assert!(app.inline.rename.is_some());
        // A press on empty space commits (and the marquee takes the press).
        let view = app.scene.bounds(ElementId(80)).unwrap();
        let empty = [view.x + view.width / 2.0, view.y + view.height - 20.0];
        assert!(app.pointer(&Input::PointerDown(empty), &mut ctx).unwrap());
        assert!(app.inline.rename.is_none());
        settle(&mut app, &mut ctx);
        assert!(tmp.path().join("c").is_file(), "{:?}", names(tmp.path()));
    }
    #[test]
    fn losing_focus_commits() {
        let (tmp, mut app, mut ctx) = app(&["a"]);
        app.select_index(0, false, false);
        key(&mut app, &mut ctx, Key::F2, None, false);
        typed(&mut app, &mut ctx, "z");
        app.scene.set_focus(None).unwrap();
        app.render(&mut ctx).unwrap();
        assert!(app.inline.rename.is_none());
        settle(&mut app, &mut ctx);
        assert!(tmp.path().join("z").is_file(), "{:?}", names(tmp.path()));
    }
    #[test]
    fn rename_needs_exactly_one_item() {
        let (_tmp, mut app, mut ctx) = app(&["a", "b"]);
        assert!(app.command(17, &mut ctx).is_err());
        app.selected = BTreeSet::from([0, 1]);
        assert!(app.command(17, &mut ctx).is_err());
        assert!(app.inline.rename.is_none());
    }
    #[test]
    fn long_name_text_is_never_clipped_in_grid_or_list() {
        use knave_ui::{DisplayCommand, toolkit::Caret};
        struct ProportionalMetrics;
        impl TextMeasurer for ProportionalMetrics {
            fn measure(
                &mut self,
                text: &str,
                style: &knave_ui::TextStyle,
                _width: f32,
            ) -> TextLayout {
                let mut x = 0.0;
                let mut carets = Vec::new();
                for (byte, _) in text.char_indices() {
                    carets.push(Caret {
                        byte,
                        x,
                        y: 0.0,
                        height: style.line_height,
                    });
                    x += 8.4;
                }
                carets.push(Caret {
                    byte: text.len(),
                    x,
                    y: 0.0,
                    height: style.line_height,
                });
                TextLayout {
                    size: [x, style.line_height],
                    carets,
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
        let medium = "medium_filename_here.txt";
        let long = "this_is_a_very_long_filename_that_does_not_fit_inside_the_box.txt";
        let ultra = format!("{}.txt", "a_very_long_segment_".repeat(12));
        for (list, fname) in [
            (false, medium),
            (false, long),
            (false, ultra.as_str()),
            (true, ultra.as_str()),
        ] {
            crate::TEST_STATE.with(|s| *s.borrow_mut() = Some(scratch()));
            let tmp = scratch();
            fs::write(tmp.path().join(fname), b"x").unwrap();
            let mut app = new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
            app.prefs.defaults.list = Some(list);
            app.prefs.folders.clear();
            let mut ctx = AppContext::headless([1000.0, 670.0], 1.0);
            app.render(&mut ctx).unwrap();
            app.scene.layout(ctx.inner_size(), &mut ProportionalMetrics);
            app.select_index(0, false, false);
            app.start_rename().unwrap();
            app.render(&mut ctx).unwrap();
            app.scene.layout(ctx.inner_size(), &mut ProportionalMetrics);
            // Run two frames so knave-ui applies horizontal scroll offset updates.
            let _ = app
                .scene
                .display_list(ctx.inner_size(), &mut ProportionalMetrics);
            let dl = app
                .scene
                .display_list(ctx.inner_size(), &mut ProportionalMetrics)
                .clone();
            let (bounds, clip, align) = dl
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    DisplayCommand::Text {
                        bounds,
                        text,
                        clip,
                        style,
                        ..
                    } if text == fname => Some((*bounds, *clip, style.align)),
                    DisplayCommand::RichText {
                        bounds,
                        spans,
                        clip,
                        style,
                        ..
                    } if spans.iter().map(|s| s.text.as_str()).collect::<String>() == fname => {
                        Some((*bounds, *clip, style.align))
                    }
                    _ => None,
                })
                .expect("rename text draw command");
            let clip = clip.expect("rename text clip");
            assert_eq!(align, knave_ui::TextAlign::Start, "list={list} {fname}");
            // knave-renderer intersects bounds with clip; horizontal bounds must cover the full clip.
            assert!(
                bounds.x <= clip.x + 0.5
                    && bounds.x + bounds.width >= clip.x + clip.width - 0.5
                    && bounds.height > 0.0
                    && bounds.y + bounds.height > clip.y
                    && bounds.y < clip.y + clip.height,
                "list={list} bounds={bounds:?} does not cover clip={clip:?}"
            );
        }
    }
}
