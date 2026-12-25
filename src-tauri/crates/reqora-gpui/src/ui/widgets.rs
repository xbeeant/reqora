//! Shared GPUI primitives built from the Web design tokens. All controls emit
//! intents through the `Cx` dispatcher; none of them do IO directly.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClipboardItem, Div, ElementId, SharedString, Window, div, px};
use serde_json::Value;

use crate::state::Intent;
use crate::theme::{Palette, ThemeMode, palette};

use super::Cx;

pub type ClickFn = std::sync::Arc<dyn Fn() + Send + Sync>;

pub fn label(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    div().child(
        gpui_kit::component::label::Label::new(text)
            .text_size(px(size))
            .text_color(color),
    )
}

pub fn mono(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    div().font_family("Menlo").child(
        gpui_kit::component::label::Label::new(text)
            .text_size(px(size))
            .text_color(color),
    )
}

pub fn wrap(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    div().child(
        gpui_kit::component::label::Label::new(text)
            .text_size(px(size))
            .text_color(color),
    )
}

pub fn hoverable(element: Div, p: &Palette) -> Div {
    use gpui_kit::StyleRefinement;
    let hover_color = p.hover;
    element.hover(move |style| StyleRefinement {
        background: Some(gpui_kit::Fill::Color(hover_color.into())),
        ..style
    })
}

pub fn apply_click(mut element: Div, handler: Option<ClickFn>) -> Div {
    if let Some(handler) = handler {
        element.interactivity().on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| handler(),
        );
    }
    element
}

/// Click handler that can inspect the `App` (clipboard, focus, ...).
pub fn apply_click_app(mut element: Div, handler: impl Fn(&mut gpui_kit::App) + 'static) -> Div {
    element.interactivity().on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, app: &mut gpui_kit::App| {
        handler(app);
    });
    element
}

/// Click handler that can inspect the mouse event (double clicks).
pub fn apply_click_event(
    mut element: Div,
    handler: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::App) + 'static,
) -> Div {
    element.interactivity().on_click(move |event: &gpui_kit::ClickEvent, _: &mut Window, app: &mut gpui_kit::App| {
        handler(event, app);
    });
    element
}

pub fn on_intent(cx: &Cx<'_>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Option<ClickFn> {
    cx.dispatch.as_ref().map(|dispatch| {
        let dispatch = std::sync::Arc::clone(dispatch);
        std::sync::Arc::new(move || dispatch(make())) as ClickFn
    })
}

pub fn on_intents(
    cx: &Cx<'_>,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> Option<ClickFn> {
    cx.dispatch.as_ref().map(|dispatch| {
        let dispatch = std::sync::Arc::clone(dispatch);
        std::sync::Arc::new(move || {
            for intent in make() {
                dispatch(intent);
            }
        }) as ClickFn
    })
}

pub fn clickable(cx: &Cx<'_>, element: Div, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    apply_click(hoverable(element, &palette(cx.mode)), on_intent(cx, make))
}

pub fn clickable_many(
    cx: &Cx<'_>,
    element: Div,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> Div {
    apply_click(hoverable(element, &palette(cx.mode)), on_intents(cx, make))
}

pub fn copy_clickable(text: String, element: Div, p: &Palette, tip: &'static str) -> Div {
    let _ = tip;
    apply_click_app(hoverable(element, p), move |app| {
        app.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    })
}

pub fn save_clickable(file: String, content: String, element: Div, p: &Palette, dispatch: Option<std::sync::Arc<dyn Fn(Intent) + Send + Sync>>) -> Div {
    let handler = dispatch.map(|d| {
        std::sync::Arc::new(move || d(Intent::SaveExport(file.clone(), content.clone()))) as ClickFn
    });
    apply_click(hoverable(element, p), handler)
}

pub fn button(cx: &Cx<'_>, id: impl Into<ElementId>, text: impl Into<SharedString>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Button {
    let mut b = Button::new(id).label(text).secondary();
    if let Some(h) = on_intent(cx, make) {
        b = b.on_click(move |_, _, _| h());
    }
    b
}

pub fn primary_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Button {
    let mut b = Button::new(id).label(text).primary();
    if let Some(h) = on_intent(cx, make) {
        b = b.on_click(move |_, _, _| h());
    }
    b
}

pub fn danger_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> Button {
    let mut b = Button::new(id).label(text).danger();
    if let Some(h) = on_intent(cx, make) {
        b = b.on_click(move |_, _, _| h());
    }
    b
}

/// Compact chip/toggle rendered as a Div so it can be used in dense toolbars.
pub fn chip(cx: &Cx<'_>, text: impl Into<SharedString>, active: bool, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    let cell = div().px(px(8.)).py(px(4.)).rounded(px(5.))
        .border_1().border_color(if active { p.brand[3] } else { p.border })
        .bg(if active { p.brand[0] } else { p.surface_muted })
        .child(label(text, 10.5, if active { p.brand[5] } else { p.ink_soft }));
    clickable(cx, cell, make)
}

pub fn pill(text: impl Into<SharedString>, color: gpui_kit::Rgba, bg: gpui_kit::Rgba) -> Div {
    div().px(px(6.)).py(px(1.5)).rounded(px(4.)).bg(bg)
        .child(label(text, 9.5, color))
}

pub fn status_pill(status: u64, mode: ThemeMode) -> Div {
    let p = palette(mode);
    let ok = (200..300).contains(&status);
    pill(format!("{status}"), if ok { p.ok } else { p.danger }, if ok { p.ok_soft } else { p.danger_soft })
}

pub fn section_title(title: impl Into<SharedString>, p: &Palette) -> Div {
    div().h(px(30.)).flex().items_center().justify_between().px(px(10.))
        .child(label(title, 10., p.ink_faint))
}

pub fn empty_state(title: &str, hint: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    div().flex_1().min_h(px(90.)).flex().flex_col().items_center().justify_center().gap(px(6.)).p(px(16.))
        .child(div().text_size(px(13.)).child(label(title, 13., p.ink_soft)))
        .child(div().text_size(px(11.)).child(label(hint, 11., p.ink_faint)))
}

pub fn card(p: &Palette) -> Div {
    div().p(px(10.)).rounded(px(8.)).border_1().border_color(p.border).bg(p.surface)
}

pub fn input_box(cx: &Cx<'_>, id: &str, placeholder: &str, height: f32) -> Div {
    let p = palette(cx.mode);
    cx.inputs.get(id).map(|state| {
        div().h(px(height)).px(px(7.)).flex().items_center().rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(Input::new(state).id(format!("in-{id}")).h(px(height - 4.)).flex_1())
    }).unwrap_or_else(|| {
        div().h(px(height)).px(px(7.)).flex().items_center().rounded(px(6.))
            .border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(placeholder, 11., p.ink_faint))
    })
}

