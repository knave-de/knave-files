//! View options popover: how the current folder is shown and sorted, and the
//! defaults that new folders start from. Opened from the toolbar and the
//! sidebar; it stays open while its controls change the view.
use super::*;

/// The popover element itself. Its controls take the ids after it.
pub const POPUP: u64 = 7_500_000_000;
const GRID: u64 = POPUP + 1;
const LIST: u64 = POPUP + 2;
const NAME: u64 = POPUP + 3;
const MODIFIED: u64 = POPUP + 4;
const CREATED: u64 = POPUP + 5;
const SIZE: u64 = POPUP + 6;
const ASCENDING: u64 = POPUP + 7;
const DESCENDING: u64 = POPUP + 8;
const HIDDEN: u64 = POPUP + 9;
const DEFAULTS: u64 = POPUP + 10;
const RESET: u64 = POPUP + 11;
/// Ids of the labels, rules and groups in the card. Nothing is dispatched for them.
const HEADING: u64 = POPUP + 20;
const VIEW_LABEL: u64 = POPUP + 21;
const VIEW_GROUP: u64 = POPUP + 22;
const SORT_LABEL: u64 = POPUP + 23;
const SORT_GROUP: u64 = POPUP + 24;
const DIRECTION_GROUP: u64 = POPUP + 25;
const RULE: u64 = POPUP + 26;
const RULE_TWO: u64 = POPUP + 27;

const CARD_WIDTH: f32 = 300.;
const ROW: f32 = 32.;
const PADDING: f32 = 8.;
const GAP: f32 = 6.;
/// Distance from the window's top and right edges to the card. The top clears the toolbar.
const TOP: f32 = 60.;
const RIGHT: f32 = 12.;

/// Whether `id` is a control of the popover (dispatched to `view_command`).
pub fn owns(id: u64) -> bool {
    (GRID..=RESET).contains(&id)
}

/// Whether `id` opens the popover: toolbar tool 41 and the sidebar's command 32.
pub fn opens(id: u64) -> bool {
    matches!(id, 32 | 41)
}

/// Height of a fixed-height element in the card, or zero when it is sized by its content.
fn height(e: &Element) -> f32 {
    match e.layout.height {
        Length::Px(px) => px,
        _ => 0.,
    }
}

impl Files {
    fn folder_pref(&mut self) -> &mut Pref {
        self.prefs.folders.entry(self.dir.clone()).or_default()
    }

    /// Apply one control to the current folder's preferences, or to the defaults.
    fn view_change(&mut self, id: u64) {
        let (list, hidden, sort) = self.prefs();
        match id {
            GRID => self.folder_pref().list = Some(false),
            LIST => self.folder_pref().list = Some(true),
            NAME => self.folder_pref().sort = Some(if sort < 2 { sort } else { 0 }),
            MODIFIED => self.folder_pref().sort = Some(2),
            CREATED => self.folder_pref().sort = Some(3),
            SIZE => self.folder_pref().sort = Some(4),
            ASCENDING | DESCENDING if sort < 2 => {
                self.folder_pref().sort = Some((id == DESCENDING) as usize)
            }
            HIDDEN => self.folder_pref().hidden = Some(!hidden),
            DEFAULTS => {
                let d = &mut self.prefs.defaults;
                d.list = Some(list);
                d.hidden = Some(hidden);
                d.sort = Some(sort);
            }
            RESET => *self.folder_pref() = Pref::default(),
            _ => {}
        }
    }

    /// Handle a click or toggle inside the popover. The popover stays open.
    pub fn view_command(&mut self, id: u64) -> AppResult {
        self.view_change(id);
        self.save()?;
        self.arrange(true);
        Ok(())
    }

    /// Show the popover under the toolbar's right side.
    pub fn open_view_options(&mut self, ctx: &mut AppContext) -> AppResult {
        if self.view_menu {
            return Ok(());
        }
        self.view_menu = true;
        // The popup must be in the tree before it can be opened.
        self.render(ctx)?;
        self.scene.open_popup(ElementId(POPUP))?;
        Ok(())
    }

