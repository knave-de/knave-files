//! The inline bar above the file grid: type-to-filter and recursive search.
use super::*;
use crate::design::glyph;

const BASE: u64 = 6_000_000_000;
const COLUMN: u64 = BASE;
const ROW: u64 = BASE + 1;
pub const INPUT: u64 = BASE + 2;
pub const NAMES: u64 = BASE + 3;
pub const CONTENTS: u64 = BASE + 4;
pub const CLOSE: u64 = BASE + 5;
const SEGMENTS: u64 = BASE + 6;
const LABEL: u64 = BASE + 7;
const STATUS: u64 = BASE + 8;
const ICON: u64 = BASE + 9;
const CLOSE_ICON: u64 = BASE + 10;

/// Whether `id` belongs to a control of the bar.
pub fn owns(id: u64) -> bool {
    (BASE..BASE + 100).contains(&id)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Narrow the current folder's listing by name as the user types.
    Filter,
    /// Recursive search by file name.
    Names,
    /// Recursive search by file contents.
    Contents,
}

pub struct Bar {
    pub kind: Kind,
    pub text: String,
    /// The query whose results the grid shows.
    pub searched: Option<String>,
    /// Move keyboard focus into the input on the next render.
    pub focus: bool,
}
impl Bar {
    pub fn new(kind: Kind, text: String) -> Self {
        Self {
            kind,
            text,
            searched: None,
            focus: true,
        }
    }
    /// The lowercase name filter in effect, if any.
    pub fn needle(&self) -> Option<String> {
        (self.kind == Kind::Filter && !self.text.is_empty()).then(|| self.text.to_lowercase())
    }
}

/// Case-insensitive substring test; `needle` is already lowercase.
pub fn matches(name: &str, needle: &str) -> bool {
    name.to_lowercase().contains(needle)
}

/// Whether a key press with this text should start typing into the bar.
pub fn typed(text: Option<&str>) -> Option<&str> {
    text.filter(|t| !t.is_empty() && t.chars().all(|c| !c.is_control()) && *t != " ")
}

impl Files {
    pub fn find_bar(&self) -> AppResult<Option<Element>> {
        let Some(bar) = &self.bar else {
            return Ok(None);
        };
        let filter = bar.kind == Kind::Filter;
        let placeholder = if filter {
            "Type to filter this folder"
        } else {
            "Search in this folder and its subfolders"
        };
        let edit = match self.scene.widget(ElementId(INPUT)) {
            // Keep the caret and selection while the user edits in the middle.
            Some(Widget::TextInput(edit)) if edit.text() == bar.text => edit.clone(),
            _ => TextEdit::new(&bar.text)?,
        }
        .with_placeholder(placeholder)?;
        let ink = self.ink();
        let mut row = vec![
            glyph(ICON, "Search", ink, 16.),
            text(LABEL, if filter { "Filter" } else { "Search" })
                .class("muted")
                .layout(Layout::new().width(Length::Px(if filter { 40. } else { 50. }))),
            Element::new(INPUT, Widget::TextInput(edit)).layout(Layout {
                width: Length::Fill,
                height: Length::Px(32.),
                ..Default::default()
            }),
        ];
        let status = if filter {
            "Enter to search subfolders".to_owned()
        } else {
            let count = self.items.len();
            match &bar.searched {
                _ if self.search.is_some() => "Searching…".to_owned(),
                Some(q) => format!(
                    "{count} {} for “{q}”",
                    if count == 1 { "result" } else { "results" }
                ),
                None => "Press Enter to search".to_owned(),
            }
        };
        if !filter {
            let chip = |id, label: &str, on| {
                btn(id, label)
                    .class(if on { "chip-on" } else { "chip" })
                    .layout(Layout::new().width(Length::Px(78.)).height(Length::Px(26.)))
            };
            row.push(
                panel(
                    SEGMENTS,
                    Flow::Row,
                    vec![
                        chip(NAMES, "Names", bar.kind == Kind::Names),
                        chip(CONTENTS, "Contents", bar.kind == Kind::Contents),
                    ],
                )
                .class("segmented")
                .layout(Layout {
                    flow: Flow::Row,
                    width: Length::Px(170.),
                    gap: 2.,
                    ..Default::default()
                }),
            )
        }
        row.push(
            text(STATUS, status)
                .class("muted")
                .text_wrap(knave_ui::TextWrap::None)
                .ellipsize(true)
                .layout(Layout::new().width(Length::Px(if filter { 170. } else { 210. }))),
        );
        row.push(
            btn(CLOSE, "")
                .class("tool")
                .tooltip("Close   Esc")
                .layout(Layout {
                    width: Length::Px(30.),
                    height: Length::Px(30.),
                    align: Align::Center,
                    padding: 6.,
                    ..Default::default()
                })
                .children(vec![glyph(CLOSE_ICON, "Cancel", ink, 16.)]),
        );
        let row = panel(ROW, Flow::Row, row).class("findbar").layout(Layout {
            flow: Flow::Row,
            width: Length::Fill,
            align: Align::Center,
            gap: 10.,
            ..Default::default()
        });
        Ok(Some(row))
    }

