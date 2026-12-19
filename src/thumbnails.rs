//! FreeDesktop thumbnail cache lookups.
//!
//! The freedesktop.org thumbnail specification stores rendered previews as
//! `$XDG_CACHE_HOME/thumbnails/<size>/<md5-of-uri>.png`. [`cached`] resolves
//! that file straight from the file system - no subprocess is spawned per
//! entry - and decodes the cached PNG into a [`UiImage`].
use knave_ui::UiImage;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};
use std::{
    collections::HashMap,
    env, fs,
    io::{BufReader, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::mpsc,
};
/// Cache subdirectories, ordered from the smallest rendition to the largest.
const DIRS: [&str; 4] = ["normal", "large", "x-large", "xx-large"];
/// URI escaping dialects used by the thumbnailers in the wild. The thumbnail
/// file name is the MD5 of the URI, so a dialect mismatch misses the preview.
#[derive(Clone, Copy)]
enum Style {
    /// RFC 2396 marks, as produced by GLib (`gio`, GNOME, tumbler, ...).
    Glib,
    /// RFC 3986 `pchar` plus `/`, as produced by Qt/KIO (Dolphin, ...).
    Rfc3986,
    /// Strict RFC 3986 unreserved set.
    Strict,
}

/// Marks GLib leaves unescaped: RFC 2396 `uric`.
const GLIB_MARKS: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'/');

/// Marks the RFC 3986 path set adds on top of [`GLIB_MARKS`].
const PATH_MARKS: &AsciiSet = &GLIB_MARKS
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b',')
    .remove(b';')
    .remove(b'=')
    .remove(b':')
    .remove(b'@');

/// Unreserved characters only, plus the path separator.
const STRICT_MARKS: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

/// Percent-encode raw path bytes in the requested dialect. `percent_encode`
/// only emits uppercase hex, so the lowercase spelling is derived from it.
fn escape(bytes: &[u8], style: Style, upper: bool) -> String {
    let marks = match style {
        Style::Glib => GLIB_MARKS,
        Style::Rfc3986 => PATH_MARKS,
        Style::Strict => STRICT_MARKS,
    };
    let text = percent_encode(bytes, marks).to_string();
    if upper { text } else { lowercase_hex(&text) }
}

/// Lowercase just the two digits of every `%XX` escape, leaving the path alone.
fn lowercase_hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        out.push(byte as char);
        if byte == b'%' {
            for _ in 0..2 {
                if let Some(digit) = rest.next() {
                    out.push((digit as char).to_ascii_lowercase());
                }
            }
        }
    }
    out
}

/// Make `path` absolute without resolving symlinks, the way `gio` builds URIs.
fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    }
}
/// Every URI spelling a thumbnailer may have hashed for `path`, most likely
/// first and without duplicates.
fn uri_variants(path: &Path) -> Vec<String> {
    let abs = absolute(path);
    let bytes = abs.as_os_str().as_bytes();
    let mut uris = Vec::new();
    for style in [Style::Glib, Style::Rfc3986, Style::Strict] {
        for upper in [true, false] {
            let uri = format!("file://{}", escape(bytes, style, upper));
            if !uris.contains(&uri) {
                uris.push(uri);
            }
        }
    }
    uris
}

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

/// Lowercase hexadecimal MD5 digest, as thumbnail file names are named.
fn md5_hex(data: &[u8]) -> String {
    let mut message = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_le_bytes());
    let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in message.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().expect("four bytes"));
        }
        let (mut a, mut b, mut c, mut d) = (state[0], state[1], state[2], state[3]);
        for i in 0..64 {
            let (mixed, index) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let carried = d;
            d = c;
            c = b;
            let sum = mixed
                .wrapping_add(a)
                .wrapping_add(MD5_K[i])
                .wrapping_add(m[index]);
            b = b.wrapping_add(sum.rotate_left(MD5_S[i]));
            a = carried;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }
    let mut out = String::with_capacity(32);
    for word in state {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}
/// Thumbnail cache roots (`$XDG_CACHE_HOME` first, then `~/.cache`).
fn cache_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        roots.push(xdg);
    }
    if let Some(home) = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        let fallback = home.join(".cache");
        if !roots.contains(&fallback) {
            roots.push(fallback);
        }
    }
    roots
}

