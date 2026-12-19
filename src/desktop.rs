use std::{collections::HashMap, fs::File, path::Path};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{Fd, OwnedObjectPath, Value},
};

// Keep the caller connection alive for the lifetime of the chooser request.
pub fn open_with(bus: &mut Option<Connection>, path: &Path) -> knave_app::AppResult {
    if !path.is_file() {
        return Err("Select a regular file".into());
    }
    let file = File::open(path)?;
    if bus.is_none() {
        *bus = Some(Connection::session()?)
    }
    let proxy = Proxy::new(
        bus.as_ref().unwrap(),
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI",
    )?;
    let options = HashMap::from([("ask", Value::Bool(true))]);
    let _: OwnedObjectPath = proxy.call("OpenFile", &("", Fd::from(&file), options))?;
    Ok(())
}

use std::{io, process::Command};
#[derive(Clone)]
pub struct Place {
    pub label: String,
    pub restore: Option<(std::path::PathBuf, String)>,
    pub open: Option<std::path::PathBuf>,
    pub args: Vec<String>,
}
fn lines(tool: &str, args: &[&str]) -> io::Result<String> {
    let result = Command::new(tool).args(args).output()?;
    if !result.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&result.stdout).into_owned())
}
pub fn perform(p: Place) -> io::Result<String> {
    lines(
        "gio",
        &p.args.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    Ok("Done".into())
}
fn home_trash() -> std::path::PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::home().join(".local/share"))
        .join("Trash")
}

fn local_info(stored: &Path) -> io::Result<(std::path::PathBuf, std::path::PathBuf, String)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let root = home_trash();
    if stored.parent() != Some(root.join("files").as_path()) {
        return Err(io::Error::other("Invalid Trash path"));
    }
    let mut name = stored
        .file_name()
        .ok_or_else(|| io::Error::other("Invalid Trash name"))?
        .to_owned();
    name.push(".trashinfo");
    let info = root.join("info").join(name);
    let file = File::options()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(&info)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > 65536 {
        return Err(io::Error::other("Invalid Trash metadata"));
    }
    let mut data = String::new();
    file.take(65537).read_to_string(&mut data)?;
    let path = data
        .lines()
        .find_map(|s| s.strip_prefix("Path="))
        .and_then(|s| crate::clipboard::decode(&format!("file://{s}")))
        .filter(|p| !p.components().any(|c| c == std::path::Component::ParentDir))
        .ok_or_else(|| io::Error::other("Missing original path"))?;
    Ok((path, info, data))
}

pub fn trash_entries() -> io::Result<Vec<(String, std::path::PathBuf)>> {
    // GVfs can keep a stale negative entry after restoring and immediately
    // trashing the same filename. Read the home Trash directly as well.
    let root = home_trash();
    let mut local = Vec::new();
    let mut names = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(root.join("files")) {
        for e in entries.flatten() {
            if let Ok((path, _, _)) = local_info(&e.path()) {
                names.insert(e.file_name(), path.clone());
                local.push((crate::clipboard::uri(&e.path()), path))
            }
        }
    }
    let listing = match lines("gio", &["trash", "--list"]) {
        Ok(list) => list,
        Err(_) if !local.is_empty() => String::new(),
        Err(e) => return Err(e),
    };
    let mut entries = Vec::new();
    for line in listing.lines() {
        let Some((uri, original)) = line.split_once('\t') else {
            continue;
        };
        if !uri.starts_with("trash:///") || !Path::new(original).is_absolute() {
            continue;
        }
        if let Some(filename) = uri
            .strip_prefix("trash:///")
            .and_then(|n| crate::clipboard::decode(&format!("file:///{n}")))
            .and_then(|p| p.file_name().map(|n| n.to_owned()))
            && names
                .get(&filename)
                .is_some_and(|p| p == Path::new(original))
        {
            continue;
        }
        entries.push((uri.to_owned(), original.into()));
    }
    local.sort();
    local.extend(entries);
    Ok(local)
}
pub fn trash() -> io::Result<Vec<Place>> {
    Ok(trash_entries()?
        .into_iter()
        .map(|(uri, original)| Place {
            open: None,
            label: format!("Restore   {}", original.display()),
            restore: Some((original, uri)),
            args: vec![],
        })
        .collect())
}
pub fn trash_target(uri: &str) -> io::Result<std::path::PathBuf> {
    if let Some(stored) = crate::clipboard::decode(uri) {
        local_info(&stored)?;
        return Ok(stored);
    }
    let info = lines("gio", &["info", "-a", "standard::target-uri", uri])?;
    info.lines()
        .find_map(|line| {
            line.trim_start()
                .strip_prefix("standard::target-uri: ")
                .and_then(crate::clipboard::decode)
        })
        .ok_or_else(|| io::Error::other("Cannot verify local Trash item"))
}
pub fn restore(uri: &str, original: &Path) -> io::Result<()> {
    if let Some(stored) = crate::clipboard::decode(uri) {
        let (target, info, metadata) = local_info(&stored)?;
        if target != original {
            return Err(io::Error::other("Trash destination changed"));
        }
        crate::ops::rename(&stored, original)?;
        // The move is committed. A metadata cleanup failure must not cause a retry.
        if local_info(&stored).is_ok_and(|(_, _, data)| data == metadata) {
            let _ = std::fs::remove_file(info);
        }
        return Ok(());
    }
    lines("gio", &["trash", "--restore", uri]).map(drop)
}
pub fn volumes() -> io::Result<Vec<Place>> {
    let listing = lines(
        "lsblk",
        &["-J", "-p", "-l", "-o", "NAME,LABEL,FSTYPE,MOUNTPOINT,TYPE"],
    )?;
    let data: serde_json::Value = serde_json::from_str(&listing)?;
    let mut places = vec![];
    for disk in data["blockdevices"]
        .as_array()
        .ok_or_else(|| io::Error::other("Cannot list volumes"))?
    {
        let Some(device) = disk["name"].as_str() else {
            continue;
        };
        if !matches!(
            disk["type"].as_str(),
            Some("disk" | "part" | "crypt" | "lvm" | "raid0" | "raid1" | "raid5" | "raid10")
        ) || matches!(
            disk["fstype"].as_str(),
            None | Some("swap" | "crypto_LUKS" | "LVM2_member")
        ) {
            continue;
        }
        let label = disk["label"].as_str().unwrap_or(device);
        if let Some(path) = disk["mountpoint"].as_str() {
            if !path.starts_with('/') {
                continue;
            }
            places.push(Place {
                restore: None,
                open: Some(path.into()),
                label: format!("Open   {path}   ·   {label}"),
                args: vec![],
            });
            if path.starts_with("/run/media/")
                || path.starts_with("/media/")
                || path.starts_with("/mnt/")
            {
                places.push(Place {
                    restore: None,
                    open: None,
                    label: format!("Unmount   {label}   {path}"),
                    args: vec!["mount".into(), "-u".into(), path.into()],
                })
            }
        } else {
            places.push(Place {
                restore: None,
                open: None,
                label: format!("Mount   {label}   {device}"),
                args: vec!["mount".into(), "-d".into(), device.into()],
            })
        }
    }
    Ok(places)
}
