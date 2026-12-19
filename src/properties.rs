use super::*;
use std::{io, os::unix::fs::MetadataExt, time::SystemTime};

/// Properties popup for the selected items, shown like Quick Preview.
pub struct Properties {
    title: String,
    rows: Vec<(&'static str, String)>,
    /// Size (and, for one folder, item count) still being computed in the background.
    pending: Option<Pending>,
}

struct Pending {
    row: usize,
    /// Whether the row reads "N items · size" (one folder) or just "size".
    folder: bool,
    rx: mpsc::Receiver<(usize, u64)>,
}

impl Properties {
    pub fn start(paths: Vec<PathBuf>, ctx: &AppContext) -> io::Result<Self> {
        let mut rows = Vec::new();
        let mut sized = None;
        let title;
        if let [path] = paths.as_slice() {
            let m = path.symlink_metadata()?;
            title = name(path);
            rows.push(("Name", name(path)));
            rows.push(("Kind", kind(path, &m)));
            if m.is_symlink() {
                rows.push((
                    "Target",
                    fs::read_link(path).map_or("Unknown".into(), |t| t.display().to_string()),
                ));
            }
            rows.push(("Location", parent(path)));
            if m.is_dir() {
                sized = Some((rows.len(), true));
                rows.push(("Size", "Calculating…".into()));
            } else {
                rows.push(("Size", size(m.len())));
            }
            rows.push(("Modified", time(m.modified())));
            rows.push(("Accessed", time(m.accessed())));
            rows.push(("Created", time(m.created())));
            rows.push((
                "Permissions",
                format!(
                    "{}  ({:04o})",
                    permission_string(m.mode()),
                    m.mode() & 0o7777
                ),
            ));
            rows.push(("Owner", user_name(m.uid())));
            rows.push(("Group", group_name(m.gid())));
        } else {
            let (mut folders, mut files) = (0, 0);
            for path in &paths {
                if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                    folders += 1
                } else {
                    files += 1
                }
            }
            title = format!("{} items", paths.len());
            rows.push((
                "Items",
                format!(
                    "{} selected · {} · {}",
                    paths.len(),
                    plural(folders, "folder"),
                    plural(files, "file")
                ),
            ));
            let mut parents = paths.iter().filter_map(|p| p.parent());
            let first = parents.next();
            rows.push((
                "Location",
                match first {
                    Some(first) if parents.all(|p| p == first) => first.display().to_string(),
                    _ => "Various folders".into(),
                },
            ));
            sized = Some((rows.len(), false));
            rows.push(("Size", "Calculating…".into()));
        }
        let pending = sized.map(|(row, folder)| {
            let (tx, rx) = mpsc::channel();
            let wake = ctx.wake_handle();
            let count = folder;
            std::thread::spawn(move || {
                let items = match paths.as_slice() {
                    [path] if count => fs::read_dir(path).map_or(0, |d| d.count()),
                    _ => 0,
                };
                let bytes = total_size(&paths);
                if tx.send((items, bytes)).is_ok()
                    && let Some(w) = wake
                {
                    w.wake();
                }
            });
            Pending { row, folder, rx }
        });
        Ok(Self {
            title,
            rows,
            pending,
        })
    }

    /// Describe a trashed item by where it came from rather than where the Trash keeps it.
    pub fn trashed(&mut self, original: &Path, deleted: u64) {
        self.title = name(original);
        for (label, value) in &mut self.rows {
            match *label {
                "Name" => *value = name(original),
                "Location" => *value = parent(original),
                _ => {}
            }
        }
        let at = self
            .rows
            .iter()
            .position(|(label, _)| *label == "Location")
            .map_or(self.rows.len(), |i| i + 1);
        self.rows
            .insert(at, ("Deleted", crate::trash::date(deleted)));
        if let Some(pending) = self.pending.as_mut().filter(|p| p.row >= at) {
            pending.row += 1
        }
    }