    /// Stack the bar above the grid.
    pub fn with_find_bar(&self, viewport: Element) -> AppResult<Element> {
        Ok(match self.find_bar()? {
            Some(bar) => panel(COLUMN, Flow::Column, vec![bar, viewport]).layout(Layout {
                flow: Flow::Column,
                width: Length::Fill,
                height: Length::Fill,
                gap: 0.,
                ..Default::default()
            }),
            None => viewport,
        })
    }

    /// Open the bar for a recursive search, keeping any text already typed.
    pub fn open_bar(&mut self, kind: Kind) {
        let (text, was_filter) = self
            .bar
            .take()
            .map_or((String::new(), false), |b| (b.text, b.kind == Kind::Filter));
        self.bar = Some(Bar::new(kind, text));
        if was_filter {
            self.arrange(true)
        }
    }

    /// Close the bar, stop any search and, with `restore`, show the folder again.
    pub fn close_bar(&mut self, restore: bool) {
        let Some(bar) = self.bar.take() else { return };
        if let Some(s) = self.search.take() {
            s.cancel.store(true, Ordering::Relaxed)
        }
        if restore && (self.filtered || bar.needle().is_some()) {
            self.arrange(true)
        }
        self.status.clear()
    }

    /// The user typed `s` with the file view focused.
    pub fn bar_type(&mut self, s: &str) {
        let bar = self
            .bar
            .get_or_insert_with(|| Bar::new(Kind::Filter, String::new()));
        let text = format!("{}{s}", bar.text);
        bar.focus = true;
        self.bar_text(text)
    }

    /// The input's text changed.
    pub fn bar_text(&mut self, text: String) {
        let Some(bar) = &mut self.bar else { return };
        let changed = bar.text != text;
        bar.text = text;
        if changed && bar.kind == Kind::Filter {
            self.arrange(true)
        }
    }

    /// Enter in the input: run the recursive search.
    pub fn bar_submit(&mut self, text: String, ctx: &AppContext) {
        if self.in_trash() {
            self.status = "Search is not available in the Trash".into();
            return;
        }
        let Some(bar) = &mut self.bar else { return };
        bar.text = text;
        if bar.kind == Kind::Filter {
            bar.kind = Kind::Names;
            self.arrange(true)
        }
        self.start_search(ctx)
    }

