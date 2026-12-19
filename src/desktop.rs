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

/// Read a `.trashinfo` file without following links: the original path and the raw text.
fn read_info(info: &Path) -> io::Result<(std::path::PathBuf, String)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(info)?;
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
    Ok((path, data))
}

fn local_info(stored: &Path) -> io::Result<(std::path::PathBuf, std::path::PathBuf, String)> {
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
    let (path, data) = read_info(&info)?;
    Ok((path, info, data))
}

/// One item of the home Trash, as shown in the Trash view.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    /// Where the item sits now, inside `Trash/files`.
    pub stored: std::path::PathBuf,
    /// The URI `trash_entries` reports for it, which `Op::Restore` expects.
    pub uri: String,
    pub original: std::path::PathBuf,
    /// Deletion time in seconds since the epoch, 0 when the metadata has none.
    pub deleted: u64,
}

/// `DeletionDate=2024-05-01T12:34:56` is local time without a zone.
fn deletion_date(data: &str) -> u64 {
    use chrono::TimeZone;
    data.lines()
        .find_map(|l| l.strip_prefix("DeletionDate="))
        .and_then(|d| chrono::NaiveDateTime::parse_from_str(d.trim(), "%Y-%m-%dT%H:%M:%S").ok())
        .and_then(|d| chrono::Local.from_local_datetime(&d).earliest())
        .map_or(0, |t| t.timestamp().max(0) as u64)
}

/// The home Trash's files directory, which holds the trashed items themselves.
pub fn trash_files() -> std::path::PathBuf {
    home_trash().join("files")
}

/// What the Trash metadata says about `stored`, an entry of a `files` directory.
/// Items without readable metadata cannot be restored and are left out.
pub fn trash_item(stored: &Path) -> Option<Trashed> {
    let files = stored.parent()?;
    let mut name = stored.file_name()?.to_owned();
    // The listing may have been reached through a symlink: the URI always uses the real home Trash.
    let uri = crate::clipboard::uri(&trash_files().join(&name));
    name.push(".trashinfo");
    let (original, data) = read_info(&files.parent()?.join("info").join(name)).ok()?;
    Some(Trashed {
        stored: stored.to_owned(),
        uri,
        original,
        deleted: deletion_date(&data),
    })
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
        if let Some(parent) = original.parent() {
            std::fs::create_dir_all(parent)?;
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
/// A mounted or mountable filesystem shown in the sidebar's Devices section.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub device: String,
    pub label: String,
    pub mount: Option<std::path::PathBuf>,
}

/// The top-level directory a mount point lives in, and the one below it.
fn top(path: &Path) -> (Option<&str>, Option<&str>) {
    use std::path::Component;
    let mut parts = path.components().filter_map(|c| match c {
        Component::Normal(n) => n.to_str(),
        _ => None,
    });
    (parts.next(), parts.next())
}

/// Mounts that boot or run the system. A plugged-in disk is never mounted there.
fn boot_mount(path: &Path) -> bool {
    matches!(top(path).0, None | Some("boot" | "efi" | "sysroot"))
}

/// Mount points that belong to the running system rather than to a device the user plugged in.
fn system_mount(path: &Path) -> bool {
    match top(path) {
        (Some("run"), Some("media")) => false,
        (
            Some(
                "run" | "home" | "var" | "usr" | "opt" | "srv" | "tmp" | "nix" | "etc" | "root"
                | "snap" | "proc" | "sys" | "dev",
            ),
            _,
        ) => true,
        (first, _) => first.is_none() || boot_mount(path),
    }
}

/// lsblk prints booleans as `true` or `"1"` depending on its version.
fn flag(v: &serde_json::Value) -> bool {
    v.as_bool()
        .or_else(|| v.as_str().map(|s| s == "1" || s == "true"))
        .or_else(|| v.as_u64().map(|n| n == 1))
        .unwrap_or(false)
}

/// Pick the volumes worth showing from `lsblk -J -l` output: mounted ones that are not
/// system mounts, and unmounted filesystems on removable or hot-plugged disks.
fn pick_volumes(listing: &str) -> io::Result<Vec<Volume>> {
    let data: serde_json::Value = serde_json::from_str(listing)?;
    let rows = data["blockdevices"]
        .as_array()
        .ok_or_else(|| io::Error::other("Cannot list volumes"))?;
    let removable = |row: &serde_json::Value| flag(&row["rm"]) || flag(&row["hotplug"]);
    let mut volumes = vec![];
    for row in rows {
        let Some(device) = row["name"].as_str() else {
            continue;
        };
        if !matches!(
            row["type"].as_str(),
            Some(
                "disk" | "part" | "crypt" | "lvm" | "rom" | "raid0" | "raid1" | "raid5" | "raid10"
            )
        ) || matches!(
            row["fstype"].as_str(),
            None | Some("swap" | "crypto_LUKS" | "LVM2_member" | "linux_raid_member")
        ) {
            continue;
        }
        // Partitions take the removable flags of the disk they sit on.
        let removable = removable(row)
            || row["pkname"]
                .as_str()
                .and_then(|p| rows.iter().find(|r| r["name"].as_str() == Some(p)))
                .is_some_and(removable);
        let label = row["label"]
            .as_str()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                row["size"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{} Volume", s.trim()))
            })
            .unwrap_or_else(|| device.rsplit('/').next().unwrap_or(device).to_owned());
        let mount = row["mountpoint"].as_str().filter(|p| p.starts_with('/'));
        match mount {
            Some(path) => {
                let path = Path::new(path);
                if boot_mount(path) || (!removable && system_mount(path)) {
                    continue;
                }
                volumes.push(Volume {
                    device: device.to_owned(),
                    label,
                    mount: Some(path.to_owned()),
                })
            }
            // An unmounted filesystem is only offered when it can be unplugged.
            None if removable && row["mountpoint"].is_null() => volumes.push(Volume {
                device: device.to_owned(),
                label,
                mount: None,
            }),
            None => {}
        }
    }
    // One device can be mounted in several places: list it once.
    let mut seen = std::collections::HashSet::new();
    volumes.retain(|v| seen.insert(v.device.clone()));
    Ok(volumes)
}