/// Newest rendition of `uris` that exists on disk, together with the URI it
/// was named after.
fn find(roots: &[PathBuf], uris: &[String]) -> Option<(PathBuf, String)> {
    let hashes: Vec<String> = uris.iter().map(|uri| md5_hex(uri.as_bytes())).collect();
    for (index, uri) in uris.iter().enumerate() {
        for size in DIRS {
            for root in roots {
                let file = root
                    .join("thumbnails")
                    .join(size)
                    .join(format!("{}.png", hashes[index]));
                if fs::metadata(&file).is_ok_and(|meta| meta.is_file()) {
                    return Some((file, uri.clone()));
                }
            }
        }
    }
    None
}

/// The preview cached for `named`, checked against the file at `path`. A trashed file
/// keeps the preview made when it still lived at its original location.
fn cached(path: &Path, named: &Path) -> Option<UiImage> {
    let source = path.symlink_metadata().ok()?;
    if !source.is_file() {
        return None;
    }
    let (file, uri) = find(&cache_roots(), &uri_variants(named))?;
    let meta = file.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::File::open(file).ok()?.take(8 * 1024 * 1024);
    let mut decoder = png::Decoder::new(BufReader::new(std::io::Cursor::new({
        let mut b = Vec::new();
        let mut f = bytes;
        f.read_to_end(&mut b).ok()?;
        b
    })));
    decoder.set_limits(png::Limits {
        bytes: 16 * 1024 * 1024,
    });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    if reader.info().width > 1024 || reader.info().height > 1024 {
        return None;
    }
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    let modified = source
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let mut valid_time = false;
    for pair in &reader.info().uncompressed_latin1_text {
        match pair.keyword.as_str() {
            "Thumb::URI" if pair.text != uri => return None,
            "Thumb::MTime" => valid_time = pair.text.parse::<u64>().ok() == Some(modified),
            _ => {}
        }
    }
    if !valid_time && meta.modified().ok()? < source.modified().ok()? {
        return None;
    }
    let stride = info.color_type.samples();
    let step = info.width.max(info.height).div_ceil(128).max(1);
    let mut rgba = vec![];
    for y in (0..info.height).step_by(step as usize) {
        for x in (0..info.width).step_by(step as usize) {
            let i = (y * info.width + x) as usize * stride;
            let pixel = match &data[i..i + stride] {
                [r, g, b, a] => [*r, *g, *b, *a],
                [r, g, b] => [*r, *g, *b, 255],
                [g, a] => [*g, *g, *g, *a],
                [g] => [*g, *g, *g, 255],
                _ => return None,
            };
            rgba.extend(pixel);
        }
    }
    UiImage::from_rgba(info.width.div_ceil(step), info.height.div_ceil(step), rgba)
}

#[derive(Default)]
pub struct Previews {
    key: Vec<u64>,
    images: HashMap<u64, UiImage>,
    rx: Option<mpsc::Receiver<(u64, UiImage)>>,
}
impl Previews {
    /// Look up previews for `entries`, each under the path `original` gives for it, if any.
    pub fn load(
        &mut self,
        entries: &[super::Entry],
        original: impl Fn(&super::Entry) -> Option<PathBuf>,
        wake: Option<knave_app::WakeHandle>,
    ) {
        if self.key.len() == entries.len() && self.key.iter().zip(entries).all(|(k, e)| *k == e.id)
        {
            return;
        }
        self.key = entries.iter().map(|e| e.id).collect();
        // Keep thumbnails still on the page; only look up the ones that are new.
        if let Some(rx) = &self.rx {
            self.images.extend(rx.try_iter());
        }
        let keep: std::collections::HashSet<u64> = self.key.iter().copied().collect();
        self.images.retain(|id, _| keep.contains(id));
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let files: Vec<_> = entries
            .iter()
            .filter(|e| !e.folder && !self.images.contains_key(&e.id))
            .map(|e| {
                (
                    e.id,
                    e.path.clone(),
                    original(e).unwrap_or_else(|| e.path.clone()),
                )
            })
            .collect();
        if files.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            let mut changed = false;
            for (id, path, named) in files {
                if let Some(image) = cached(&path, &named) {
                    if tx.send((id, image)).is_err() {
                        return;
                    }
                    changed = true
                }
            }
            if changed && let Some(w) = wake {
                w.wake();
            }
        });
    }
    pub fn collect(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let n = self.images.len();
        self.images.extend(rx.try_iter());
        self.images.len() != n
    }
    pub fn get(&self, id: u64) -> Option<UiImage> {
        self.images.get(&id).cloned()
    }
}
#[test]
fn uri_hash() {
    assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(uri_variants(Path::new("/tmp/a b"))[0], "file:///tmp/a%20b")
}
