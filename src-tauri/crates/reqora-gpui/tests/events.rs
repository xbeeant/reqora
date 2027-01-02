//! GPUI event-level tests (`TestApp`) for the native workbench.
//!
//! These tests drive real pointer and keyboard events through a headless GPUI
//! window and assert on the intents and published workspace state they produce.

use std::sync::{Arc, Mutex};

use gpui_kit::TestSupportExt;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, ClipboardItem, Context, Focusable, MouseButton, SharedString, StatefulInteractiveElement,
    TestAppContext, Window, div, px, size,
};
use reqora_gpui::state::{Intent, SideView};
use reqora_gpui::theme::ThemeMode;
use reqora_gpui::ui::context_menu::{ContextMenu, ContextMenuTarget, dispatch_open};
use reqora_gpui::ui::{Cx, RAIL_WIDTH, SaveAction, install_menus};
use reqora_gpui::workspace::{WorkspaceSnapshot, apply};

struct EventHarness {
    intents: Arc<Mutex<Vec<Intent>>>,
    focus_handle: gpui_kit::FocusHandle,
    focus_slot: Arc<Mutex<Option<gpui_kit::FocusHandle>>>,
    snap: WorkspaceSnapshot,
    menu: Option<ContextMenu>,
    menu_scroll: gpui_kit::ScrollHandle,
}

impl Render for EventHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Ok(mut slot) = self.focus_slot.lock() {
            *slot = Some(self.focus_handle.clone());
        }
        let _ = cx;
        let dispatch = Arc::new({
            let intents = self.intents.clone();
            move |intent: Intent| {
                if let Ok(mut list) = intents.lock() {
                    list.push(intent);
                }
            }
        }) as Arc<dyn Fn(Intent) + Send + Sync>;
        let cx = Cx {
            snap: &self.snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: Some(dispatch),
            inputs: &Default::default(),
            textareas: &Default::default(),
            var_menu: None,
            context_menu: self.menu.as_ref(),
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        let click_dispatch = cx.dispatch.clone();
        let menu_dispatch = cx.dispatch.clone();
        div()
            .id("harness-root")
            .test_support()
            .track_focus(&self.focus_handle)
            .w(px(800.))
            .h(px(600.))
            .key_context("Workspace")
            .on_action({
                let click_dispatch = click_dispatch.clone();
                move |_: &SaveAction, _: &mut Window, _: &mut App| {
                    if let Some(d) = &click_dispatch {
                        d(Intent::SaveRequest);
                    }
                }
            })
            .child(
                div()
                    .id("save-button")
                    .test_support()
                    .role(gpui_kit::Role::Button)
                    .aria_label("保存")
                    .p(px(8.))
                    .on_click(move |_: &gpui_kit::ClickEvent, _, _| {
                        if let Some(d) = &click_dispatch {
                            d(Intent::SaveRequest);
                        }
                    })
                    .child(SharedString::from("保存")),
            )
            .child(
                div()
                    .id("request-row")
                    .test_support()
                    .role(gpui_kit::Role::ListItem)
                    .aria_label("登录接口")
                    .p(px(8.))
                    .on_mouse_down(MouseButton::Right, move |event, _, _| {
                        dispatch_open(
                            &menu_dispatch,
                            ContextMenuTarget::Tab {
                                tab_id: "req-1".into(),
                                index: 0,
                                total: 1,
                            },
                            event.position,
                        );
                    })
                    .child(SharedString::from("登录接口")),
            )
            .children(reqora_gpui::ui::context_menu::overlay(
                &cx,
                self.menu.as_ref(),
                &self.menu_scroll,
            ))
    }
}

fn harness(
    cx: &mut TestAppContext,
    intents: Arc<Mutex<Vec<Intent>>>,
    focus_slot: Arc<Mutex<Option<gpui_kit::FocusHandle>>>,
) -> gpui_kit::AnyWindowHandle {
    cx.update(|cx| {
        gpui_kit::init(cx);
        install_menus(cx);
        cx.bind_keys([gpui_kit::KeyBinding::new(
            "cmd-s",
            SaveAction,
            Some("Workspace"),
        )]);
    });
    cx.add_window(|_window, cx| EventHarness {
        intents,
        focus_handle: cx.focus_handle(),
        focus_slot,
        snap: WorkspaceSnapshot::default(),
        menu: None,
        menu_scroll: gpui_kit::ScrollHandle::default(),
    })
    .into()
}

