//! Reqora GPUI native desktop entry point.
//!
//! Replaces the Tauri/WebView shell while keeping `reqora-core` as the sole
//! request engine. Startup config is read once, fail-fast, as in the Tauri shell.

use gpui_kit::*;
use reqora_gpui::ui::AppView;

fn main() {
    let _config = match reqora_core::config::Config::from_env() {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{}", serde_json::json!({
                "level": "error",
                "event": "config.invalid",
                "request_id": "startup",
                "detail": message,
            }));
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            reqora_gpui::ui::widgets::apply_scrollbar_theme(cx, reqora_gpui::theme::ThemeMode::Light);
            reqora_gpui::ui::install_menus(cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Reqora".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AppView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
