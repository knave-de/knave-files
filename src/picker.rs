use super::*;

/// The picker shares navigation and selection with Files, but it never opens
/// the chosen file or writes the caller's output on the caller's behalf.
pub type Picker = crate::chooser::Request;
impl Files {
    pub fn picker_bar(&self, picker: &Picker) -> AppResult<Element> {
        let mut controls = vec![];
        if picker.save && picker.files.is_empty() {
            controls.push(
                Element::new(
                    96,
                    Widget::TextInput(TextEdit::new(self.save_name.clone())?),
                )
                .layout(Layout::new().width(Length::Fill)),
            )
        } else {
            controls.push(
                text(
                    97,
                    if !picker.files.is_empty() {
                        format!("Save {} files here", picker.files.len())
                    } else if picker.directory && picker.multiple {
                        "Choose folders".to_owned()
                    } else if picker.directory {
                        "Choose a folder".to_owned()
                    } else if picker.multiple {
                        "Select files".to_owned()
                    } else {
                        "Select a file".to_owned()
                    },
                )
                .layout(Layout::new().width(Length::Fill)),
            );
        }
        if let Some(index) = picker.current {
            controls.push(
                Element::new(
                    99,
                    Widget::Dropdown {
                        label: "File type".into(),
                        items: picker
                            .filters
                            .iter()
                            .enumerate()
                            .map(|(i, (label, _))| MenuItem::option(i as u64 + 1, label.clone()))
                            .collect(),
                        selected: Some(index as u64 + 1),
                    },
                )
                .layout(Layout::new().width(Length::Px(184.)))
                .ellipsize(true),
            )
        }
        let accept =
            picker
                .accept_label
                .as_deref()
                .unwrap_or(if picker.save { "Save" } else { "Select" });
        controls.extend([
            btn(94, "Cancel")
                .class("crumb")
                .layout(Layout::new().width(Length::Px(88.))),
            btn(95, accept)
                .ellipsize(true)
                .tooltip(accept)
                .class("accept")
                .layout(Layout::new().width(Length::Px(
                    (accept.chars().count() as f32 * 9. + 28.).clamp(96., 168.),
                ))),
        ]);
        Ok(panel(93, Flow::Row, controls).class("picker"))
    }
    pub fn accept(&mut self, ctx: &mut AppContext, replace: bool) -> AppResult {
        let request = self.picker.as_ref().ok_or("No chooser request")?;
        let mut paths = self.paths();
        if request.save {
            if request.files.is_empty() {
                let path = ops::child(&self.dir, &self.save_name)?;
                if path.is_dir() {
                    return Err("Choose a filename".into());
                }
                if path.symlink_metadata().is_ok() && !replace {
                    self.mode = 53;
                    return Ok(());
                }
                paths = vec![path]
            } else {
                paths = vec![self.dir.clone()];
            }
        } else {
            if request.directory && paths.is_empty() {
                paths.push(self.dir.clone())
            }
            if paths.is_empty() || (!request.multiple && paths.len() != 1) {
                return Err("Select a valid number of items".into());
            }
            if !request.directory && paths.len() == 1 && paths[0].is_dir() {
                return self.open(paths.remove(0), true);
            }
            if paths.iter().any(|p| {
                if request.directory {
                    !p.is_dir()
                } else {
                    !p.is_file()
                }
            }) {
                return Err("Invalid selection".into());
            }
        }
        println!(
            "{}",
            serde_json::to_string(&chooser::Selection {
                paths,
                choices: request
                    .choices
                    .iter()
                    .map(|choice| choice.value.clone())
                    .collect(),
                filter: request.current
            })?
        );
        ctx.close();
        Ok(())
    }
}