#[gpui_kit::test]
fn click_and_cmd_s_dispatch_save_request(cx: &mut TestAppContext) {
    let intents = Arc::new(Mutex::new(Vec::new()));
    let focus_slot = Arc::new(Mutex::new(None));
    let window = harness(cx, intents.clone(), focus_slot.clone());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("save-button").label(), Some("保存"));
        window.click("save-button", cx);
        if let Some(handle) = focus_slot.lock().unwrap().as_ref() {
            window.focus(handle, cx);
        }
        window.press("cmd-s", cx);
    })
    .unwrap();
    let intents = intents.lock().unwrap();
    assert_eq!(
        intents.len(),
        2,
        "click and cmd-s both dispatch SaveRequest"
    );
    assert!(
        intents
            .iter()
            .all(|intent| matches!(intent, Intent::SaveRequest))
    );
}

#[gpui_kit::test]
fn right_click_context_menu_is_single_sourced(cx: &mut TestAppContext) {
    let intents = Arc::new(Mutex::new(Vec::new()));
    let window = harness(cx, intents.clone(), Arc::new(Mutex::new(None)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("request-row", cx);
    })
    .unwrap();
    let intents = intents.lock().unwrap();
    let Some(Intent::OpenContextMenu(target, x, y)) = intents.first() else {
        panic!("right click must open the context menu");
    };
    assert!(matches!(**target, ContextMenuTarget::Tab { .. }));
    assert!(x.is_finite() && y.is_finite());
    // Menu state and open flag arrive in the exact same published snapshot.
    let next = smol::block_on(apply(
        1,
        WorkspaceSnapshot::default(),
        Intent::OpenContextMenu(target.clone(), *x, *y),
    ));
    assert!(next.context_menu_open);
    assert!(next.context_menu.is_some());
    let closed = smol::block_on(apply(2, next, Intent::CloseContextMenu));
    assert!(!closed.context_menu_open);
    assert!(closed.context_menu.is_none());
}

/// Long right-click menus (e.g. a tree request with many move targets) render
/// inside the shared overlay. The view keeps its `ScrollHandle` across frames:
/// recreating it per render reset the offset on the notify triggered by the
/// wheel event itself, so the menu never scrolled.
struct MenuScrollHarness {
    focus_handle: gpui_kit::FocusHandle,
    snap: WorkspaceSnapshot,
    menu: ContextMenu,
    menu_scroll: gpui_kit::ScrollHandle,
}

impl Render for MenuScrollHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let dispatch = Some(Arc::new(|_intent: Intent| {}) as Arc<dyn Fn(Intent) + Send + Sync>);
        let cx = Cx {
            snap: &self.snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch,
            inputs: &Default::default(),
            textareas: &Default::default(),
            var_menu: None,
            context_menu: Some(&self.menu),
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        div()
            .id("menu-scroll-harness")
            .test_support()
            .track_focus(&self.focus_handle)
            .w(px(800.))
            .h(px(600.))
            .children(reqora_gpui::ui::context_menu::overlay(
                &cx,
                Some(&self.menu),
                &self.menu_scroll,
            ))
    }
}

