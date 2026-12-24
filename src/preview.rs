use super::*;
use knave_ui::UiImage;
use std::{
    io::{Cursor, Read},
    os::unix::fs::OpenOptionsExt,
};

enum Content {
    Picture(UiImage),
    Text(String),
}
pub struct Preview {
    path: PathBuf,
    result: mpsc::Receiver<Content>,
    content: Option<Content>,
}
impl Files {
    /// Opens Quick Preview for the first selected item, as the Space key and the menu do.
    pub fn start_preview(&mut self, ctx: &AppContext) {
        if let Some(path) = self.paths().into_iter().next() {
            self.preview = Some(Preview::start(path, ctx));
            self.mode = 60;
        } else {
            self.status = "Select a file to preview".into()
        }
    }
}

fn load(path: &Path) -> Result<Content, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .map_err(|e| e.to_string())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("Select a regular file to preview".into());
    }
    let mut bytes = Vec::new();
    let mut reader = file.take(8192);
    reader.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"%PDF-") {
        let out = Command::new("prlimit")
            .args([
                "--cpu=5",
                "--as=536870912",
                "--",
                "pdftoppm",
                "-singlefile",
                "-scale-to",
                "1440",
                "-png",
            ])
            .arg(path)
            .output()
            .map_err(|_| "PDF previews require prlimit and pdftoppm")?;
        if !out.status.success() {
            return Err("Unable to preview this PDF".into());
        }
        bytes = out.stdout;
    } else if image::guess_format(&bytes).is_ok() {
        reader
            .into_inner()
            .take(32 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("Image exceeds the 32 MiB preview limit".into());
        }
    } else {
        if bytes.contains(&0) {
            return Err("Preview unavailable for this file type".into());
        }
        let text = String::from_utf8_lossy(&bytes);
        return Ok(Content::Text(if text.is_empty() {
            "Empty file".into()
        } else {
            text.into_owned()
        }));
    }
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    decoder.limits(limits);
    let mut image = decoder.decode().map_err(|e| e.to_string())?;
    if image.width().max(image.height()) > 1440 {
        image = image.thumbnail(1440, 1440)
    }
    UiImage::from_rgba(image.width(), image.height(), image.into_rgba8().into_raw())
        .map(Content::Picture)
        .ok_or("Invalid image".into())
}
impl Preview {
    pub fn start(path: PathBuf, ctx: &AppContext) -> Self {
        let (tx, result) = mpsc::channel();
        let source = path.clone();
        let wake = ctx.wake_handle();
        std::thread::spawn(move || {
            let content = load(&source).unwrap_or_else(Content::Text);
            if tx.send(content).is_ok()
                && let Some(w) = wake
            {
                w.wake();
            }
        });
        Self {
            path,
            result,
            content: None,
        }
    }
    pub fn collect(&mut self) -> bool {
        if let Ok(content) = self.result.try_recv() {
            self.content = Some(content);
            true
        } else {
            false
        }
    }
    pub fn view(&self, ctx: &AppContext) -> Element {
        let [w, h] = ctx.inner_size();
        let body = match &self.content {
            Some(Content::Picture(image)) => design::image_element(7, image.clone(), 1.)
                .layout(Layout::new().width(Length::Fill).height(Length::Fill)),
            Some(Content::Text(value)) => {
                scroll(8, text(7, value).layout(Layout::new().width(Length::Fill)))
            }
            None => text(7, "Loading preview…"),
        };
        let header = panel(
            3,
            Flow::Row,
            vec![
                text(4, name(&self.path))
                    .ellipsize(true)
                    .class("heading")
                    .layout(Layout::new().width(Length::Fill)),
                btn(74, "Close   Esc").layout(Layout::new().width(Length::Px(112.))),
            ],
        )
        .class("palette-head");
        let card = Element::new(2, Widget::Panel)
            .class("palette")
            .layout(Layout {
                width: Length::Px((w - 48.).min(960.)),
                height: Length::Px(h - 48.),
                gap: 8.,
                ..Default::default()
            })
            .children(vec![header, body]);
        panel(1, Flow::Column, vec![card]).layout(Layout {
            width: Length::Fill,
            height: Length::Fill,
            align: Align::Center,
            padding: 24.,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_image_by_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture");
        image::RgbImage::new(32, 24)
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        assert!(matches!(load(&path), Ok(Content::Picture(_))));
        fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(load(&path).is_err());
    }
    #[test]
    fn text_is_bounded_and_special_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        fs::write(&path, "a".repeat(10000)).unwrap();
        assert!(matches!(load(&path),Ok(Content::Text(s)) if s.len()==8192));
        assert!(load(dir.path()).is_err());
        assert!(load(Path::new("/dev/zero")).is_err());
    }

    fn key(key: Key, pressed: bool) -> KeyEvent {
        let mut e = KeyEvent::new(key, pressed, false, KeyModifiers::default());
        e.text = (key == Key::Space && pressed).then(|| " ".to_owned());
        e
    }

    fn route(app: &mut Files, ctx: &mut AppContext, event: &KeyEvent) -> bool {
        if app.shortcut(event, ctx).unwrap() {
            return true;
        }
        if app
            .scene
            .event(Input::Key {
                key: event.key,
                pressed: event.pressed,
                repeat: event.repeat,
                modifiers: event.modifiers,
            })
            .handled
        {
            return false;
        }
        app.key_event(event, ctx).unwrap()
    }

    #[test]
    fn picker_opens_and_closes_quick_preview_with_space_and_menu() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("note.txt"), b"hello preview").unwrap();
        let picker = picker::Picker {
            title: "Open".into(),
            multiple: true,
            ..Default::default()
        };
        let mut app = new_files(dir.path().canonicalize().unwrap(), Some(picker)).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();