/// List the volumes with `lsblk`. This runs a process: call it off the UI thread.
pub fn volumes() -> io::Result<Vec<Volume>> {
    pick_volumes(&lines(
        "lsblk",
        &[
            "-J",
            "-p",
            "-l",
            "-o",
            "NAME,LABEL,FSTYPE,MOUNTPOINT,TYPE,RM,HOTPLUG,SIZE,PKNAME",
        ],
    )?)
}

/// The `gio` invocation that mounts `device`.
pub fn mount_action(v: &Volume) -> Place {
    Place {
        label: format!("Mount {}", v.label),
        args: vec!["mount".into(), "-d".into(), v.device.clone()],
    }
}

/// The `gio` invocation that unmounts the volume at `path`.
pub fn unmount_action(v: &Volume, path: &Path) -> Place {
    Place {
        label: format!("Unmount {}", v.label),
        args: vec!["mount".into(), "-u".into(), path.display().to_string()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volumes_of(json: &str) -> Vec<(String, Option<String>)> {
        pick_volumes(json)
            .unwrap()
            .into_iter()
            .map(|v| (v.label, v.mount.map(|m| m.display().to_string())))
            .collect()
    }

    #[test]
    fn system_mounts_stay_out_and_removables_come_in() {
        let json = r#"{"blockdevices":[
          {"name":"/dev/sda","label":null,"fstype":null,"mountpoint":null,"type":"disk","rm":false,"hotplug":false,"size":"500G","pkname":null},
          {"name":"/dev/sda1","label":"EFI","fstype":"vfat","mountpoint":"/boot","type":"part","rm":false,"hotplug":false,"size":"1G","pkname":"/dev/sda"},
          {"name":"/dev/sda2","label":null,"fstype":"ext4","mountpoint":"/","type":"part","rm":false,"hotplug":false,"size":"100G","pkname":"/dev/sda"},
          {"name":"/dev/sda3","label":"home","fstype":"ext4","mountpoint":"/home","type":"part","rm":false,"hotplug":false,"size":"300G","pkname":"/dev/sda"},
          {"name":"/dev/sda4","label":"swap","fstype":"swap","mountpoint":"[SWAP]","type":"part","rm":false,"hotplug":false,"size":"8G","pkname":"/dev/sda"},
          {"name":"/dev/sdb","label":null,"fstype":null,"mountpoint":null,"type":"disk","rm":true,"hotplug":true,"size":"30G","pkname":null},
          {"name":"/dev/sdb1","label":"STICK","fstype":"vfat","mountpoint":"/run/media/u/STICK","type":"part","rm":"1","hotplug":"1","size":"15G","pkname":"/dev/sdb"},
          {"name":"/dev/sdb2","label":null,"fstype":"ext4","mountpoint":null,"type":"part","rm":false,"hotplug":false,"size":"15G","pkname":"/dev/sdb"},
          {"name":"/dev/sdc1","label":"Data","fstype":"ext4","mountpoint":"/mnt/data","type":"part","rm":false,"hotplug":false,"size":"1T","pkname":"/dev/sdc"},
          {"name":"/dev/sdd1","label":"Windows","fstype":"ntfs","mountpoint":null,"type":"part","rm":false,"hotplug":false,"size":"200G","pkname":"/dev/sdd"},
          {"name":"/dev/loop0","label":null,"fstype":"squashfs","mountpoint":"/snap/core/1","type":"loop","rm":false,"hotplug":false,"size":"60M","pkname":null}
        ]}"#;
        assert_eq!(
            volumes_of(json),
            vec![
                ("STICK".into(), Some("/run/media/u/STICK".into())),
                // Unlabelled partitions are named by their size; this one inherits the disk's flags.
                ("15G Volume".into(), None),
                ("Data".into(), Some("/mnt/data".into())),
            ]
        );
    }

    #[test]
    fn a_removable_disk_mounted_under_home_is_kept() {
        let json = r#"{"blockdevices":[
          {"name":"/dev/sdb1","label":"USB","fstype":"ext4","mountpoint":"/home/u/usb","type":"part","rm":true,"hotplug":true,"size":"8G","pkname":"/dev/sdb"}
        ]}"#;
        assert_eq!(
            volumes_of(json),
            vec![("USB".into(), Some("/home/u/usb".into()))]
        );
    }

    #[test]
    fn deletion_dates_are_local_times() {
        use chrono::TimeZone;
        let want = chrono::Local
            .with_ymd_and_hms(2024, 5, 1, 12, 34, 56)
            .earliest()
            .unwrap()
            .timestamp() as u64;
        assert_eq!(
            deletion_date("[Trash Info]\nPath=/a\nDeletionDate=2024-05-01T12:34:56\n"),
            want
        );
        assert_eq!(deletion_date("[Trash Info]\nPath=/a\n"), 0);
    }
}
