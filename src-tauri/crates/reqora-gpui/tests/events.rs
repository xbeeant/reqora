//! GPUI event-level tests (`TestApp`) for the native workbench.
//!
//! These tests drive real pointer and keyboard events through a headless GPUI
//! window and assert on the intents and published workspace state they produce.

use std::sync::{Arc, Mutex};

use gpui_kit::TestSupportExt;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, Context, MouseButton, SharedString, StatefulInteractiveElement, TestAppContext, Window,
    div, px,
};
use reqora_gpui::state::{Intent, SideView};
use reqora_gpui::theme::ThemeMode;
use reqora_gpui::ui::context_menu::{ContextMenu, ContextMenuTarget, dispatch_open};
use reqora_gpui::ui::{Cx, SaveAction, install_menus};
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