#[gpui_kit::test]
fn long_context_menu_scrolls_and_keeps_offset_across_frames(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let folders: Vec<String> = (0..40).map(|i| format!("folder-{i:02}")).collect();
    let menu = ContextMenu {
        target: ContextMenuTarget::TreeRequest {
            collection_id: "col-default".into(),
            request_id: "req-1".into(),
            request_name: "登录".into(),
            folder: "".into(),
            folders,
        },
        x: 80.,
        y: 40.,
        highlight: None,
    };
    let window = cx
        .add_window(|_window, cx| MenuScrollHarness {
            focus_handle: cx.focus_handle(),
            snap: WorkspaceSnapshot::default(),
            menu,
            menu_scroll: gpui_kit::ScrollHandle::default(),
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        // Sanity: the menu is capped at 320px, so the last folder starts far
        // below the visible panel.
        let panel = window.find("tree-context-menu").bounds();
        let before = window.find("reqora-menu-item:folder-35").bounds();
        assert!(
            before.origin.y > panel.bottom(),
            "long menu content should overflow the panel: {before:?} vs {panel:?}"
        );

        // Wheel down over the menu panel; rows must follow the scroll offset.
        window.scroll(
            "tree-context-menu",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
            cx,
        );
        let after = window.find("reqora-menu-item:folder-35").bounds();
        assert_eq!(
            after.origin.y - before.origin.y,
            px(-120.),
            "wheel scroll must move long menu rows"
        );

        // A plain re-render (as happens on the next frame) must keep the
        // offset instead of snapping back to the top.
        window.render_frame(cx);
        let rerendered = window.find("reqora-menu-item:folder-35").bounds();
        assert_eq!(
            rerendered.origin.y, after.origin.y,
            "scroll offset must persist across renders"
        );
    })
    .unwrap();
}

struct ShellLayoutHarness {
    snap: WorkspaceSnapshot,
    width: gpui_kit::Pixels,
    sidebar_split: gpui_kit::Entity<gpui_kit::component::resizable::ResizableState>,
}

impl Render for ShellLayoutHarness {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::resizable::{h_resizable, resizable_panel};
        self.width = window.viewport_size().width;
        let snap = self.snap.clone();
        let sidebar_cx = Cx {
            snap: &snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &Default::default(),
            textareas: &Default::default(),
            var_menu: None,
            context_menu: None,
            window_width: f32::from(self.width),
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        let first = RAIL_WIDTH + reqora_gpui::ui::sidebar_width(&snap);
        div().id("shell-harness").w_full().h(px(820.)).child(
            h_resizable("sidebar-main-split")
                .with_state(&self.sidebar_split)
                .child(
                    resizable_panel()
                        .size(px(first))
                        .size_range(px(RAIL_WIDTH + 240.)..px(RAIL_WIDTH + 440.))
                        .fixed()
                        .child(
                            div()
                                .flex()
                                .size_full()
                                .child(reqora_gpui::ui::sidebar::rail(&sidebar_cx))
                                .child(reqora_gpui::ui::sidebar::sidebar(&sidebar_cx)),
                        ),
                )
                .child(
                    resizable_panel().child(
                        div()
                            .id("main-pane-probe")
                            .test_support()
                            .size_full()
                            .bg(gpui_kit::rgb(0xffffff)),
                    ),
                ),
        )
    }
}

#[gpui_kit::test]
fn maximized_window_keeps_sidebar_and_main_pane_flush(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut snap = WorkspaceSnapshot {
        loading: false,
        ..Default::default()
    };
    snap.snapshot["settings"] = serde_json::json!({ "sidebarWidth": 272. });
    snap.snapshot["collections"] = serde_json::json!([{
        "id": "c1", "name": "集合", "items": [{
            "id": "r1", "name": "登录", "method": "GET", "url": "https://example.test", "folder": ""
        }]
    }]);
    let sidebar_split = cx.new(|_| Default::default());
    let window = cx
        .add_window(|_, _| ShellLayoutHarness {
            snap: snap.clone(),
            width: px(1100.),
            sidebar_split,
        })
        .into();
    cx.simulate_window_resize(window, size(px(1100.), px(820.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let initial_first = px(RAIL_WIDTH + reqora_gpui::ui::sidebar_width(&snap));
        let sidebar_right = window.find("collection-row-c1").bounds().right();
        let main_left = window.find("main-pane-probe").bounds().left();
        assert!(
            main_left == initial_first && sidebar_right < initial_first,
            "at initial size the main pane starts at the sidebar right edge: {main_left:?} vs {sidebar_right:?}"
        );
        assert_eq!(window.find("main-pane-probe").bounds().size.width, px(1100.) - initial_first);
    })
    .unwrap();

    cx.simulate_window_resize(window, size(px(1920.), px(1080.)));
    let window_handle = window;
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let initial_first = px(RAIL_WIDTH + reqora_gpui::ui::sidebar_width(&snap));
        let sidebar_right = window.find("collection-row-c1").bounds().right();
        let main = window.find("main-pane-probe").bounds();
        assert!(
            main.left() == initial_first && sidebar_right < initial_first,
            "after maximizing, the sidebar keeps its fixed width and main pane starts at its right edge without a gap: main_left={:?}, initial_first={initial_first:?}, sidebar_right={sidebar_right:?}",
            main.left()
        );
        assert_eq!(main.size.width, px(1920.) - initial_first);
        assert!(
            (main.right() - px(1920.)).abs() <= px(2.),
            "main pane fills to the right window edge, got right={:?}",
            main.right()
        );
    })
    .unwrap();
}

