mod app;
mod model;
mod renderer;

use std::path::PathBuf;

use app::IcViewApp;

fn main() -> eframe::Result<()> {
    env_logger::init();
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("ICView — прототип")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "ICView",
        options,
        Box::new(move |context| Ok(Box::new(IcViewApp::new(context, paths)))),
    )
}
