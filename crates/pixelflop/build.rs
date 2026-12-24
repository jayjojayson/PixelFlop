//! Symbol und Versionsangaben für die Windows-Programmdatei.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=../../packaging/icons/pixelflop.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../packaging/icons/pixelflop.ico").set("ProductName", "PixelFlop").set("FileDescription", "PixelFlop").set("LegalCopyright", "jayjojayson");
    r.compile().expect("Windows-Ressourcen");
}
