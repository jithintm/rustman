mod app;
mod codegen;
mod grpc;
mod http;
mod model;
mod store;

fn main() -> eframe::Result {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rustman — API Client")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 600.0])
            .with_titlebar_shown(false)
            .with_fullsize_content_view(true)
            .with_title_shown(false),
        ..Default::default()
    };

    eframe::run_native(
        "Rustman",
        native_options,
        Box::new(|cc| Ok(Box::new(app::RustmanApp::new(cc)))),
    )
}
