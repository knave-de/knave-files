//! Set ICCCM and EWMH properties before mapping an X11 chooser.
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};
use x11rb::{
    protocol::xproto::{AtomEnum, ConnectionExt, PropMode},
    wrapper::ConnectionExt as _,
};

pub(super) fn xid(handle: &str) -> Option<u32> {
    let hex = handle.strip_prefix("x11:")?;
    let hex = hex.strip_prefix("0x").unwrap_or(hex);
    if hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().filter(|id| *id != 0)
}

pub(super) fn attach_x11(window: &Window, parent: u32, modal: bool) -> super::AppResult {
    let RawWindowHandle::Xlib(raw) = window.window_handle()?.as_raw() else {
        return Ok(());
    };
    let child = raw.window as u32;
    if child == parent {
        return Ok(());
    }
    let (conn, _) = x11rb::connect(None)?;
    let geometry = conn.get_geometry(parent)?.reply()?;
    if geometry.root == parent || geometry.root != conn.get_geometry(child)?.reply()?.root {
        return Ok(());
    }
    conn.get_window_attributes(parent)?.reply()?;
    conn.change_property32(
        PropMode::REPLACE,
        child,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[parent],
    )?
    .check()?;
    let atom =
        |name: &[u8]| -> super::AppResult<u32> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
    conn.change_property32(
        PropMode::REPLACE,
        child,
        atom(b"_NET_WM_WINDOW_TYPE")?,
        AtomEnum::ATOM,
        &[atom(b"_NET_WM_WINDOW_TYPE_DIALOG")?],
    )?
    .check()?;
    if modal {
        conn.change_property32(
            PropMode::APPEND,
            child,
            atom(b"_NET_WM_STATE")?,
            AtomEnum::ATOM,
            &[atom(b"_NET_WM_STATE_MODAL")?],
        )?
        .check()?;
    }
    Ok(())
}