struct SidebarBadgeHarness {
    snap: WorkspaceSnapshot,
    mode: ThemeMode,
}

impl Render for SidebarBadgeHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let cx = Cx {
            snap: &self.snap,
            mode: self.mode,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &Default::default(),
            textareas: &Default::default(),
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        div()
            .id("badge-harness")
            .w(px(272.))
            .h(px(600.))
            .child(reqora_gpui::ui::sidebar::sidebar(&cx))
    }
}

#[gpui_kit::test]
fn folder_and_collection_badges_stay_right_aligned_on_hover(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut items = Vec::new();
    for index in 0..14 {
        let folder = if (10..13).contains(&index) {
            "OpenAI API/Chat"
        } else if index == 13 {
            "OpenAI API/Sub"
        } else {
            "OpenAI API"
        };
        items.push(serde_json::json!({
            "id": format!("r{index}"), "name": format!("接口 {index}"),
            "method": "GET", "url": "https://example.test", "folder": folder,
        }));
    }
    let mut snap = WorkspaceSnapshot::default();
    snap.snapshot["collections"] = serde_json::json!([{
        "id": "c1", "name": "默认集合", "items": items
    }]);
    let window = cx
        .add_window(|_, _| SidebarBadgeHarness {
            snap,
            mode: ThemeMode::Light,
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let right = px(272. - 6. - 8.);
        let col_badge = window.find("collection-badge-c1").bounds();
        let big_folder = window.find("folder-badge-c1-OpenAI API").bounds();
        let sub_a = window.find("folder-badge-c1-OpenAI API/Chat").bounds();
        let sub_b = window.find("folder-badge-c1-OpenAI API/Sub").bounds();
        for (name, b) in [
            ("collection", col_badge),
            ("OpenAI API (14)", big_folder),
            ("Chat", sub_a),
            ("Sub", sub_b),
        ] {
            assert!(
                (b.right() - right).abs() <= px(1.),
                "{name} badge must sit against the right edge {right:?}, got {b:?}"
            );
        }
        assert_eq!(
            big_folder.size.height, sub_a.size.height,
            "large and small folder badges share the same height"
        );

        // Hovering the folder row reveals the action button to the LEFT of
        // the badge without pushing the badge left.
        window.hover("folder-row-c1-OpenAI API", cx);
        window.render_frame(cx);
        let hovered_badge = window.find("folder-badge-c1-OpenAI API").bounds();
        assert!(
            (hovered_badge.right() - big_folder.right()).abs() <= px(0.5),
            "badge stays right-aligned when its hover button appears: before={big_folder:?}, after={hovered_badge:?}"
        );

        window.hover("collection-row-c1", cx);
        window.render_frame(cx);
        let hovered_col_badge = window.find("collection-badge-c1").bounds();
        assert!(
            (hovered_col_badge.right() - col_badge.right()).abs() <= px(0.5),
            "collection badge stays right-aligned on hover: before={col_badge:?}, after={hovered_col_badge:?}"
        );
        let badge_right = hovered_badge.right();
        window.render_frame(cx);
        assert_eq!(window.find("folder-badge-c1-OpenAI API").bounds().right(), badge_right);
    })
    .unwrap();
}