    /// Hide the popover, if it is open, and release its focus scope.
    pub fn close_view_options(&mut self) {
        if self.view_menu {
            self.view_menu = false;
            self.scene.close_popup();
        }
    }

    /// The popover card, positioned at the top right of the window.
    pub fn view_popover(&self, size: [f32; 2]) -> Element {
        let (list, hidden, sort) = self.prefs();
        let named = sort < 2;
        let chip = |id: u64, label: &str, on: bool, enabled: bool| {
            let mut b = btn(id, label)
                .class(if on { "chip-on" } else { "chip" })
                .layout(Layout::new().width(Length::Fill).height(Length::Fill));
            b.enabled = enabled;
            b
        };
        let segment = |id: u64, chips: Vec<Element>| {
            panel(id, Flow::Row, chips)
                .class("segmented")
                .layout(Layout {
                    flow: Flow::Row,
                    width: Length::Fill,
                    height: Length::Px(ROW),
                    gap: 2.,
                    ..Default::default()
                })
        };
        let label = |id: u64, text_: &str, height: f32| {
            text(id, text_)
                .class("muted")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(height)))
        };
        let rule = |id: u64| {
            let mut r = Element::new(id, Widget::Panel)
                .class("view-rule")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(1.)));
            r.paint_surface = true;
            r
        };
        let rows = vec![
            text(HEADING, "View options")
                .class("heading")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(20.))),
            label(VIEW_LABEL, "View", 16.),
            segment(
                VIEW_GROUP,
                vec![
                    chip(GRID, "Grid", !list, true),
                    chip(LIST, "List", list, true),
                ],
            ),
            label(SORT_LABEL, "Sort by", 16.),
            segment(
                SORT_GROUP,
                vec![
                    chip(NAME, "Name", named, true),
                    chip(MODIFIED, "Modified", sort == 2, true),
                    chip(CREATED, "Created", sort == 3, true),
                    chip(SIZE, "Size", sort == 4, true),
                ],
            ),
            segment(
                DIRECTION_GROUP,
                vec![
                    chip(ASCENDING, "Ascending", sort == 0, named),
                    chip(DESCENDING, "Descending", sort == 1, named),
                ],
            ),
            rule(RULE),
            Element::new(
                HIDDEN,
                Widget::Checkbox {
                    label: "Show hidden files   Ctrl+H".into(),
                    checked: hidden,
                },
            )
            .ellipsize(true)
            .layout(Layout::new().width(Length::Fill).height(Length::Px(ROW))),
            rule(RULE_TWO),
            btn(DEFAULTS, "Use these as default for all folders")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(ROW))),
            btn(RESET, "Reset this folder to defaults")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(ROW))),
        ];
        let content =
            rows.iter().map(height).sum::<f32>() + GAP * (rows.len() - 1) as f32 + 2. * PADDING;
        let [w, h] = size;
        let mut card = Element::new(POPUP, Widget::Popup { modal: false })
            .class("palette")
            .layout(Layout {
                width: Length::Px(CARD_WIDTH),
                height: Length::Px(content),
                flow: Flow::Column,
                gap: GAP,
                padding: PADDING,
                // Margins pin the card's box to the top right corner of the window.
                margin: Insets {
                    top: TOP,
                    right: RIGHT,
                    bottom: (h - TOP - content).max(0.),
                    left: (w - CARD_WIDTH - RIGHT).max(0.),
                },
                ..Default::default()
            })
            .children(rows);
        card.paint_surface = true;
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    const WINDOW: [f32; 2] = [1000., 670.];

    fn app(dir: &tempfile::TempDir) -> Files {
        crate::new_files(dir.path().canonicalize().unwrap(), None).unwrap()
    }

    fn layout(app: &mut Files, ctx: &AppContext) {
        app.scene.layout(ctx.inner_size(), &mut Metrics);
    }

    fn press_escape(app: &mut Files, ctx: &mut AppContext) -> bool {
        let e = KeyEvent::new(Key::Escape, true, false, KeyModifiers::default());
        app.key_event(&e, ctx).unwrap()
    }

    #[test]
    fn tool_41_opens_the_card_at_the_top_right() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&dir);
        let mut ctx = AppContext::headless(WINDOW, 1.0);
        app.dispatch(41, &mut ctx).unwrap();
        assert!(app.view_menu);
        layout(&mut app, &ctx);
        let card = app
            .scene
            .bounds(ElementId(POPUP))
            .expect("popover is laid out");
        assert!((card.x + card.width - (WINDOW[0] - RIGHT)).abs() < 0.5);
        assert!((card.y - TOP).abs() < 0.5);
        assert!((card.width - CARD_WIDTH).abs() < 0.5);
        // Every control sits inside the card, so nothing spills past its edge.
        for id in [GRID, LIST, NAME, SIZE, ASCENDING, HIDDEN, DEFAULTS, RESET] {
            let b = app
                .scene
                .bounds(ElementId(id))
                .expect("control is laid out");
            assert!(
                b.y >= card.y && b.y + b.height <= card.y + card.height + 0.5,
                "{id}"
            );
        }
    }

    #[test]
    fn escape_and_outside_clicks_close_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&dir);
        let mut ctx = AppContext::headless(WINDOW, 1.0);
        app.dispatch(32, &mut ctx).unwrap();
        assert!(app.view_menu);
        assert!(press_escape(&mut app, &mut ctx));
        assert!(!app.view_menu);
        assert!(app.scene.bounds(ElementId(POPUP)).is_none());

        app.dispatch(41, &mut ctx).unwrap();
        layout(&mut app, &ctx);
        // A press outside the card closes it and the toolkit reports that as an action.
        let outside = app.scene.event(Input::PointerDown([20., 600.]));
        match outside.action {
            Some(action) => app.action(action, &mut ctx).unwrap(),
            None => panic!("outside press should report the popup closed"),
        }
        assert!(!app.view_menu);
    }

    #[test]
    fn controls_change_the_current_folder_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&dir);
        let folder = app.dir.clone();
        let defaults = app.prefs.defaults;
        app.view_change(LIST);
        assert_eq!(app.prefs.folders[&folder].list, Some(true));
        app.view_change(GRID);
        assert_eq!(app.prefs.folders[&folder].list, Some(false));
        app.view_change(HIDDEN);
        assert_eq!(app.prefs.folders[&folder].hidden, Some(true));
        app.view_change(MODIFIED);
        assert_eq!(app.prefs.folders[&folder].sort, Some(2));
        // Direction only applies to name sorting, so it is ignored here.
        app.view_change(ASCENDING);
        assert_eq!(app.prefs.folders[&folder].sort, Some(2));
        app.view_change(NAME);
        assert_eq!(app.prefs.folders[&folder].sort, Some(0));
        app.view_change(DESCENDING);
        assert_eq!(app.prefs.folders[&folder].sort, Some(1));
        app.view_change(SIZE);
        assert_eq!(app.prefs.folders[&folder].sort, Some(4));
        assert_eq!(app.prefs.defaults.list, defaults.list);
        assert_eq!(app.prefs.defaults.hidden, defaults.hidden);
        assert_eq!(app.prefs.defaults.sort, defaults.sort);
    }

    #[test]
    fn use_as_default_copies_the_current_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&dir);
        app.view_change(LIST);
        app.view_change(HIDDEN);
        app.view_change(CREATED);
        app.view_change(DEFAULTS);
        assert_eq!(app.prefs.defaults.list, Some(true));
        assert_eq!(app.prefs.defaults.hidden, Some(true));
        assert_eq!(app.prefs.defaults.sort, Some(3));
        // The folder keeps its own values; the defaults are a separate copy.
        assert_eq!(app.prefs.folders[&app.dir].list, Some(true));
    }

    #[test]
    fn reset_clears_the_current_folder_override() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&dir);
        let folder = app.dir.clone();
        app.view_change(LIST);
        app.view_change(RESET);
        assert!(app.prefs.folders[&folder].list.is_none());
        assert!(app.prefs.folders[&folder].sort.is_none());
    }
}
