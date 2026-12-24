//! Prüft den letzten Update-Schritt unter macOS mit einem echten Paket, ohne Netz und ohne Oberfläche:
//! `cargo run -p pixelflop-update --example apply -- PAKET.dmg PixelFlop.app STATUSORDNER`

use pixelflop_update::{InstallKind, launch_installer};
use std::path::PathBuf;

fn main() {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [pkg, app, dir] = &a[..] else { panic!("Aufruf: PAKET.dmg PixelFlop.app STATUSORDNER") };
    launch_installer(&InstallKind::MacApp(app.clone()), pkg, dir).unwrap();
}
