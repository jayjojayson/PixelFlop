//! Symbol und Versionsangaben für die Windows-Programmdatei, Suchpfad für Systembibliotheken unter macOS.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "macos" {
        // Auf Intel verweist die Videobibliothek des Systems über einen Suchpfad auf Teile von Swift.
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
    if os != "windows" {
        return;
    }
    println!("cargo:rerun-if-changed=../../packaging/icons/pixelflop.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../packaging/icons/pixelflop.ico").set("ProductName", "PixelFlop").set("FileDescription", "PixelFlop").set("LegalCopyright", "jayjojayson");
    r.compile().expect("Windows-Ressourcen");
}
