use super::*;
use std::os::unix::fs::MetadataExt;

impl Files {
    pub fn select_index(&mut self, i: usize, extend: bool, toggle: bool) {
        if extend {
            let anchor = *self.anchor.get_or_insert(self.cursor.unwrap_or(i));
            if !toggle {
                self.selected.clear()
            }
            self.selected.extend(anchor.min(i)..=anchor.max(i));
        } else {
            self.anchor = Some(i);
            if toggle {
                if !self.selected.insert(i) {
                    self.selected.remove(&i);
                }
            } else {
                self.selected = BTreeSet::from([i]);
            }
        }
        self.cursor = Some(i);
    }
    pub fn drop_items(&mut self, payload: u64, target: u64, ctx: &AppContext) -> AppResult {
        if self.in_trash() {
            return Err("Restore items to move them out of the Trash".into());
        }
        let Some(i) = self.items.iter().position(|e| e.id == payload) else {
            return Ok(());
        };
        let sources = if self.selected.contains(&i) {
            self.paths()
        } else {
            vec![self.items[i].path.clone()]
        };
        match target {
            51 => return self.run(Job::Run(sources.into_iter().map(Op::Trash).collect()), ctx),
            57 | 127 => {
                let mut found = false;
                for path in sources.into_iter().filter(|p| p.is_dir()) {
                    found = true;
                    if !self.prefs.pins.contains(&path) {
                        self.prefs.pins.push(path)
                    }
                }
                if !found {
                    return Err("Only folders can be pinned".into());
                }
                return self.save();
            }
            _ => {}
        }
        let dest = match target {
            1000.. => self
                .items
                .get((target - 1000) as usize)
                .map(|e| e.path.clone()),
            500..=999 => self.places.get((target - 500) as usize).cloned(),
            100..=107 => self
                .dir
                .ancestors()
                .nth((target - 100) as usize)
                .map(Path::to_owned),
            _ => None,
        };
        if let Some(dest) = dest {
            let batch = drop_batch(sources, &dest, self.modifiers)?;
            self.transfer(batch, ctx)?
        }
        Ok(())
    }
}
pub(crate) fn drop_batch(
    sources: Vec<PathBuf>,
    dest: &Path,
    mods: KeyModifiers,
) -> AppResult<Vec<Op>> {
    let canonical = dest.canonicalize()?;
    let device = canonical.metadata()?.dev();
    if !canonical.is_dir() {
        return Err("Drop onto a directory".into());
    }
    let mut ops = vec![];
    for src in sources {
        let meta = src.symlink_metadata()?;
        if meta.is_dir() && canonical.starts_with(src.canonicalize()?) {
            return Err("Cannot drop a folder into itself".into());
        }
        if src.parent().ok_or("Missing parent")?.canonicalize()? == canonical {
            continue;
        }
        let out = dest.join(src.file_name().ok_or("Missing filename")?);
        ops.push(match (mods.control, mods.shift) {
            (true, true) => Op::Link(src, out),
            (true, false) => Op::Copy(src, out),
            (false, false) if device != meta.dev() => Op::Copy(src, out),
            _ => Op::Move(src, out),
        })
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drop_policy() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("a");
        let folder = t.path().join("dir");
        fs::write(&file, "x").unwrap();
        fs::create_dir(&folder).unwrap();
        let plan = |control, shift| {
            drop_batch(
                vec![file.clone()],
                &folder,
                KeyModifiers {
                    control,
                    shift,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        assert!(matches!(plan(false, false)[0], Op::Move(..)));
        assert!(matches!(plan(true, false)[0], Op::Copy(..)));
        assert!(matches!(plan(false, true)[0], Op::Move(..)));
        assert!(matches!(plan(true, true)[0], Op::Link(..)));
        assert!(drop_batch(vec![t.path().to_owned()], &folder, Default::default()).is_err());
        assert!(
            drop_batch(vec![file], t.path(), Default::default())
                .unwrap()
                .is_empty()
        );
    }
}