#[gpui_kit::test]
fn selected_tree_row_geometry_and_badges_do_not_shift_between_states(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let items = serde_json::json!([
        { "id": "req-active", "name": "聊天补全 Chat Completions", "method": "POST", "url": "https://example.test/v1", "folder": "Completions" },
        { "id": "req-other", "name": "向量嵌入 Embeddings", "method": "POST", "url": "https://example.test/v2", "folder": "Completions" },
        { "id": "req-third", "name": "模型列表 Models", "method": "GET", "url": "https://example.test/v3", "folder": "Completions" },
    ]);
    let mut snap = WorkspaceSnapshot {
        active_tab: Some("req-active".into()),
        ..Default::default()
    };
    snap.snapshot["collections"] = serde_json::json!([{
        "id": "c1", "name": "OpenAI 接口集", "items": items, "folders": ["Completions"]
    }]);

    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update(|cx| {
            reqora_gpui::ui::widgets::apply_scrollbar_theme(cx, mode);
        });
        let p = reqora_gpui::theme::palette(mode);
        assert_ne!(p.selection_bg, p.brand[5]);
        assert_ne!(p.surface_hover, p.selection_bg);
        cx.update(|cx| {
            let theme = gpui_kit::component::Theme::global(cx);
            assert_eq!(theme.colors.list_active, p.selection_bg.into());
            assert_eq!(theme.colors.list_hover, p.surface_hover.into());
            assert_eq!(
                theme.colors.list_active_border.a, 0.,
                "component list selection never draws a blue outline"
            );
            assert_eq!(theme.colors.table_active_border.a, 0.);
            assert_eq!(
                theme.colors.accent,
                p.hover.into(),
                "component menu hover uses faint hover tint"
            );
            assert_eq!(
                theme.colors.accent_foreground,
                p.ink.into(),
                "menu hover foreground never inverts to white"
            );
        });

        let window = cx
            .add_window(|_, _| SidebarBadgeHarness {
                snap: snap.clone(),
                mode,
            })
            .into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let active_row = window.find("reqora-request-row-element:req-active").bounds();
            let idle_row = window.find("reqora-request-row-element:req-other").bounds();
            assert!(
                (active_row.size.height - idle_row.size.height).abs() <= px(0.5),
                "{mode:?}: selected and idle rows must share the same height: active={active_row:?}, idle={idle_row:?}"
            );
            assert!(
                (active_row.size.width - idle_row.size.width).abs() <= px(0.5),
                "{mode:?}: selected and idle rows must share the same width"
            );

            window.click("reqora-request-row-element:req-active", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("reqora-request-row-element:req-active").bounds(),
                active_row,
                "{mode:?}: click/focus must not alter row geometry"
            );

            let folder_badge_before = window.find("folder-badge-c1-Completions").bounds();
            window.hover("folder-row-c1-Completions", cx);
            window.render_frame(cx);
            let folder_badge_after = window.find("folder-badge-c1-Completions").bounds();
            assert!(
                (folder_badge_before.right() - folder_badge_after.right()).abs() <= px(0.5)
                    && (folder_badge_before.left() - folder_badge_after.left()).abs() <= px(0.5),
                "{mode:?}: hovering folder row never pushes its badge"
            );
        })
        .unwrap();
    }
}

struct CodeTabHarness {
    snap: WorkspaceSnapshot,
    intents: Arc<Mutex<Vec<Intent>>>,
}

impl Render for CodeTabHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let dispatch = {
            let intents = self.intents.clone();
            Arc::new(move |intent: Intent| {
                intents.lock().unwrap().push(intent);
            }) as Arc<dyn Fn(Intent) + Send + Sync>
        };
        let cx = Cx {
            snap: &self.snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Curl,
            show_console: false,
            stacked: false,
            dispatch: Some(dispatch),
            inputs: &Default::default(),
            textareas: &Default::default(),
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        div()
            .id("code-harness")
            .w(px(900.))
            .h(px(600.))
            .child(reqora_gpui::ui::code_view::code_tab(&cx))
    }
}

#[gpui_kit::test]
fn code_tab_manage_button_matches_select_and_copy_height_and_dispatches(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let intents = Arc::new(Mutex::new(Vec::new()));
    let window = cx
        .add_window(|_, _| CodeTabHarness {
            snap: WorkspaceSnapshot::default(),
            intents: intents.clone(),
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let select_h = window.find("code-target-select").bounds().size.height;
        let manage_wrap = window.find("code-manage-templates-wrap").bounds();
        let manage_h = manage_wrap.size.height;
        let copy_h = window.find("code-copy").bounds().size.height;
        assert_eq!(select_h, px(28.));
        assert_eq!(
            manage_h, select_h,
            "manage templates button must match the code target dropdown height"
        );
        assert_eq!(
            copy_h, select_h,
            "manage templates button must match the copy button height"
        );
        window.click("code-manage-templates-wrap", cx);
    })
    .unwrap();
    assert!(
        intents
            .lock()
            .unwrap()
            .iter()
            .any(|intent| matches!(intent, Intent::OpenModal(name) if name == "code-template")),
        "manage templates button still opens the code template modal"
    );
}

