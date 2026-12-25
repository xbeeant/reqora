//! Reqora GPUI native desktop entry point.
//!
//! Replaces the Tauri/WebView shell while keeping `reqora-core` as the sole
//! request engine. Startup config is read once, fail-fast, as in the Tauri shell.

use gpui_kit::*;
use reqora_gpui::ui::{AppView, CancelAction, CloseTabAction, ConsoleAction, NewTabAction, ProtocolDockAction, SaveAction, SearchAction, SendAction, SettingsAction, ThemeAction};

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
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            reqora_gpui::ui::widgets::apply_scrollbar_theme(cx, reqora_gpui::theme::ThemeMode::Light);
            cx.set_menus([
                Menu::new("Reqora").items([
                    MenuItem::action("设置…", SettingsAction),
                    MenuItem::separator(),
                    MenuItem::action("切换主题", ThemeAction),
                    ]),
                Menu::new("文件").items([
                    MenuItem::action("新建标签页", NewTabAction),
                    MenuItem::action("保存请求", SaveAction),
                    MenuItem::separator(),
                    MenuItem::action("关闭标签页", CloseTabAction),
                ]),
                Menu::new("请求").items([
                    MenuItem::action("发送请求", SendAction),
                    MenuItem::action("取消发送", CancelAction),
                    MenuItem::separator(),
                    MenuItem::action("协议面板", ProtocolDockAction),
                ]),
                Menu::new("视图").items([
                    MenuItem::action("搜索", SearchAction),
                    MenuItem::action("控制台", ConsoleAction),
                    MenuItem::action("协议面板", ProtocolDockAction),
                ]),
            ]);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
