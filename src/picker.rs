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
                    if picker.directory {
                        "Choose a folder".to_owned()
                    } else if !picker.files.is_empty() {
                        format!("Save {} files here", picker.files.len())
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
}
