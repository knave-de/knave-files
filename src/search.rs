use super::{Entry, name};
use std::{
    ffi::OsString,
    io,
    os::unix::ffi::OsStringExt,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
pub fn find(
    dir: &Path,
    query: &str,
    contents: bool,
    hidden: bool,
    cancel: &AtomicBool,
) -> io::Result<Vec<Entry>> {
    let mut hits = vec![];
    if contents {
        let mut cmd = Command::new("rg");
        cmd.current_dir(dir)
            .args(["--null", "--no-ignore", "-l", "-F"]);
        if hidden {
            cmd.arg("--hidden");
        }
        let result = cmd.args(["--", query, "."]).output()?;
        if !result.status.success() && result.status.code() != Some(1) {
            return Err(io::Error::other(
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ));
        }
        for bytes in result.stdout.split(|b| *b == 0).filter(|b| !b.is_empty()) {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            hits.push(Entry::new(dir.join(OsString::from_vec(bytes.to_vec()))))
        }
    } else {
        let q = query.to_lowercase();
        let mut stack = vec![dir.to_owned()];
        while let Some(folder) = stack.pop() {
            let entries = match folder.read_dir() {
                Ok(e) => e,
                Err(e) if folder == dir => return Err(e),
                Err(_) => continue,
            };
            for item in entries.flatten() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::other("Cancelled"));
                }
                let path = item.path();
                let label = name(&path);
                if !hidden && label.starts_with('.') {
                    continue;
                }
                if item.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(path.clone())
                }
                if label.to_lowercase().contains(&q) {
                    hits.push(Entry::new(path))
                }
            }
        }
    }
    hits.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(hits)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_empty_directory_and_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("parent/MATCH")).unwrap();
        std::fs::create_dir(tmp.path().join(".match")).unwrap();
        let c = AtomicBool::new(false);
        assert_eq!(
            find(tmp.path(), "match", false, false, &c).unwrap().len(),
            1
        );
        assert_eq!(find(tmp.path(), "match", false, true, &c).unwrap().len(), 2);
    }
}