    /// Takes the background size once it arrives; returns true when the view needs a redraw.
    pub fn collect(&mut self) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        let Ok((items, bytes)) = pending.rx.try_recv() else {
            return false;
        };
        self.rows[pending.row].1 = if pending.folder {
            format!("{} · {}", plural(items, "item"), size(bytes))
        } else {
            size(bytes)
        };
        self.pending = None;
        true
    }

    pub fn view(&self, ctx: &AppContext) -> Element {
        let [w, _] = ctx.inner_size();
        let header = panel(
            3,
            Flow::Row,
            vec![
                text(4, self.title.clone())
                    .ellipsize(true)
                    .class("heading")
                    .layout(Layout::new().width(Length::Fill)),
                btn(74, "Close   Esc").layout(Layout::new().width(Length::Px(112.))),
            ],
        )
        .class("palette-head");
        let mut children = vec![header];
        for (i, (label, value)) in self.rows.iter().enumerate() {
            let i = i as u64;
            children.push(
                panel(
                    5_000_000 + i,
                    Flow::Row,
                    vec![
                        text(6_000_000 + i, *label)
                            .class("property-label")
                            .layout(Layout::new().width(Length::Px(112.))),
                        text(7_000_000 + i, value.clone())
                            .layout(Layout::new().width(Length::Fill)),
                    ],
                )
                .layout(Layout {
                    width: Length::Fill,
                    flow: Flow::Row,
                    gap: 12.,
                    ..Default::default()
                }),
            );
        }
        let card = Element::new(2, Widget::Panel)
            .class("palette")
            .layout(Layout {
                width: Length::Px((w - 48.).min(520.)),
                height: Length::Auto,
                gap: 8.,
                ..Default::default()
            })
            .children(children);
        panel(1, Flow::Column, vec![card]).layout(Layout {
            width: Length::Fill,
            height: Length::Fill,
            align: Align::Center,
            justify: Justify::Center,
            padding: 24.,
            ..Default::default()
        })
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

fn parent(path: &Path) -> String {
    path.parent().unwrap_or(path).display().to_string()
}

fn time(t: io::Result<SystemTime>) -> String {
    t.map(|t| {
        chrono::DateTime::<chrono::Local>::from(t)
            .format("%b %e, %Y  %H:%M")
            .to_string()
    })
    .unwrap_or_else(|_| "Unknown".into())
}

fn kind(path: &Path, m: &fs::Metadata) -> String {
    if m.is_symlink() {
        return "Symbolic link".into();
    }
    if m.is_dir() {
        return "Folder".into();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let known = match ext.as_deref() {
        Some("png") => "PNG image",
        Some("jpg" | "jpeg") => "JPEG image",
        Some("gif") => "GIF image",
        Some("webp") => "WebP image",
        Some("svg") => "SVG image",
        Some("pdf") => "PDF document",
        Some("txt") => "Plain text",
        Some("md") => "Markdown document",
        Some("html" | "htm") => "HTML document",
        Some("json") => "JSON document",
        Some("toml") => "TOML document",
        Some("yaml" | "yml") => "YAML document",
        Some("rs") => "Rust source",
        Some("py") => "Python script",
        Some("js") => "JavaScript",
        Some("ts") => "TypeScript",
        Some("sh") => "Shell script",
        Some("zip") => "ZIP archive",
        Some("tar") => "Tar archive",
        Some("gz") => "Gzip archive",
        Some("xz") => "XZ archive",
        Some("zst") => "Zstandard archive",
        Some("mp3") => "MP3 audio",
        Some("flac") => "FLAC audio",
        Some("ogg") => "Ogg audio",
        Some("wav") => "WAV audio",
        Some("mp4") => "MP4 video",
        Some("mkv") => "Matroska video",
        Some("webm") => "WebM video",
        _ => "",
    };
    if !known.is_empty() {
        known.into()
    } else if let Some(ext) = ext {
        format!("{} file", ext.to_uppercase())
    } else {
        "File".into()
    }
}

/// `ls`-style permission string, including the file type character.
fn permission_string(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    let triad = |read: u32, write: u32, exec: u32, special: u32, lower: char, upper: char| {
        [
            if mode & read != 0 { 'r' } else { '-' },
            if mode & write != 0 { 'w' } else { '-' },
            match (mode & exec != 0, mode & special != 0) {
                (true, true) => lower,
                (false, true) => upper,
                (true, false) => 'x',
                (false, false) => '-',
            },
        ]
    };
    for chars in [
        triad(0o400, 0o200, 0o100, 0o4000, 's', 'S'),
        triad(0o040, 0o020, 0o010, 0o2000, 's', 'S'),
        triad(0o004, 0o002, 0o001, 0o1000, 't', 'T'),
    ] {
        s.extend(chars);
    }
    s
}

fn name_for_id(database: &str, id: u32) -> Option<String> {
    // passwd and group both keep the name first and the numeric id third.
    database.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse::<u32>().ok()? == id).then(|| name.to_owned())
    })
}

fn user_name(uid: u32) -> String {
    fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|db| name_for_id(&db, uid))
        .unwrap_or_else(|| uid.to_string())
}

fn group_name(gid: u32) -> String {
    fs::read_to_string("/etc/group")
        .ok()
        .and_then(|db| name_for_id(&db, gid))
        .unwrap_or_else(|| gid.to_string())
}

/// Sum of file sizes under `paths`, without following symlinks.
fn total_size(paths: &[PathBuf]) -> u64 {
    let mut total = 0;
    let mut stack = paths.to_vec();
    while let Some(path) = stack.pop() {
        let Ok(m) = path.symlink_metadata() else {
            continue;
        };
        if m.is_dir() {
            if let Ok(entries) = fs::read_dir(&path) {
                stack.extend(entries.flatten().map(|e| e.path()));
            }
        } else {
            total += m.len();
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permission_string_matches_ls_layout() {
        assert_eq!(permission_string(0o100644), "-rw-r--r--");
        assert_eq!(permission_string(0o040755), "drwxr-xr-x");
        assert_eq!(permission_string(0o104755), "-rwsr-xr-x");
        assert_eq!(permission_string(0o041777), "drwxrwxrwt");
        assert_eq!(permission_string(0o100000), "----------");
        assert_eq!(permission_string(0o120777), "lrwxrwxrwx");
    }
    #[test]
    fn finds_names_by_numeric_id() {
        let passwd =
            "root:x:0:0:root:/root:/bin/bash\nabhiyan:x:1000:1000::/home/abhiyan:/bin/zsh\n";
        assert_eq!(name_for_id(passwd, 1000).as_deref(), Some("abhiyan"));
        assert_eq!(name_for_id(passwd, 42), None);
    }
}
