//! Resolve all choices before mutating the filesystem. A merge expands in place,
//! so the worker journals the accepted descendants together as one batch.
use crate::ops::Op;
use std::{fs, io, os::unix::fs::MetadataExt, path::PathBuf};
#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    Merge,
    Replace,
    Other,
}
#[derive(Debug)]
pub struct Conflict {
    pub index: usize,
    pub path: PathBuf,
    pub kind: Kind,
    identity: (u64, u64, i64, i64),
}
impl Conflict {
    pub fn next(batch: &[Op]) -> io::Result<Option<Self>> {
        for (index, op) in batch.iter().enumerate() {
            let (a, b) = match op {
                Op::Move(a, b) | Op::Copy(a, b) | Op::Link(a, b) => (a, b),
                _ => continue,
            };
            let target = match b.symlink_metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let source = a.symlink_metadata()?;
            let same = source.dev() == target.dev() && source.ino() == target.ino();
            if same && matches!(op, Op::Move(..)) {
                return Err(io::Error::other("Source and destination are the same"));
            }
            let kind = if same || matches!(op, Op::Link(..)) {
                Kind::Other
            } else if source.is_dir() && target.is_dir() {
                if b.canonicalize()?.starts_with(a.canonicalize()?) {
                    return Err(io::Error::other("Cannot merge a folder into itself"));
                }
                Kind::Merge
            } else if source.is_file() && target.is_file() {
                Kind::Replace
            } else {
                Kind::Other
            };
            return Ok(Some(Self {
                index,
                path: b.clone(),
                kind,
                identity: (
                    target.dev(),
                    target.ino(),
                    target.ctime(),
                    target.ctime_nsec(),
                ),
            }));
        }
        Ok(None)
    }
    pub fn resolve(self, batch: &mut Vec<Op>, choice: u64) -> io::Result<()> {
        let i = self.index;
        if choice == 50 {
            batch.remove(i);
            return Ok(());
        }
        if choice == 49 {
            return batch[i].keep_both();
        }
        let current = Self::next(batch)?.ok_or_else(|| io::Error::other("Destination changed"))?;
        if self.identity != current.identity
            || self.path != current.path
            || i != current.index
            || self.kind != current.kind
        {
            return Err(io::Error::other("Conflict changed. Paste again to review."));
        }
        let moving = matches!(batch[i], Op::Move(..));
        let (Op::Move(a, b) | Op::Copy(a, b)) = batch[i].clone() else {
            return Err(io::Error::other("Invalid choice"));
        };
        match (choice, self.kind) {
            (55, Kind::Merge) => {
                let mut paths = fs::read_dir(&a)?
                    .map(|e| e.map(|e| e.file_name()))
                    .collect::<io::Result<Vec<_>>>()?;
                paths.sort();
                let mut items = vec![];
                for n in paths {
                    items.push(if moving {
                        Op::Move(a.join(&n), b.join(n))
                    } else {
                        Op::Copy(a.join(&n), b.join(n))
                    })
                }
                if moving {
                    let m = a.symlink_metadata()?;
                    items.push(Op::RemoveEmpty(a, m.dev(), m.ino(), m.mode() & 0o777))
                }
                batch.splice(i..=i, items);
            }
            (56, Kind::Replace) => batch[i] = Op::Replace(a, b, moving, self.identity),
            _ => return Err(io::Error::other("Unsupported conflict choice")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Progress;
    use crate::ops::{Job, work};
    #[test]
    fn merge_and_replace() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let a = d.join("source");
        let b = d.join("dest");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("main.rs"), "code").unwrap();
        fs::write(a.join("config"), "new").unwrap();
        fs::write(b.join("config"), "old").unwrap();
        fs::write(b.join("README"), "keep").unwrap();
        let mut batch = vec![Op::Copy(a.clone(), b.clone())];
        let next = Conflict::next(&batch).unwrap().unwrap();
        assert_eq!(next.kind, Kind::Merge);
        next.resolve(&mut batch, 55).unwrap();
        let next = Conflict::next(&batch).unwrap().unwrap();
        assert_eq!(next.path, b.join("config"));
        next.resolve(&mut batch, 56).unwrap();
        assert!(Conflict::next(&batch).unwrap().is_none());
        let run = |job| work(&d.join("state"), job, &Progress::default());
        run(Job::Run(batch)).unwrap();
        assert_eq!(fs::read(b.join("config")).unwrap(), b"new");
        assert_eq!(fs::read(b.join("README")).unwrap(), b"keep");
        assert_eq!(fs::read(b.join("main.rs")).unwrap(), b"code");
        assert!(run(Job::Undo).is_err());
    }
    #[test]
    fn merged_move_undo_redo() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let a = d.join("source");
        let b = d.join("dest");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("item"), "data").unwrap();
        fs::write(b.join("other"), "keep").unwrap();
        let mut batch = vec![Op::Move(a.clone(), b.clone())];
        Conflict::next(&batch)
            .unwrap()
            .unwrap()
            .resolve(&mut batch, 55)
            .unwrap();
        let run = |job| work(&d.join("state"), job, &Progress::default());
        run(Job::Run(batch)).unwrap();
        assert!(!a.exists());
        run(Job::Undo).unwrap();
        assert!(a.join("item").exists());
        run(Job::Redo).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(b.join("other")).unwrap(), b"keep");
    }
    #[test]
    fn changed_target_is_protected() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let a = d.join("source");
        let b = d.join("dest");
        fs::write(&a, "new").unwrap();
        fs::write(&b, "old").unwrap();
        let mut batch = vec![Op::Move(a.clone(), b.clone())];
        Conflict::next(&batch)
            .unwrap()
            .unwrap()
            .resolve(&mut batch, 56)
            .unwrap();
        fs::write(&b, "external").unwrap();
        assert!(work(&d.join("state"), Job::Run(batch), &Progress::default()).is_err());
        assert_eq!(fs::read(b).unwrap(), b"external");
        assert!(a.exists());
    }
}
