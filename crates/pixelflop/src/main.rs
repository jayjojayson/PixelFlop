#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use pixelflop::{app::App, settings::Settings};
use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = pixelflop::cli::run(&args) {
        std::process::exit(code);
    }
    // macOS hängt beim Start aus dem Finder manchmal eigene Schalter an.
    let files: Vec<PathBuf> = args.iter().filter(|a| !a.to_string_lossy().starts_with('-')).map(PathBuf::from).collect();
    let mut view = egui::ViewportBuilder::default().with_title("PixelFlop").with_app_id("pixelflop").with_inner_size([1440.0, 900.0]).with_min_inner_size([900.0, 600.0]).with_drag_and_drop(true);
    if cfg!(target_os = "macos") {
        // Das Symbol kommt aus dem App-Paket. Ohne diese Angabe legt eframe sein eigenes darüber.
        view = view.with_icon(egui::IconData::default());
    } else {
        if let Ok(i) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")) {
            view = view.with_icon(i);
        }
    }
    let mut opts = eframe::NativeOptions { viewport: view, persist_window: true, ..Default::default() };
    #[cfg(target_os = "macos")]
    {
        opts.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            // Das Standardmenü würde beim Beenden die Frage nach ungesicherten Bildern übergehen.
            b.with_default_menu(false);
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &mut opts;
    pixelflop_sys::listen();
    eframe::run_native(
        "PixelFlop",
        opts,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, Settings::load());
            app.use_gpu(cc.wgpu_render_state.as_ref());
            let ctx = cc.egui_ctx.clone();
            pixelflop_sys::on_event(move || ctx.request_repaint());
            app.start(files);
            Ok(Box::new(app))
        }),
    )
}