pub fn area_box(cx: &Cx<'_>, id: &str, height: f32) -> Div {
    let p = palette(cx.mode);
    cx.textareas.get(id).map(|state| {
        div().h(px(height)).px(px(7.)).py(px(4.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.code_bg)
            .child(Textarea::new(state).h(px(height - 10.)).w_full())
    }).unwrap_or_else(|| {
        div().h(px(height)).p(px(8.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.code_bg)
            .child(label("多行编辑", 10.5, p.ink_faint))
    })
}

pub fn field(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    input_box(cx, id, placeholder, 30.)
}

pub fn field_row(cx: &Cx<'_>, title: &str, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    div().flex().items_center().gap(px(8.))
        .child(div().w(px(112.)).flex_shrink_0().child(label(title, 10.5, p.ink_soft)))
        .child(div().flex_1().min_w(px(0.)).child(field(cx, id, placeholder)))
}

pub fn area_row(cx: &Cx<'_>, title: &str, id: &str, height: f32) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(4.))
        .child(label(title, 10.5, p.ink_soft))
        .child(area_box(cx, id, height))
}

pub fn modal_field(cx: &Cx<'_>, key: &str, title: &str, placeholder: &str, height: Option<f32>) -> Div {
    let id = format!("modal:{key}");
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(3.))
        .child(label(title, 10.5, p.ink_soft))
        .child(match height {
            Some(h) if is_textarea_key(key) => area_box(cx, &id, h),
            _ => field(cx, &id, placeholder),
        })
}

pub fn is_textarea_key(key: &str) -> bool {
    matches!(key,
        "import.text" | "env.import.text" | "curl.text" | "bulk.text" | "ai.prompt"
        | "mock.rule.body" | "model.gen.sample" | "doc.create.body" | "step.dbSql"
        | "proto.tcp.payload" | "grpc.message" | "mcp.args"
    )
}

pub fn result_box(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(value) = &cx.snap.protocol_result else { return div() };
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    div().max_h(px(150.)).scroll_y().p(px(8.)).rounded(px(6.))
        .border_1().border_color(p.border).bg(p.code_bg)
        .child(mono(text.chars().take(1200).collect::<String>(), 10., p.code_ink))
}

pub fn toast_bar(cx: &Cx<'_>) -> Div {
    let Some(toast) = &cx.snap.toast else { return div() };
    let p = palette(cx.mode);
    let level = toast.get("level").and_then(Value::as_str).unwrap_or("ok");
    let (fg, bg) = match level {
        "warn" => (p.warn, p.warn_soft),
        "error" => (p.danger, p.danger_soft),
        _ => (p.ok, p.ok_soft),
    };
    let text = toast.get("text").and_then(Value::as_str).unwrap_or("");
    let close = clickable(cx, div().px(px(6.)).child(label("×", 12., fg)), || Intent::DismissToast);
    div().absolute().bottom(px(38.)).right(px(16.))
        .px(px(12.)).py(px(8.)).rounded(px(8.)).border_1().border_color(fg).bg(bg)
        .flex().items_center().gap(px(12.))
        .child(label(text, 11., fg))
        .child(close)
}

pub fn kbd(text: &str, p: &Palette) -> Div {
    div().px(px(5.)).py(px(1.)).rounded(px(4.)).border_1().border_color(p.border).bg(p.surface_muted)
        .child(label(text, 9.5, p.ink_faint))
}

pub fn input_focus_ring(p: &Palette) -> gpui_kit::Rgba {
    p.brand[4]
}

pub fn any_child(element: Div) -> AnyElement {
    element.into_any_element()
}

/// Minimal vertical scroll styling that keeps the concrete `Div` type (so
/// callers can keep building `Div` trees). `gpui-component`'s scrollbar wrapper
/// changes the type to `Scrollable<Div>`.
pub trait ScrollExt: gpui_kit::Styled + Sized {
    fn scroll_y(mut self) -> Self {
        self.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        self
    }
}

impl<T: gpui_kit::Styled> ScrollExt for T {}
