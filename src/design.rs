use super::*;
use knave_ui::{ImageFit, ImageStyle, UiImage};
use std::cell::RefCell;

thread_local! {static ICONS:RefCell<HashMap<String,UiImage>>=RefCell::new(HashMap::new());}
thread_local! {static FOLDER:RefCell<Folder>=RefCell::new(Folder::from_accents(None, None, None));}

/// Folder icon colours, all derived from the theme's accent tokens.
#[derive(Clone, PartialEq, Debug)]
pub struct Folder {
    top: String,
    bottom: String,
    back: String,
    paper: String,
    mark: String,
}
fn hex(c: knave_ui::Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
}
/// Blend `c` toward `to` by `t` (0 keeps `c`, 1 gives `to`).
fn mix(c: knave_ui::Color, to: [u8; 3], t: f32) -> knave_ui::Color {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    knave_ui::Color::rgba(f(c.red, to[0]), f(c.green, to[1]), f(c.blue, to[2]), 255)
}
impl Folder {
    fn from_accents(
        accent: Option<knave_ui::Color>,
        hover: Option<knave_ui::Color>,
        pressed: Option<knave_ui::Color>,
    ) -> Self {
        // Only used before a theme is available (and in tests).
        let accent = accent.unwrap_or(knave_ui::Color::rgba(96, 203, 237, 255));
        let hover = hover.unwrap_or(accent);
        let pressed = pressed.unwrap_or(accent);
        Self {
            top: hex(mix(hover, [255; 3], 0.15)),
            bottom: hex(pressed),
            back: hex(mix(pressed, [0; 3], 0.3)),
            paper: hex(mix(accent, [255; 3], 0.8)),
            mark: hex(mix(pressed, [0; 3], 0.5)),
        }
    }
}
/// Take the folder colours from the active theme's accent tokens.
pub fn use_theme(scene: &Scene) {
    let folder = Folder::from_accents(
        scene.theme_color("--accent"),
        scene.theme_color("--accent-hover"),
        scene.theme_color("--accent-pressed"),
    );
    FOLDER.with(|f| {
        if *f.borrow() != folder {
            *f.borrow_mut() = folder
        }
    });
}
fn picture(svg: String) -> UiImage {
    ICONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache
            .entry(svg.clone())
            .or_insert_with(|| UiImage::from_svg(&svg, 128, 128).expect("valid embedded icon"))
            .clone()
    })
}
pub fn image_element(id: u64, image: UiImage, px: f32) -> Element {
    Element::new(
        id,
        Widget::Image(
            image,
            ImageStyle {
                fit: ImageFit::Contain,
                opacity: 1.,
                corner_radius: 0.,
            },
        ),
    )
    .layout(Layout::new().width(Length::Px(px)).height(Length::Px(px)))
}
pub fn glyph(id: u64, key: &str, color: &str, px: f32) -> Element {
    let path = match key {
        "Terminal" => "M3 4h18v16H3zM7 9l3 3-3 3m6 0h4",
        "New file" => "M13 3H6q-2 0-2 2v14h7M13 3l5 5v4M13 3v6h5M14 17h8m-4-4v8",
        "Rename" => "M4 15l11-11q2-2 5 1t0 4L9 20l-6 1zM13 6l5 5",
        "Hidden" => "M2 12q10-16 20 0-10 16-20 0M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
        "Back" => "M15 5l-7 7 7 7",
        "Forward" => "M9 5l7 7-7 7",
        "Chevron" => "M9 6l6 6-6 6",
        "Up" => "M5 11l7-7 7 7M12 4v16",
        "Refresh" => "M20 10a8 8 0 1 0 -1 7M20 4v6h-6",
        "Search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
        "New folder" => "M3 7V5q0-1 1-1h6l2 3h8q1 0 1 1v4M3 7v11q0 1 1 1h8M15 17h7M18.5 13.5v7",
        "List" => "M4 6h1m4 0h11M4 12h1m4 0h11M4 18h1m4 0h11",
        "Grid" => "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
        "View options" => "M3 5h11M3 11h8M3 17h5M17 6v14m-4-4 4 4 4-4",
        "Actions" => "M4 12h.6M11.7 12h.6M19.4 12h.6",
        "Home" => "M3 10l9-7 9 7M5 9v11h5v-6h4v6h5V9",
        "Downloads" => "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
        "Trash" => "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15m-8 4v7m4-7v7",
        "File system" => "M3 14l3-10h12l3 10v5H3zM3 14h18M16 16.5h1",
        "Drive" => "M3 14h18v5H3zM5 14l2-8h10l2 8M17 16.5h.01",
        "Undo tree" => "M4 5v6h6M4 11a8 8 0 1 1 2 7M12 8v5l3 2",
        "Settings" => {
            "M4 6h5m4 0h7M4 12h10m4 0h2M4 18h2m4 0h10M9 4h4v4H9zM14 10h4v4h-4zM6 16h4v4H6z"
        }
        "Cancel" => "M5 5l14 14M19 5 5 19",
        "Pin" => "M15 4.5l-4 4-4 1.5-1.5 1.5 7 7 1.5-1.5 1.5-4 4-4M9 15l-4.5 4.5M14.5 4 20 9.5",
        _ => "M4 3h16v18l-8-6-8 6z",
    };
    let stroke = if key == "Actions" { 3.8 } else { 1.8 };
    image_element(
        id,
        picture(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" stroke="{color}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round" fill="none"/></svg>"#
        )),
        px,
    )
}
pub fn item(id: u64, e: &Entry, list: bool, preview: Option<UiImage>) -> Element {
    image_element(id, image(e, preview), if list { 24. } else { 62. })
}
/// The entry's thumbnail when one is cached, otherwise its file-type icon.
pub fn image(e: &Entry, preview: Option<UiImage>) -> UiImage {
    if let Some(image) = preview {
        return image;
    }
    let ext = e
        .path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_lowercase();
    let art = if e.folder {
        let motif = match name(&e.path).as_str() {
            "Music" => {
                "M30 36V21l13-3v15m-13 3a4 3 0 1 1-8 0 4 3 0 1 1 8 0m13-3a4 3 0 1 1-8 0 4 3 0 1 1 8 0"
            }
            "Downloads" => "M32 20v17m-7-7 7 7 7-7M22 40h20",
            "Documents" => "M25 20h10l5 5v16H25zM29 30h7m-7 5h7",
            "Pictures" => "M21 22h22v17H21zM22 36l7-7 5 5 3-3 5 5",
            "Videos" => "M21 23h16v15H21zM37 28l7-4v13l-7-4",
            _ => "",
        };
        let Folder {
            top,
            bottom,
            back,
            paper,
            mark,
        } = FOLDER.with(|f| f.borrow().clone());
        format!(
            r##"<defs><linearGradient id="f" x2="0" y2="1"><stop stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient></defs><path fill="{back}" d="M3 14q0-5 5-5h15l6 5h27q5 0 5 5v30q0 5-5 5H8q-5 0-5-5z"/><rect x="7" y="17" width="50" height="26" rx="3" fill="{paper}"/><path fill="url(#f)" d="M2 24q0-4 4-4h19l5-3h28q4 0 4 4l-2 29q0 5-5 5H9q-5 0-5-5z"/><path d="{motif}" transform="translate(0 6)" fill="none" stroke="{mark}" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>"##
        )
    } else {
        let (tone, mark) = match ext.as_str() {
            "pdf" => (
                "#ec6066",
                "M22 40q12-19 8-20-5 1 3 12t10 4q-2-6-19 0-8 4-2 4",
            ),
            "jpg" | "jpeg" | "png" | "svg" | "webp" => {
                ("#22aa86", "M20 39l9-11 7 8 4-4 5 7M37 25h1")
            }
            "zip" | "gz" | "xz" | "tar" => {
                ("#df9c3b", "M31 18h3m-6 4h3m0 4h3m-6 4h3m0 4h3m-6 4h6v6h-6z")
            }
            "rs" | "js" | "py" | "html" | "toml" | "json" => {
                ("#9476db", "M26 27l-6 6 6 6m12-12 6 6-6 6m-4-16-5 20")
            }
            _ => ("#6584aa", "M21 24h11M21 30h21M21 36h21M21 42h14"),
        };
        format!(
            r##"<path fill="#e5ebf3" d="M16 4h21l15 15v37q0 4-4 4H16q-4 0-4-4V8q0-4 4-4z"/><path fill="#b5c8de" d="M37 4v11q0 4 4 4h11z"/><path d="{mark}" stroke="{tone}" stroke-width="2.6" stroke-linecap="round" fill="none"/><path fill="{tone}" d="M12 51h40v5q0 4-4 4H16q-4 0-4-4z"/>"##
        )
    };
    picture(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">{art}</svg>"#
    ))
}
impl Files {
    pub fn ink(&self) -> &'static str {
        if self.scene.theme() == Theme::Light {
            "#3a4859"
        } else {
            "#c5d1df"
        }
    }
    fn tool(&self, id: u64, title: &str) -> Element {
        let mut button = btn(id, "")
            .class("tool")
            .tooltip(title)
            .layout(Layout {
                width: Length::Px(34.),
                height: Length::Px(34.),
                align: Align::Center,
                padding: 7.,
                ..Default::default()
            })
            .children(vec![glyph(20000 + id, title, self.ink(), 20.)]);
        button.enabled = match id {
            10 => !self.back.is_empty(),
            11 => !self.forward.is_empty(),
            12 => self.dir.parent().is_some() && !self.in_trash(),
            15 => !self.in_trash(),
            _ => true,
        };
        button
    }
    /// Muted ink for separators and secondary text.
    fn muted(&self) -> &'static str {
        if self.scene.theme() == Theme::Light {
            "#7a8796"
        } else {
            "#8d9db0"
        }
    }
    /// The location box turned into a text input, prefilled and selected on its first frame.
    fn path_input(&self, avail: f32) -> Element {
        let Ok(mut edit) = TextEdit::new(&self.input) else {
            return self.crumb_bar(avail);
        };
        if self.path_fresh {
            edit.select_all();
        }
        Element::new(109, Widget::TextInput(edit))
            .class("path-edit")
            .tooltip("Enter to go · Esc to cancel")
            .layout(Layout {
                width: Length::Fill,
                height: Length::Px(36.),
                ..Default::default()
            })
    }
    /// Breadcrumbs for the current folder: the folder itself plus as many of its nearest
    /// parents as fit in `avail` pixels, with the rest collapsed into a leading `…`.
    fn crumb_bar(&self, avail: f32) -> Element {
        const MAX: usize = 8;
        const SEP: f32 = 14.;
        const GAP: f32 = 2.;
        const FILLER: f32 = 44.;
        const ELLIPSIS: f32 = 30.;
        let estimate = |n: &str, bold: bool| {
            let w: f32 = n
                .chars()
                .map(|c| match c {
                    'i' | 'l' | 'j' | 't' | 'f' | 'r' | 'I' | '.' | ',' | ':' | ';' | '\''
                    | '|' | '!' | '1' | ' ' => 4.2,
                    'm' | 'w' | 'M' | 'W' | '@' => 11.8,
                    c if c.is_uppercase() => 9.4,
                    _ => 7.8,
                })
                .sum();
            w * if bold { 1.08 } else { 1. } + 22.
        };
        // The Trash is one crumb, not the path of its folder.
        let trash = self.in_trash();
        let ancestors: Vec<&Path> = if trash {
            vec![self.dir.as_path()]
        } else {
            self.dir.ancestors().collect()
        };
        let label = |p: &Path| {
            if trash {
                "Trash".to_owned()
            } else if p == home() {
                "Home".to_owned()
            } else {
                name(p)
            }
        };
        let room = avail - FILLER;
        let current = label(ancestors[0]);
        let current_w = estimate(&current, true).min(room).max(60.);
        let mut used = current_w;
        let mut shown = vec![(ancestors[0], current, current_w)];
        for (i, p) in ancestors.iter().enumerate().take(MAX).skip(1) {
            let n = label(p);
            let w = estimate(&n, false).min(220.);
            let reserve = if i + 1 < ancestors.len() {
                ELLIPSIS + SEP + 2. * GAP
            } else {
                0.
            };
            if used + w + SEP + 2. * GAP + reserve > room {
                break;
            }
            used += w + SEP + 2. * GAP;
            shown.push((p, n, w));
        }
        let mut row = vec![];
        let chevron = |i: usize| glyph(20140 + i as u64, "Chevron", self.muted(), SEP);
        if shown.len() < ancestors.len() {
            row.push(
                btn(108, "…")
                    .class("crumb")
                    .tooltip(format!(
                        "{}   (click to edit location)",
                        ancestors[shown.len()].display()
                    ))
                    .layout(
                        Layout::new()
                            .width(Length::Px(ELLIPSIS))
                            .height(Length::Px(30.)),
                    ),
            );
            row.push(chevron(shown.len()));
        }
        for (i, (p, n, w)) in shown.iter().enumerate().rev() {
            row.push(
                btn(100 + i as u64, n)
                    .class(if i == 0 { "current" } else { "crumb" })
                    .text_wrap(knave_ui::TextWrap::None)
                    .ellipsize(true)
                    .tooltip(p.display().to_string())
                    .layout(Layout::new().width(Length::Px(*w)).height(Length::Px(30.)))
                    .drop_target(),
            );
            if i != 0 {
                row.push(chevron(i))
            }
        }
        row.push(
            btn(44, "")
                .class("filler")
                .tooltip("Edit location   Ctrl+L")
                .layout(Layout::new().width(Length::Fill).height(Length::Px(30.))),
        );
        let mut bar = panel(3, Flow::Row, row)
            .layout(Layout {
                flow: Flow::Row,
                width: Length::Fill,
                height: Length::Px(36.),
                align: Align::Center,
                gap: GAP,
                ..Default::default()
            })
            .class("path");
        // Paint the box so it matches the edit field it turns into.
        bar.paint_surface = true;
        bar
    }
    pub fn toolbar(&self, width: f32, list: bool, sort: usize) -> Element {
        let mut bar = vec![
            self.tool(10, "Back"),
            self.tool(11, "Forward"),
            self.tool(12, "Up"),
            self.tool(13, "Refresh"),
        ];
        let tools = 8 + (self.picker.is_none() as usize) + (self.search.is_some() as usize);
        // Window width minus bar padding, the tools with their gaps, and the box's own padding.
        let avail = (width - 24. - tools as f32 * 38. - 14.).max(120.);
        bar.push(if self.editing_path {
            self.path_input(avail)
        } else {
            self.crumb_bar(avail)
        });
        bar.extend([
            self.tool(14, "Search"),
            self.tool(15, "New folder"),
            self.tool(41, "View options").tooltip(SORT[sort]),
            self.tool(40, if list { "Grid" } else { "List" }),
        ]);
        if self.picker.is_none() {
            bar.push(self.tool(42, "Actions"))
        }
        if self.search.is_some() {
            bar.push(self.tool(43, "Cancel"))
        }
        panel(2, Flow::Row, bar)
            .layout(Layout {
                flow: Flow::Row,
                width: Length::Fill,
                height: Length::Px(56.),
                gap: 4.,
                align: Align::Center,
                ..Default::default()
            })
            .class("bar")
    }
    pub fn place(&self, id: u64, label: &str, active: bool) -> Element {
        let icon = if id > 502 { "Pin" } else { label };
        self.place_icon(id, label, icon, active)
    }
    pub fn place_icon(&self, id: u64, label: &str, icon: &str, active: bool) -> Element {
        Element::sidebar_item_content(
            id,
            label,
            active,
            vec![
                glyph(30000 + 2 * id, icon, self.ink(), 17.),
                text(30001 + 2 * id, label)
                    .text_wrap(knave_ui::TextWrap::None)
                    .ellipsize(true)
                    .class("place-name")
                    .layout(Layout::new().width(Length::Fill)),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knave_ui::DisplayCommand;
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
    #[test]
    fn folder_icons_follow_the_theme_accent() {
        let app = crate::new_files(crate::home(), None).unwrap();
        let accent = app.scene.theme_color("--accent").unwrap();
        use_theme(&app.scene);
        let folder = FOLDER.with(|f| f.borrow().clone());
        assert_eq!(
            folder.bottom,
            hex(app.scene.theme_color("--accent-pressed").unwrap())
        );
        assert_eq!(folder.paper, hex(mix(accent, [255; 3], 0.8)));
        let red = Folder::from_accents(Some(knave_ui::Color::rgba(200, 0, 0, 255)), None, None);
        assert_eq!(red.bottom, "#c80000");
        assert_ne!(red, folder);
    }
    #[test]
    fn path_bar_has_the_same_background_as_its_edit_field() {
        let tmp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let mut app = crate::new_files(tmp.path().canonicalize().unwrap(), None).unwrap();
        let mut ctx = knave_app::AppContext::headless([1000.0, 670.0], 1.0);
        let mut fill = |app: &mut Files, editing: bool, id: u64| {
            app.editing_path = editing;
            app.path_fresh = editing;
            app.render(&mut ctx).unwrap();
            let size = ctx.inner_size();
            app.scene.layout(size, &mut Metrics);
            let b = app.scene.bounds(ElementId(id)).unwrap();
            app.scene
                .display_list(size, &mut Metrics)
                .commands
                .iter()
                .find_map(|c| match c {
                    DisplayCommand::Shape { bounds, paint, .. } if *bounds == b => paint.fill,
                    _ => None,
                })
        };
        let crumbs = fill(&mut app, false, 3);
        assert!(crumbs.is_some(), "the crumb box is painted");
        assert_eq!(crumbs, fill(&mut app, true, 109));
    }
    #[test]
    fn sidebar_uses_unified_native_component_defaults() {
        use knave_ui::toolkit::{Input, Key, KeyModifiers};
        let tmp = tempfile::tempdir().unwrap();
        let home_dir = tmp.path().canonicalize().unwrap();
        let mut app = crate::new_files(crate::home(), None).unwrap();
        app.prefs.pins.push(home_dir.clone());
        let mut ctx = knave_app::AppContext::headless([1000.0, 670.0], 1.0);
        app.render(&mut ctx).unwrap();
        let size = ctx.inner_size();
        app.scene.layout(size, &mut Metrics);
        let first = app.scene.bounds(ElementId(500)).unwrap();
        let second = app.scene.bounds(ElementId(501)).unwrap();
        assert_eq!(first.height, 36.0);
        assert_eq!(second.height, 36.0);
        assert_eq!(second.y - (first.y + first.height), 4.0);
        let surface = app.scene.theme_color("--surface").unwrap();
        let selected = app.scene.theme_color("--surface-selected").unwrap();
        let muted = app.scene.theme_color("--text-secondary").unwrap();
        let accent = app.scene.theme_color("--accent").unwrap();
        let rest_style = app.scene.computed_style(ElementId(501)).unwrap();
        assert_eq!(
            rest_style.style.background.and_then(|p| p.fill),
            Some(surface)
        );
        assert_eq!(rest_style.style.radius, 2.0);
        // Pinned rows are wrapped in a context menu but still match sidebar-item.
        let pinned_style = app.scene.computed_style(ElementId(503)).unwrap();
        assert_eq!(
            pinned_style.style.background.and_then(|p| p.fill),
            Some(surface)
        );
        assert_eq!(pinned_style.style.radius, 2.0);
        let active_style = app.scene.computed_style(ElementId(500)).unwrap();
        assert_eq!(
            active_style.style.background.and_then(|p| p.fill),
            Some(selected)
        );
        assert_eq!(active_style.style.radius, 7.0);
        // Keyboard focus on the active row applies the muted border with no outline.
        app.scene.set_focus(Some(ElementId(500))).unwrap();
        app.scene.event(Input::Key {
            key: Key::Tab,
            modifiers: KeyModifiers::default(),
            pressed: true,
            repeat: false,
        });
        app.scene.set_focus(Some(ElementId(500))).unwrap();
        let focused = app.scene.computed_style(ElementId(500)).unwrap();
        assert_eq!(focused.borders.top.color, muted);
        assert_eq!(focused.borders.left.color, muted);
        assert!(focused.outline.is_none_or(|o| o.width == 0.0));
        let list = app.scene.display_list(size, &mut Metrics);
        assert!(list.commands.iter().any(|cmd| matches!(
            cmd,
            DisplayCommand::Shape { bounds, paint, .. }
                if bounds.y == first.y + 1.0
                    && paint.edge_borders.is_some_and(|e| e.left.width == 3.0 && e.left.color == accent)
        )));
    }
}