#[test]
fn sse_stream_helpers_detect_stream_true_requests() {
    assert!(reqora_gpui::engine::should_use_stream(&serde_json::json!({
        "stream": "auto",
        "headers": [],
        "url": "https://api.openai.com/v1/chat/completions",
        "body": { "type": "json", "content": "{ \"model\": \"gpt-4o\", \"stream\": true }" },
    })));
    assert!(reqora_gpui::engine::should_use_stream(&serde_json::json!({
        "stream": "auto",
        "headers": [{ "key": "Accept", "value": "text/event-stream", "enabled": true }],
        "url": "https://api.example.com/sse",
    })));
    assert!(!reqora_gpui::engine::should_use_stream(
        &serde_json::json!({
            "stream": "off",
            "body": { "type": "json", "content": "{\"stream\":true}" },
        })
    ));
    assert!(!reqora_gpui::engine::should_use_stream(
        &serde_json::json!({
            "stream": "auto",
            "body": { "type": "json", "content": "{\"stream\":false}" },
        })
    ));
}

#[test]
fn workspace_publishes_live_sse_progress_before_request_completion() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    fn write_chunk(stream: &mut std::net::TcpStream, payload: &str) {
        let frame = format!("{:x}\r\n{payload}\r\n", payload.len());
        stream.write_all(frame.as_bytes()).unwrap();
        stream.flush().unwrap();
    }
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")
            .unwrap();
        write_chunk(&mut stream, "data: {\"v\":\"first\"}\n\n");
        // Keep the connection open until the test observes the live frame.
        let _ = release_rx.recv_timeout(Duration::from_secs(10));
        write_chunk(&mut stream, "data: {\"v\":\"second\"}\n\n");
        stream.write_all(b"0\r\n\r\n").unwrap();
        stream.flush().unwrap();
    });

    let mut ws = reqora_gpui::workspace::Workspace::start();
    let rx = ws.subscribe();
    // Drain initial snapshot publications.
    while rx.try_recv().is_ok() {}

    ws.dispatch(Intent::SetDraftField(
        "url".into(),
        format!("http://{addr}/sse"),
    ));
    ws.dispatch(Intent::SetDraftField("stream".into(), "auto".into()));
    ws.dispatch(Intent::SetBodyContent(
        "{\"model\":\"test\",\"stream\":true}".into(),
    ));
    ws.dispatch(Intent::SendCurrent);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut live_snapshot: Option<WorkspaceSnapshot> = None;
    while Instant::now() < deadline {
        if let Ok(snap) = rx.recv_timeout(Duration::from_millis(50))
            && snap.is_sending
            && snap.response.as_ref().is_some_and(|resp| {
                resp.get("sseFrames")
                    .and_then(|f| f.as_array())
                    .map(Vec::len)
                    == Some(1)
            })
        {
            live_snapshot = Some((*snap).clone());
            break;
        }
    }
    let live = live_snapshot.expect("first SSE frame must be published before the stream ends");
    assert_eq!(live.response_tab, "sse");
    assert!(!reqora_gpui::ui::response::response_loading(&live));
    let merged = reqora_gpui::ui::sse::merge_frames(
        &reqora_gpui::ui::sse::SseMergeConfig::default(),
        &reqora_gpui::ui::sse::frames_for_response(live.response.as_ref().unwrap()),
    );
    assert_eq!(merged.frames[0].data, "{\"v\":\"first\"}");
    assert_eq!(merged.frames[0].seq, 1);

    release_tx.send(()).unwrap();
    let settle_deadline = Instant::now() + Duration::from_secs(5);
    let mut settled: Option<WorkspaceSnapshot> = None;
    while Instant::now() < settle_deadline {
        if let Ok(snap) = rx.recv_timeout(Duration::from_millis(50))
            && !snap.is_sending
            && snap.response.as_ref().is_some_and(|resp| {
                resp.get("sseFrames")
                    .and_then(|f| f.as_array())
                    .map(Vec::len)
                    == Some(2)
            })
        {
            settled = Some((*snap).clone());
            break;
        }
    }
    let settled = settled.expect("completed stream merges into a two-frame response");
    assert_eq!(settled.response.as_ref().unwrap()["sseStreaming"], false);
    assert!(
        settled.response.as_ref().unwrap()["timeMs"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    ws.close();
}

struct ModalFocusHarness {
    modal_focus: gpui_kit::FocusHandle,
    background_before: gpui_kit::FocusHandle,
    background_after: gpui_kit::FocusHandle,
    input: gpui_kit::Entity<gpui_kit::component::input::InputState>,
    input_focus_slot: Arc<Mutex<Option<gpui_kit::FocusHandle>>>,
    snap: WorkspaceSnapshot,
}

impl Render for ModalFocusHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Ok(mut slot) = self.input_focus_slot.lock() {
            *slot = Some(self.input.read(cx).focus_handle(cx));
        }
        let inputs = std::collections::HashMap::from([(
            "modal:collection.create.name".to_string(),
            self.input.clone(),
        )]);
        let cx = Cx {
            snap: &self.snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &inputs,
            textareas: &Default::default(),
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        div()
            .id("modal-focus-harness")
            .test_support()
            .tab_group()
            .w(px(1000.))
            .h(px(800.))
            .child(
                div()
                    .id("background-before")
                    .test_support()
                    .tab_index(0)
                    .track_focus(&self.background_before),
            )
            .child(reqora_gpui::ui::modals::modal_overlay_with_focus(
                &cx,
                &self.modal_focus,
            ))
            .child(
                div()
                    .id("background-after")
                    .test_support()
                    .tab_index(0)
                    .track_focus(&self.background_after),
            )
    }
}

