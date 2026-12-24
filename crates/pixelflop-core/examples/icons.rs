//! Erzeugt alle Programmsymbole aus `pixelflop-logo.svg`: `cargo run -p pixelflop-core --example icons`

use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::flat::{ExportOptions, Format, encode, render_svg};
use std::fs;

fn png(b: &PixelBuf) -> Vec<u8> {
    encode(b, &ExportOptions { format: Format::Png, quality: 100, transparency: true, matte: [0; 4], dpi: 72.0 }).unwrap()
}

fn main() {
    let svg = fs::read("pixelflop-logo.svg").expect("im Projektordner starten");
    let at = |s: u32| render_svg(&svg, Some(s as f32)).unwrap();
    let dir = "packaging/icons";
    for s in [16, 24, 32, 48, 64, 128, 256, 512] {
        fs::write(format!("{dir}/{s}.png"), png(&at(s))).unwrap();
    }
    fs::write("crates/pixelflop/assets/icon-256.png", png(&at(256))).unwrap();

    // Windows: mehrere Größen in einer Datei.
    let imgs: Vec<(u32, Vec<u8>)> = [16, 24, 32, 48, 64, 128, 256].map(|s| (s, png(&at(s)))).into();
    let mut ico = vec![0, 0, 1, 0, imgs.len() as u8, 0];
    let mut off = 6 + 16 * imgs.len() as u32;
    for (s, d) in &imgs {
        ico.extend([(*s % 256) as u8, (*s % 256) as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((d.len() as u32).to_le_bytes());
        ico.extend(off.to_le_bytes());
        off += d.len() as u32;
    }
    imgs.iter().for_each(|(_, d)| ico.extend(d));
    fs::write("packaging/icons/pixelflop.ico", ico).unwrap();

    // macOS: Symbole sitzen dort auf 824 von 1024 Punkten, der Rest bleibt frei.
    let set = format!("{dir}/PixelFlop.iconset");
    fs::create_dir_all(&set).unwrap();
    for (s, name) in [(16, "16x16"), (32, "16x16@2x"), (32, "32x32"), (64, "32x32@2x"), (128, "128x128"), (256, "128x128@2x"), (256, "256x256"), (512, "256x256@2x"), (512, "512x512"), (1024, "512x512@2x")] {
        let inner = (s as f32 * 824.0 / 1024.0 / 2.0).round() as u32 * 2;
        let logo = at(inner);
        let mut b = PixelBuf::new(s, s);
        let o = ((s - inner) / 2) as i32;
        for y in 0..inner as i32 {
            for x in 0..inner as i32 {
                b.set(x + o, y + o, logo.get(x, y));
            }
        }
        fs::write(format!("{set}/icon_{name}.png"), png(&b)).unwrap();
    }
}