        // Clicking a file in the picker selects and focuses row 1000.
        app.dispatch(1000, &mut ctx).unwrap();
        app.scene.set_focus(Some(ElementId(1000))).unwrap();
        assert_eq!(app.selected, BTreeSet::from([0]));

        // Space opens Quick Preview even when the file row has focus.
        assert!(route(&mut app, &mut ctx, &key(Key::Space, true)));
        assert!(!route(&mut app, &mut ctx, &key(Key::Space, false)));
        assert!(app.preview.is_some());
        assert_eq!(app.selected, BTreeSet::from([0]));

        // Space closes Quick Preview and keeps the selection intact.
        assert!(route(&mut app, &mut ctx, &key(Key::Space, true)));
        assert!(app.preview.is_none());
        assert_eq!(app.mode, 0);
        assert_eq!(app.selected, BTreeSet::from([0]));

        // The picker item context menu exposes Quick Preview (command 39).
        assert!(matches!(
            app.scene.widget(ElementId(60000)),
            Some(Widget::ContextMenu { items, .. })
                if items.iter().any(|item| matches!(item, MenuItem::Option { id: 39, .. }))
        ));
        app.action(Action::Selected(ElementId(60000), 39), &mut ctx)
            .unwrap();
        assert!(app.preview.is_some());

        // Escape closes Quick Preview without closing the picker.
        assert!(route(&mut app, &mut ctx, &key(Key::Escape, true)));
        assert!(app.preview.is_none());
        assert_eq!(app.mode, 0);
    }

    #[test]
    fn save_picker_keeps_space_for_filename_input() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("note.txt"), b"hello").unwrap();
        let picker = picker::Picker {
            title: "Save".into(),
            save: true,
            ..Default::default()
        };
        let mut app = new_files(dir.path().canonicalize().unwrap(), Some(picker)).unwrap();
        let mut ctx = AppContext::headless([1000., 670.], 1.0);
        app.render(&mut ctx).unwrap();
        app.scene.set_focus(Some(ElementId(96))).unwrap();

        assert!(!route(&mut app, &mut ctx, &key(Key::Space, true)));
        assert!(app.preview.is_none());
    }
}