// Match names without opening arbitrary files or spawning a MIME process for
// each directory entry. Desktop MIME packages supply their patterns in globs2.
pub struct Matcher(Vec<(std::ffi::CString, i32)>);
impl Matcher {
    pub fn new(picker: Option<&Picker>) -> Option<Self> {
        let picker = picker?;
        let (_, rules) = picker.filters.get(picker.current?)?;
        let mut patterns = Vec::new();
        if rules
            .iter()
            .any(|(kind, pattern)| *kind == 1 && pattern == "*/*")
        {
            return None;
        }
        for (kind, pattern) in rules {
            if *kind == 0
                && let Ok(p) = std::ffi::CString::new(pattern.as_str())
            {
                patterns.push((p, 0))
            }
        }
        if rules.iter().any(|r| r.0 == 1) {
            static GLOBS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
            let databases = GLOBS.get_or_init(|| {
                let local = env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home().join(".local/share"));
                let dirs = env::var_os("XDG_DATA_DIRS")
                    .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
                std::iter::once(local)
                    .chain(env::split_paths(&dirs))
                    .filter_map(|p| fs::read_to_string(p.join("mime/globs2")).ok())
                    .collect()
            });
            for row in databases.iter().flat_map(|db| db.lines()) {
                let mut fields = row.split(':');
                let (Some(_), Some(mime), Some(pattern)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                if rules.iter().any(|(kind, want)| {
                    *kind == 1
                        && (want == mime
                            || want == "*/*"
                            || want
                                .strip_suffix('*')
                                .is_some_and(|prefix| mime.starts_with(prefix)))
                }) && let Ok(p) = std::ffi::CString::new(pattern)
                {
                    patterns.push((
                        p,
                        if fields.next() == Some("cs") {
                            0
                        } else {
                            libc::FNM_CASEFOLD
                        },
                    ));
                }
            }
        }
        Some(Self(patterns))
    }
    pub fn accepts(&self, entry: &Entry) -> bool {
        use std::os::unix::ffi::OsStrExt;
        if entry.folder {
            return true;
        }
        let Some(name) = entry.path.file_name() else {
            return false;
        };
        let Ok(name) = std::ffi::CString::new(name.as_bytes()) else {
            return false;
        };
        self.0.iter().any(|(pattern, flags)| {
            // SAFETY: both owned C strings outlive the call. fnmatch retains neither.
            unsafe { libc::fnmatch(pattern.as_ptr(), name.as_ptr(), *flags) == 0 }
        })
    }
}