    pub fn start_search(&mut self, ctx: &AppContext) {
        if self.in_trash() {
            return;
        }
        let Some(bar) = &mut self.bar else { return };
        let query = bar.text.clone();
        let contents = bar.kind == Kind::Contents;
        if query.trim().is_empty() {
            if bar.searched.take().is_some() || self.search.is_some() {
                self.arrange(false)
            }
            return;
        }
        bar.searched = None;
        let (tx, rx) = mpsc::channel();
        let dir = self.dir.clone();
        let hidden = self.prefs().1;
        let wake = ctx.wake_handle();
        let cancel = Arc::new(AtomicBool::new(false));
        self.reset();
        self.search = Some(Search {
            rx,
            cancel: cancel.clone(),
            query: query.clone(),
        });
        self.status.clear();
        std::thread::spawn(move || {
            let _ = tx.send(search::find(&dir, &query, contents, hidden, &cancel));
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// A control of the bar was activated.
    pub fn bar_command(&mut self, id: u64, ctx: &AppContext) {
        match id {
            CLOSE => self.close_bar(true),
            NAMES | CONTENTS => {
                let kind = if id == NAMES {
                    Kind::Names
                } else {
                    Kind::Contents
                };
                if let Some(bar) = &mut self.bar
                    && bar.kind != kind
                {
                    bar.kind = kind;
                    bar.focus = true;
                    // Results on screen belong to the other kind: run them again.
                    if bar.searched.is_some() || self.search.is_some() {
                        self.start_search(ctx)
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_ignoring_case() {
        assert!(matches("Holiday Photos.PNG", "photos"));
        assert!(matches("README.md", "read"));
        assert!(matches("ÄPFEL.txt", "äpfel"));
        assert!(!matches("notes.txt", "note5"));
    }

    #[test]
    fn typed_accepts_printable_text_only() {
        assert_eq!(typed(Some("a")), Some("a"));
        assert_eq!(typed(Some("é")), Some("é"));
        assert_eq!(typed(Some(" ")), None);
        assert_eq!(typed(Some("\r")), None);
        assert_eq!(typed(Some("\u{1b}")), None);
        assert_eq!(typed(Some("")), None);
        assert_eq!(typed(None), None);
    }

    #[test]
    fn only_the_filter_kind_has_a_needle() {
        let mut bar = Bar::new(Kind::Filter, "Ab".into());
        assert_eq!(bar.needle().as_deref(), Some("ab"));
        bar.text.clear();
        assert_eq!(bar.needle(), None);
        let bar = Bar::new(Kind::Names, "ab".into());
        assert_eq!(bar.needle(), None);
    }

    #[test]
    fn filter_narrows_and_restores_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        for n in [
            "Report.txt",
            "report-old.txt",
            "photo.png",
            ".report-hidden",
        ] {
            fs::write(dir.path().join(n), b"x").unwrap();
        }
        fs::create_dir(dir.path().join("Reports")).unwrap();
        let mut app = new_files(dir.path().canonicalize().unwrap(), None).unwrap();
        let names = |app: &Files| app.items.iter().map(|e| name(&e.path)).collect::<Vec<_>>();
        let all = names(&app).len();
        assert!(all >= 4);

        app.bar_type("R");
        app.bar_type("e");
        app.bar_type("p");
        assert_eq!(names(&app), ["Reports", "report-old.txt", "Report.txt"]);
        app.bar_text("PHOTO".into());
        assert_eq!(names(&app), ["photo.png"]);
        app.bar_text("zzz".into());
        assert!(app.items.is_empty());
        app.bar_text(String::new());
        assert_eq!(names(&app).len(), all);

        app.bar_text("rep".into());
        assert!(names(&app).len() < all);
        app.close_bar(true);
        assert!(app.bar.is_none());
        assert_eq!(names(&app).len(), all);
    }

    #[test]
    fn closing_the_filter_keeps_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            fs::write(dir.path().join(n), b"x").unwrap();
        }
        let mut app = new_files(dir.path().canonicalize().unwrap(), None).unwrap();
        app.bar_type("c");
        assert_eq!(app.items.len(), 1);
        app.selected.insert(0);
        app.close_bar(true);
        assert_eq!(app.items.len(), 3);
        assert_eq!(app.paths(), [app.dir.join("c.txt")]);
    }

    fn press(app: &mut Files, ctx: &mut AppContext, key: Key, text: Option<&str>) -> bool {
        let mut e = KeyEvent::new(key, true, false, KeyModifiers::default());
        e.text = text.map(str::to_owned);
        app.key_event(&e, ctx).unwrap()
    }

    #[test]
    fn typing_opens_a_focused_filter_and_escape_closes_it() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["alpha", "beta", "gamma"] {
            fs::write(dir.path().join(n), b"x").unwrap();
        }
        let mut app = new_files(dir.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        assert!(app.scene.widget(ElementId(INPUT)).is_none());

        assert!(press(&mut app, &mut ctx, Key::Character('b'), Some("b")));
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.scene.focus(), Some(ElementId(INPUT)));
        assert!(matches!(
            app.scene.widget(ElementId(INPUT)),
            Some(Widget::TextInput(e)) if e.text() == "b"
        ));
        // Typing keeps going into the bar when the file view regains focus.
        app.scene.set_focus(None).unwrap();
        assert!(press(&mut app, &mut ctx, Key::Character('e'), Some("e")));
        assert_eq!(app.bar.as_ref().unwrap().text, "be");

        assert!(press(&mut app, &mut ctx, Key::Escape, None));
        assert!(app.bar.is_none());
        assert_eq!(app.items.len(), 3);
        assert!(app.scene.widget(ElementId(INPUT)).is_none());
    }

    #[test]
    fn vim_letters_no_longer_navigate_and_space_is_not_typed() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("jar"), b"x").unwrap();
        let mut app = new_files(dir.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        // Space stays quick preview: it is handled and never typed into a bar.
        assert!(press(&mut app, &mut ctx, Key::Space, Some(" ")));
        assert!(app.bar.is_none());
        assert_eq!(app.status, "Select a file to preview");
        assert!(press(&mut app, &mut ctx, Key::Character('j'), Some("j")));
        assert_eq!(app.bar.as_ref().unwrap().text, "j");
        assert!(app.selected.is_empty());
    }

    #[test]
    fn search_bar_opens_in_each_mode_and_switches() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("one.txt"), b"x").unwrap();
        let mut app = new_files(dir.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.command(31, &mut ctx).unwrap();
        assert_eq!(app.bar.as_ref().unwrap().kind, Kind::Contents);
        app.render(&mut ctx).unwrap();
        assert_eq!(app.scene.focus(), Some(ElementId(INPUT)));
        assert!(app.scene.widget(ElementId(NAMES)).is_some());
        app.command(NAMES, &mut ctx).unwrap();
        assert_eq!(app.bar.as_ref().unwrap().kind, Kind::Names);
        app.command(14, &mut ctx).unwrap();
        assert_eq!(app.bar.as_ref().unwrap().kind, Kind::Names);
        app.command(CLOSE, &mut ctx).unwrap();
        assert!(app.bar.is_none());
    }
}
