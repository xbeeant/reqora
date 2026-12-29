#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Reqora GPUI native desktop entry point.
//!
//! Replaces the Tauri/WebView shell while keeping `reqora-core` as the sole
//! request engine. Startup config is read once, fail-fast, as in the Tauri shell.

use gpui_kit::*;
use reqora_gpui::ui::AppView;

/// Report a fatal startup failure and exit.
///
/// Release GUI builds have no attached console (and on Windows the `windows`
/// subsystem detaches stdout/stderr entirely), so in addition to `eprintln!`
/// this appends the structured entry to `~/.reqora/logs/startup.log` and, in
/// release builds, shows a native error dialog instead of failing silently.
fn report_startup_failure(event: &str, detail: &str, exit_code: i32) -> ! {
    let entry = serde_json::json!({
        "level": "error",
        "event": event,
        "request_id": "startup",
        "detail": detail,
    });
    eprintln!("{entry}");

    let log_dir = reqora_lib::paths::app_data_dir().map(|dir| dir.join("logs"));
    if let Ok(log_dir) = log_dir
        && std::fs::create_dir_all(&log_dir).is_ok()
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("startup.log"))
    {
        use std::io::Write as _;
        let _ = writeln!(file, "{entry}");
    }

    #[cfg(not(debug_assertions))]
    {
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Reqora 启动失败")
            .set_description(detail)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }

    std::process::exit(exit_code);
}

fn main() {
    let _config = match reqora_core::config::Config::from_env() {
        Ok(config) => config,
        Err(message) => report_startup_failure("config.invalid", &message, 1),
    };
    let _instance_lock = match reqora_gpui::instance_lock::acquire_instance_lock() {
        Ok(lock) => lock,
        Err(message) => report_startup_failure("instance.lock", &message, 2),
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            reqora_gpui::ui::widgets::apply_scrollbar_theme(
                cx,
                reqora_gpui::theme::ThemeMode::Light,
            );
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