pub fn choice_bar(picker: &Picker) -> Element {
    let rows = picker
        .choices
        .iter()
        .enumerate()
        .map(|(i, choice)| {
            let id = 8000000000 + i as u64;
            let label = choice.label.clone();
            if choice.options.is_empty() {
                Element::new(
                    id,
                    Widget::Checkbox {
                        label,
                        checked: choice.value == "true",
                    },
                )
                .ellipsize(true)
                .layout(Layout::new().width(Length::Fill).height(Length::Px(36.)))
            } else {
                let selected = choice
                    .options
                    .iter()
                    .position(|o| o.0 == choice.value)
                    .map(|n| n as u64 + 1);
                let items = choice
                    .options
                    .iter()
                    .enumerate()
                    .map(|(n, (_, title))| MenuItem::option(n as u64 + 1, title.clone()))
                    .collect();
                panel(
                    id + 100,
                    Flow::Row,
                    vec![
                        text(id + 200, label)
                            .ellipsize(true)
                            .text_wrap(knave_ui::TextWrap::None)
                            .layout(Layout::new().width(Length::Fill)),
                        Element::new(
                            id,
                            Widget::Dropdown {
                                label: String::new(),
                                items,
                                selected,
                            },
                        )
                        .ellipsize(true)
                        .layout(Layout::new().width(Length::Px(210.))),
                    ],
                )
                .layout(Layout {
                    flow: Flow::Row,
                    width: Length::Fill,
                    height: Length::Px(36.),
                    align: Align::Center,
                    ..Default::default()
                })
            }
        })
        .collect();
    scroll(
        8000000500,
        panel(8000000501, Flow::Column, rows).class("choice-list"),
    )
    .layout(
        Layout::new()
            .width(Length::Fill)
            .height(Length::Px(12. + 40. * picker.choices.len().min(3) as f32)),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filename_rules_are_alternatives_and_keep_folders_visible() {
        let dir = tempfile::tempdir().unwrap();
        let picker = Picker {
            filters: vec![(
                "Sources".into(),
                vec![(0, "*.[ch]".into()), (0, "*.rs".into())],
            )],
            current: Some(0),
            ..Default::default()
        };
        let matcher = Matcher::new(Some(&picker)).unwrap();
        assert!(matcher.accepts(&Entry::new(dir.path().into())));
        for name in ["main.c", "test.h", "file with spaces.rs"] {
            assert!(matcher.accepts(&Entry::new(dir.path().join(name))));
        }
        assert!(!matcher.accepts(&Entry::new(dir.path().join("main.cpp"))));
    }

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

    fn setup(picker: Picker) -> (tempfile::TempDir, Files, AppContext<'static>) {
        let dir = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        fs::create_dir(dir.path().join("d1")).unwrap();
        fs::create_dir(dir.path().join("d2")).unwrap();
        fs::write(dir.path().join("a.txt"), b"a").unwrap();
        fs::write(dir.path().join("b.txt"), b"b").unwrap();
        fs::write(dir.path().join("c.txt"), b"c").unwrap();
        let mut app = new_files(dir.path().canonicalize().unwrap(), Some(picker)).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
        // Sorted folders first: [d1, d2, a.txt, b.txt, c.txt]
        assert_eq!(app.items.len(), 5);
        (dir, app, ctx)
    }

    fn click_item(app: &mut Files, ctx: &mut AppContext<'_>, i: usize, control: bool, shift: bool) {
        let mods = KeyModifiers {
            control,
            shift,
            ..Default::default()
        };
        app.modifiers_changed(mods);
        // Mirror knave-ui focusing the clicked Selectable before emitting Activated.
        let _ = app.scene.set_focus(Some(ElementId(1000 + i as u64)));
        app.action(Action::Activated(ElementId(1000 + i as u64)), ctx)
            .unwrap();
        app.scene.layout(ctx.inner_size(), &mut Metrics);
    }

    fn press_key(app: &mut Files, ctx: &mut AppContext<'_>, key: Key, shift: bool) {
        let mods = KeyModifiers {
            shift,
            ..Default::default()
        };
        let scene = app
            .scene
            .event(Input::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers: mods,
            })
            .handled;
        assert!(
            !scene,
            "scene must not swallow {key:?} after clicking an item"
        );
        app.key_event(&knave_app::KeyEvent::new(key, true, false, mods), ctx)
            .unwrap();
    }

    #[test]
    fn single_file_double_click_and_enter_accept_while_folder_navigates() {
        let (dir, mut app, mut ctx) = setup(Picker::default());
        click_item(&mut app, &mut ctx, 2, false, false);
        assert_eq!(app.selected, BTreeSet::from([2]));
        assert_eq!(app.scene.focus(), None);
        // Second click (double-click) accepts the file.
        click_item(&mut app, &mut ctx, 2, false, false);
        assert!(ctx.is_close_requested());
        drop(dir);

        // Enter after clicking a file also accepts it.
        let (_dir, mut app, mut ctx) = setup(Picker::default());
        click_item(&mut app, &mut ctx, 3, false, false);
        press_key(&mut app, &mut ctx, Key::Enter, false);
        assert!(ctx.is_close_requested());

        // Single-file picker refuses multi-selection.
        let (_dir, mut app, mut ctx) = setup(Picker::default());
        click_item(&mut app, &mut ctx, 2, false, false);
        click_item(&mut app, &mut ctx, 3, true, false);
        assert_eq!(app.selected, BTreeSet::from([3]));
        click_item(&mut app, &mut ctx, 4, false, true);
        assert_eq!(app.selected, BTreeSet::from([4]));
        press_key(&mut app, &mut ctx, Key::Left, true);
        assert_eq!(app.selected, BTreeSet::from([3]));
        app.command(33, &mut ctx).unwrap();
        assert_eq!(app.selected, BTreeSet::from([3]));

        // Clicking a folder twice navigates into it instead of closing.
        let (dir, mut app, mut ctx) = setup(Picker::default());
        click_item(&mut app, &mut ctx, 0, false, false);
        click_item(&mut app, &mut ctx, 0, false, false);
        assert!(!ctx.is_close_requested());
        assert_eq!(app.dir, dir.path().canonicalize().unwrap().join("d1"));
    }

    #[test]
    fn multi_file_supports_double_click_enter_ctrl_shift_and_ctrl_a() {
        let picker = Picker {
            multiple: true,
            ..Default::default()
        };
        // Double-clicking a file in multi-file mode accepts it instead of unselecting.
        let (_dir, mut app, mut ctx) = setup(picker.clone());
        click_item(&mut app, &mut ctx, 2, false, false);
        click_item(&mut app, &mut ctx, 2, false, false);
        assert!(ctx.is_close_requested());

        // Ctrl+click selects multiple files and ignores folders; Enter accepts all of them.
        let (_dir, mut app, mut ctx) = setup(picker.clone());
        click_item(&mut app, &mut ctx, 0, false, false); // folder selected first
        click_item(&mut app, &mut ctx, 2, true, false); // drops folder, selects a.txt
        assert_eq!(app.selected, BTreeSet::from([2]));
        click_item(&mut app, &mut ctx, 4, true, false); // adds c.txt
        click_item(&mut app, &mut ctx, 1, true, false); // folder ignored
        assert_eq!(app.selected, BTreeSet::from([2, 4]));
        press_key(&mut app, &mut ctx, Key::Enter, false);
        assert!(ctx.is_close_requested());

        // Shift+click across folders and files selects only files.
        let (_dir, mut app, mut ctx) = setup(picker.clone());
        click_item(&mut app, &mut ctx, 0, false, false);
        click_item(&mut app, &mut ctx, 3, false, true);
        assert_eq!(app.selected, BTreeSet::from([2, 3]));

        // Ctrl+A selects only files.
        let (_dir, mut app, mut ctx) = setup(picker);
        app.command(33, &mut ctx).unwrap();
        assert_eq!(app.selected, BTreeSet::from([2, 3, 4]));
        app.accept(&mut ctx, false).unwrap();
        assert!(ctx.is_close_requested());
    }

    #[test]
    fn multi_folder_selection_and_navigation() {
        let picker = Picker {
            directory: true,
            multiple: true,
            ..Default::default()
        };
        let (dir, mut app, mut ctx) = setup(picker.clone());
        assert!(matches!(
            app.scene.widget(ElementId(97)),
            Some(Widget::Text(t)) if t == "Choose folders"
        ));
        // Double-clicking a single folder navigates into it rather than selecting.
        click_item(&mut app, &mut ctx, 0, false, false);
        click_item(&mut app, &mut ctx, 0, false, false);
        assert!(!ctx.is_close_requested());
        assert_eq!(app.dir, dir.path().canonicalize().unwrap().join("d1"));
        drop(dir);

        // Ctrl+click selects multiple folders (ignoring files) and Enter/Select accepts them.
        let (_dir, mut app, mut ctx) = setup(picker.clone());
        click_item(&mut app, &mut ctx, 0, false, false);
        click_item(&mut app, &mut ctx, 1, true, false);
        click_item(&mut app, &mut ctx, 2, true, false); // file ignored
        assert_eq!(app.selected, BTreeSet::from([0, 1]));
        press_key(&mut app, &mut ctx, Key::Enter, false);
        assert!(ctx.is_close_requested());

        // Shift+click across folders and files selects only folders.
        let (_dir, mut app, mut ctx) = setup(picker.clone());
        click_item(&mut app, &mut ctx, 0, false, false);
        click_item(&mut app, &mut ctx, 4, false, true);
        assert_eq!(app.selected, BTreeSet::from([0, 1]));

        // Ctrl+A selects only folders.
        let (_dir, mut app, mut ctx) = setup(picker);
        app.command(33, &mut ctx).unwrap();
        assert_eq!(app.selected, BTreeSet::from([0, 1]));
        app.accept(&mut ctx, false).unwrap();
        assert!(ctx.is_close_requested());
    }

    #[test]
    fn marquee_in_picker_respects_multiple_and_kind() {
        let drag_all = |app: &mut Files, ctx: &mut AppContext<'_>| {
            let first = app.scene.bounds(ElementId(1000)).unwrap();
            let last = app.scene.bounds(ElementId(1004)).unwrap();
            app.marquee_pointer(&Input::PointerDown([first.x - 2., first.y - 2.]), ctx)
                .unwrap();
            app.marquee_pointer(&Input::PointerMove([last.x + 10., last.y + 10.]), ctx)
                .unwrap();
            app.marquee_pointer(&Input::PointerUp([last.x + 10., last.y + 10.]), ctx)
                .unwrap();
        };
        let (_dir, mut app, mut ctx) = setup(Picker {
            multiple: true,
            ..Default::default()
        });
        drag_all(&mut app, &mut ctx);
        assert_eq!(app.selected, BTreeSet::from([2, 3, 4]));

        let (_dir, mut app, mut ctx) = setup(Picker {
            directory: true,
            multiple: true,
            ..Default::default()
        });
        drag_all(&mut app, &mut ctx);
        assert_eq!(app.selected, BTreeSet::from([0, 1]));

        let (_dir, mut app, mut ctx) = setup(Picker::default());
        drag_all(&mut app, &mut ctx);
        assert!(app.selected.is_empty());
    }

    #[test]
    fn save_picker_double_click_prompts_replace_and_save_files_ignores_file_enter() {
        let (_dir, mut app, mut ctx) = setup(Picker {
            save: true,
            name: Some("initial.txt".into()),
            ..Default::default()
        });
        click_item(&mut app, &mut ctx, 2, false, false);
        assert_eq!(app.save_name, "a.txt");
        click_item(&mut app, &mut ctx, 2, false, false);
        assert_eq!(app.mode, 53);
        assert!(!ctx.is_close_requested());

        let (_dir, mut app, mut ctx) = setup(Picker {
            save: true,
            directory: true,
            files: vec!["x".into(), "y".into()],
            ..Default::default()
        });
        assert!(matches!(
            app.scene.widget(ElementId(97)),
            Some(Widget::Text(t)) if t == "Save 2 files here"
        ));
        click_item(&mut app, &mut ctx, 2, false, false);
        click_item(&mut app, &mut ctx, 2, false, false);
        press_key(&mut app, &mut ctx, Key::Enter, false);
        assert!(!ctx.is_close_requested());
        assert!(app.status.is_empty());
    }
}
