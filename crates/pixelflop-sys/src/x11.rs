use crate::{Home, Item};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

pub fn listen() {}
pub fn set_menu(_: &Home, _: &[Item]) {}

/// Unter X11 hinterlegt die Farbverwaltung das Profil am Wurzelfenster. Wayland kennt diesen Weg nicht.
pub fn screen_profile() -> Option<Vec<u8>> {
    let (c, n) = x11rb::connect(None).ok()?;
    let root = c.setup().roots.get(n)?.root;
    let atom = c.intern_atom(true, b"_ICC_PROFILE").ok()?.reply().ok()?.atom;
    if atom == x11rb::NONE {
        return None;
    }
    let r = c.get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4 << 20).ok()?.reply().ok()?;
    Some(r.value).filter(|v| v.len() > 128)
}