#[gpui_kit::test]
fn modal_focus_trap_cycles_in_dialog_and_never_enters_background(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let modal_focus = cx.update(|cx| cx.focus_handle());
    let background_before = cx.update(|cx| cx.focus_handle());
    let background_after = cx.update(|cx| cx.focus_handle());
    let background_before_for_assert = background_before.clone();
    let background_after_for_assert = background_after.clone();
    let input_focus_slot = Arc::new(Mutex::new(None));
    let input_focus_slot_for_window = input_focus_slot.clone();
    let snap = WorkspaceSnapshot {
        modal: "collection-create".into(),
        ..Default::default()
    };
    let window = cx
        .add_window(|window, cx| {
            let input = cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx)
                    .default_value("dialog input")
            });
            ModalFocusHarness {
                modal_focus: modal_focus.clone(),
                background_before,
                background_after,
                input,
                input_focus_slot: input_focus_slot_for_window,
                snap,
            }
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("in-modal:collection.create.name").is_some(),
            "the dialog input must be mounted"
        );
        let input_focus = input_focus_slot
            .lock()
            .unwrap()
            .clone()
            .expect("dialog input focus handle");
        window.focus(&input_focus, cx);
        window.render_frame(cx);
        assert_eq!(
            gpui_kit::base::active_focus_trap(window, cx),
            Some(modal_focus.clone()),
            "the rendered dialog must register the active focus trap"
        );
        assert!(
            modal_focus.contains_focused(window, cx),
            "the actual dialog input must sit inside the focus trap"
        );
        for step in 0..12 {
            window.press("tab", cx);
            let focused = window.focused(cx);
            assert_ne!(
                focused,
                Some(background_before_for_assert.clone()),
                "Tab step {step} entered the background control before the dialog"
            );
            assert_ne!(
                focused,
                Some(background_after_for_assert.clone()),
                "Tab step {step} entered the background control after the dialog"
            );
            assert!(
                modal_focus.contains_focused(window, cx),
                "Tab step {step} escaped the modal focus trap"
            );
        }
        for step in 0..12 {
            window.press("shift-tab", cx);
            assert!(
                modal_focus.contains_focused(window, cx),
                "Shift-Tab step {step} escaped the modal focus trap"
            );
        }
    })
    .unwrap();

    cx.simulate_window_resize(window, size(px(320.), px(240.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("in-modal:collection.create.name").is_some(),
            "the dialog input must survive a live resize to a narrow viewport"
        );
        assert!(
            modal_focus.contains_focused(window, cx),
            "resizing must not move focus out of the modal trap"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn unicode_clipboard_paste_reaches_the_real_modal_input(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let modal_focus = cx.update(|cx| cx.focus_handle());
    let background_before = cx.update(|cx| cx.focus_handle());
    let background_after = cx.update(|cx| cx.focus_handle());
    let input_focus_slot = Arc::new(Mutex::new(None));
    let input_focus_slot_for_window = input_focus_slot.clone();
    let input_entity: Arc<Mutex<Option<gpui_kit::Entity<gpui_kit::component::input::InputState>>>> =
        Arc::new(Mutex::new(None));
    let input_entity_for_window = input_entity.clone();
    let snap = WorkspaceSnapshot {
        modal: "collection-create".into(),
        ..Default::default()
    };
    let window = cx
        .add_window(|window, cx| {
            let input = cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx).default_value("")
            });
            *input_entity_for_window.lock().unwrap() = Some(input.clone());
            ModalFocusHarness {
                modal_focus: modal_focus.clone(),
                background_before,
                background_after,
                input,
                input_focus_slot: input_focus_slot_for_window,
                snap,
            }
        })
        .into();
    let input_entity = input_entity.lock().unwrap().clone().expect("input entity");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let input_focus = input_focus_slot
            .lock()
            .unwrap()
            .clone()
            .expect("dialog input focus handle");
        window.focus(&input_focus, cx);
        window.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("粘贴😀👩‍💻".into()));
        window.press("secondary-v", cx);
        assert_eq!(input_entity.read(cx).value(), "粘贴😀👩‍💻");
    })
    .unwrap();
}

