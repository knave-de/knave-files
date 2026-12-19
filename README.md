# Knave Files

A Rust file manager for Knave, built with knave-ui and knave-app. Version 0.0.1 is in development.

```sh
cargo run --locked -- ~/Downloads
scripts/install.sh --user
```

Use `scripts/install.sh --system` for a system installation, or `make install` (with `PREFIX` and `DESTDIR`) for packaging. Each installs the binary, the launcher, the icon and the FileChooser portal backend; pass `--no-portal` (or `PORTAL=0` to `make install`) to skip the portal backend. The launcher opens folders, and a file or `file://` URI opens the folder that holds it. Installation preserves your current default file manager.

`scripts/package-release.sh <tag>` builds the release archive with its own `install.sh`.

### Release tarball

`knave-files-<tag>-linux-x86_64.tar.gz` ships a prebuilt `install.sh` and a
`BUILDINFO` file (`scripts/package-release.sh <tag>` builds both). Run
`./install.sh [--user | --system] [--no-portal] [--uninstall]`; `--user` is the
default and nothing prompts except `sudo` for `--system` when needed.
`--uninstall` removes exactly the files an install of that mode writes and needs
only `install.sh` and `BUILDINFO`. Unknown flags exit with status 2.

`BUILDINFO` holds `key=value` lines in this order: `name`, `version`, `tag`,
`commit`, `knave_core` (the knave-de/knave tag or rev every `knave-*` git crate
resolves to, or `none`), `knave_ui`, `target`, `distro`, `distro_version`.
`scripts/check-release-package.sh` smoke-tests packaging, install and uninstall.

Files reads cached FreeDesktop thumbnails in the background. Files uses GIO and GVfs for opening files, trash and volumes, util-linux for device discovery, ripgrep for content search, and wl-clipboard for reading file offers on Wayland. Set `TERMINAL` to a terminal executable, or install Kitty.

## Controls

| Action | Shortcut |
| --- | --- |
| Actions and command search | Ctrl+K |
| Edit location, search names, show hidden files | Ctrl+L, Ctrl+F, Ctrl+H |
| Back, forward, up | Ctrl+Left, Ctrl+Right, Backspace |
| Move selection, extend selection | Arrows or hjkl, hold Shift to extend |
| Open, rename, properties | Enter, F2, Ctrl+I |
| Create a folder, launch terminal | Ctrl+N, Ctrl+grave |
| Bookmark, pin | Ctrl+D, Ctrl+Shift+D |
| Copy, cut, paste, copy path | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Shift+C |
| Trash, permanent deletion with confirmation | Delete, Shift+Delete |
| Undo, redo, refresh | Ctrl+Z, Ctrl+Y, F5 |

The sidebar's Trash row shows the home Trash as a folder view with icons, previews and, in list view, each item's original location and deletion date. Right-click an item to restore it, delete it permanently or see its properties. The bar above the view empties the Trash after an inline confirmation. Trashed items cannot be opened, renamed or moved in place; restore them first. The Devices section lists mounted volumes and unmounted removable filesystems: click one to open it, mounting it first if needed, and right-click a mounted one to unmount it. System mounts stay out of the list.

Use Settings for global defaults. Changes to view, sorting and hidden files in a folder override those defaults independently. Preferences and shared operation history live under `$XDG_STATE_HOME/knave-files` or `~/.local/state/knave-files`.

## Desktop integration

Files follows the desktop Settings portal and uses OpenURI for Open With. In a Knave session, Knave Files is the default FileChooser backend: `xdg-desktop-portal-knave` routes `org.freedesktop.impl.portal.FileChooser` to `knavefiles;gtk`, so the chooser is used whenever Files is installed and falls back to GTK otherwise.

To opt out for your user, copy the installed `knave-portals.conf` to `~/.config/xdg-desktop-portal/knave-portals.conf` and set `org.freedesktop.impl.portal.FileChooser=gtk` (or `none`). A user `knave-portals.conf` replaces the system file, so keep the other entries from the copied file. Starting a new session applies the change. Installing with `--no-portal` also skips registering the backend, which lets the fallback handle file dialogs.

The chooser handles local open, save and multi-file save requests. It supports custom accept labels, filename patterns and MIME filters using the desktop globs2 database. MIME matching is based on filenames. Apps can request checkboxes and dropdown menus and receive the selected values. On X11, dialogs use the caller’s transient and modal hints. On Wayland, parent attachment requires xdg-foreign. The chooser opens independently when the compositor lacks that protocol.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
scripts/smoke.sh
scripts/test-history.sh
scripts/test-trash.sh
scripts/test-transfers.sh
scripts/test-portal.sh
scripts/test-pointer.sh
scripts/test-window-drag.sh  # requires Knave, Xvfb and xdotool
```

Tagged builds use Knave's shared app workflow; nightly builds come from the coordinated nightly in knave-de/knave. The package is disabled for crates.io publication.

## Current limits

Paste resolves conflicts per item. Merging preserves unrelated files. Replacing a regular file makes the batch irreversible. Cross-filesystem moves verify the staged copy before retiring the source. Trash and Restore support undo and redo for verifiable local files. Files reads home Trash metadata directly and uses GIO for other volumes. Permanent deletion forms an undo boundary. History retains up to 20 nodes and lets you switch between retained branches. A failed traversal stops at the last recorded step. Resolve the conflict and select the destination again to resume. A crash during a filesystem mutation archives the uncertain history at the next operation. Check both paths before retrying.

Each window accepts up to three jobs with separate progress and cancellation controls. Copy batches stage concurrently. Files serializes publication, moves, deletes and history changes to preserve undo order. Search runs in the background. Internal drag and incoming drops are available. Ctrl-click toggles items and Shift-click selects a range. Dragging within a filesystem moves by default. Ctrl copies, Shift moves, and Ctrl+Shift creates links. Wayland drags between Files windows follow the same rules. Other applications receive a copy offer via text/uri-list. Select a file and press Space for Quick View. Space or Escape returns to the folder. Images up to 32 MiB and text excerpts up to 8 KiB are supported. PDF first-page previews use pdftoppm from Poppler and prlimit from util-linux.

[MIT license](LICENSE)