struct SyncModeModalHarness {
    focus_handle: gpui_kit::FocusHandle,
    git_dir: gpui_kit::Entity<gpui_kit::component::input::InputState>,
    commit_message: gpui_kit::Entity<gpui_kit::component::input::InputState>,
    snap: WorkspaceSnapshot,
}

impl Render for SyncModeModalHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let inputs = std::collections::HashMap::from([
            ("modal:gitSyncDir".to_string(), self.git_dir.clone()),
            (
                "modal:gitCommitMessage".to_string(),
                self.commit_message.clone(),
            ),
        ]);
        let cx = Cx {
            snap: &self.snap,
            mode: ThemeMode::Light,
            view: SideView::Apis,
            detail_tab: reqora_gpui::state::DetailTab::Debug,
            editor_tab: reqora_gpui::state::EditorTab::Params,
            response_tab: reqora_gpui::state::ResponseTab::Body,
            show_console: false,
            stacked: false,
            dispatch: None,
            inputs: &inputs,
            textareas: &Default::default(),
            var_menu: None,
            context_menu: None,
            window_width: 1280.,
            window_height: 820.,
            split_h: None,
            split_v: None,
        };
        div()
            .id("sync-modal-harness")
            .test_support()
            .track_focus(&self.focus_handle)
            .w(px(1000.))
            .h(px(800.))
            .child(reqora_gpui::ui::modals::modal_overlay(&cx))
    }
}

#[gpui_kit::test]
fn sync_mode_modal_mounts_its_registered_inputs(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let focus_handle = cx.update(|cx| cx.focus_handle());
    let mut snap = WorkspaceSnapshot {
        modal: "sync-mode".into(),
        sync_mode: "git".into(),
        ..Default::default()
    };
    snap.modal_fields
        .insert("gitSyncDir".into(), "/tmp/reqora-sync".into());
    snap.modal_fields
        .insert("gitCommitMessage".into(), "sync all changes".into());
    let window = cx
        .add_window(|window, cx| SyncModeModalHarness {
            focus_handle,
            git_dir: cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx)
                    .default_value("/tmp/reqora-sync")
            }),
            commit_message: cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx)
                    .default_value("sync all changes")
            }),
            snap,
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("in-modal:gitSyncDir").is_some());
        assert!(window.try_find("in-modal:gitCommitMessage").is_some());
    })
    .unwrap();
}
