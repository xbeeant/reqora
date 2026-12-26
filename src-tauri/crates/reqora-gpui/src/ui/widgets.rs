//! Shared GPUI primitives built from the Web design tokens. All controls emit
//! intents through the `Cx` dispatcher; none of them do IO directly.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::{ScrollbarAxis, ScrollableElement};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnimationExt, AnyElement, BoxShadow, ClipboardItem, Div, ElementId, SharedString,
    Window, div, hsla, px,
};
use serde_json::Value;

use crate::state::Intent;
use crate::i18n::{data_text, localize_text};
use crate::theme::{Palette, ThemeMode, palette};

use super::Cx;

use std::cell::Cell;

thread_local! {
    static LABEL_SEQ: Cell<u64> = const { Cell::new(0) };
    static WIDGET_SEQ: Cell<u64> = const { Cell::new(0) };
}

/// Reset the per-frame label and widget id sequences at the start of each
/// render pass.
pub fn reset_label_ids() {
    LABEL_SEQ.with(|seq| seq.set(0));
    WIDGET_SEQ.with(|seq| seq.set(0));
}

/// GPUI only registers `.on_click` listeners for elements that have an
/// `ElementId`: the pending mouse-down state lives in the element's global
/// state, keyed by that id. `widgets::clickable*` are built on plain `div()`s,
/// so each clickable needs its own stable-per-frame id or the click handlers
/// are silently dropped. A render-order sequence keeps ids unique and stable.
fn next_widget_id() -> ElementId {
    let seq = WIDGET_SEQ.with(|seq| {
        let value = seq.get();
        seq.set(value + 1);
        value
    });
    ElementId::NamedInteger("reqora-widget".into(), seq)
}

/// Number of clickable widget ids consumed in the current frame. Tests use
/// this to prove each interactive surface got the element ids GPUI needs to
/// register its click listeners.
#[cfg(test)]
pub fn widget_id_count() -> u64 {
    WIDGET_SEQ.with(|seq| seq.get())
}

/// GPUI identifies a11y nodes by their element-id path. `Label::new` defaults
/// to a code-location id, so every label built through these helpers would
/// share one id and trip the debug duplicate-node assertion as soon as two
/// labels sit under the same parent. A render-order sequence keeps each id
/// unique and stable across frames.
fn next_label_id() -> ElementId {
    let seq = LABEL_SEQ.with(|seq| {
        let value = seq.get();
        seq.set(value + 1);
        value
    });
    ElementId::NamedInteger("reqora-label".into(), seq)
}

// ---------------------------------------------------------------------------
// Visual tokens mirrored from Web `src/index.css`
// ---------------------------------------------------------------------------

use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::Icon;
use gpui_kit::assets::IconName;

/// Vector icon (Lucide catalog bundled with gpui-kit-assets, same visual
/// family as Web). Replaces every Unicode glyph in the native shell.
pub fn icon(name: IconName, size: f32, color: gpui_kit::Rgba) -> Div {
    div().w(px(size)).h(px(size)).flex().items_center().justify_center()
        .child(Icon::new(name).size(px(size)).text_color(color))
}

/// Checkbox glyph built from Lucide `SquareCheck` / `Square` vectors.
pub fn checkbox(checked: bool, p: &Palette) -> Div {
    icon(
        if checked { IconName::SquareCheck } else { IconName::Square },
        12.,
        if checked { p.brand[5] } else { p.ink_faint },
    )
}

/// Close / delete vector button (`X`).
pub fn close_icon(cx: &Cx<'_>, size: f32, color: gpui_kit::Rgba) -> Div {
    clickable(cx, icon(IconName::X, size, color), || Intent::CloseModal)
}

/// Focus-visible ring (Web `:focus-visible` equivalent) for keyboard-focused
/// containers. Painted as a 2px brand ring outside the element border.
pub fn focus_visible(element: Div, p: &Palette) -> Div {
    let ring = p.brand[4];
    element.focus(move |style| {
        style
            .border_color(ring)
            .shadow(vec![BoxShadow::new(px(0.), px(0.), hsla(0.58, 0.98, 0.60, 0.40))
                .spread_radius(px(2.))])
    })
}

/// Reqora `BrandMark` from `src/components/BrandMark.tsx`: a request going
/// out and a response coming back, on the `#0B84FF` rounded square.
pub fn brand_mark(size: f32) -> Div {
    // GPUI paints an SVG as an alpha mask tinted by `text_color`, so the blue
    // tile is a rounded div and only the arrow strokes live in the SVG.
    const BRAND_ARROWS_SVG: &[u8] = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path d="M17 25h21" fill="none" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round"/><path d="M34 19.5l6.5 5.5-6.5 5.5" fill="none" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round" stroke-linejoin="round"/><path d="M47 39H26" fill="none" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round" opacity="0.72"/><path d="M30 33.5L23.5 39l6.5 5.5" fill="none" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round" stroke-linejoin="round" opacity="0.72"/></svg>"##.as_bytes();
    div().w(px(size)).h(px(size)).rounded(px(size * 0.25)).overflow_hidden()
        .bg(gpui_kit::rgb(0x0B84FF))
        .child(gpui_kit::svg().data(BRAND_ARROWS_SVG).w(px(size)).h(px(size)).text_color(gpui_kit::rgb(0xFFFFFF)))
}

/// `--wb-shadow`: two-layer elevation used for cards, popovers and toasts.
/// GPUI's shader takes half the CSS blur radius, so CSS `2px`/`28px` become
/// `1px`/`14px` here.
pub fn elevation(mode: ThemeMode) -> Vec<BoxShadow> {
    let ink = if mode == ThemeMode::Dark { 0.30 } else { 0.08 };
    let near = if mode == ThemeMode::Dark { 0.20 } else { 0.04 };
    let tint = if mode == ThemeMode::Dark {
        hsla(0., 0., 0., near)
    } else {
        hsla(0.64, 0.40, 0.11, near)
    };
    vec![
        BoxShadow::new(px(0.), px(1.), tint).blur_radius(px(1.)),
        BoxShadow::new(px(0.), px(8.), hsla(0., 0., 0., ink)).blur_radius(px(14.)),
    ]
}

pub fn surface_shadow(element: Div, mode: ThemeMode) -> Div {
    element.shadow(elevation(mode))
}

pub fn modal_shadow(element: Div, mode: ThemeMode) -> Div {
    let ink = if mode == ThemeMode::Dark { 0.42 } else { 0.18 };
    element.shadow(vec![
        BoxShadow::new(px(0.), px(14.), hsla(0., 0., 0., ink)).blur_radius(px(17.)),
        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., ink * 0.5)).blur_radius(px(2.)),
    ])
}

/// Web `wb-sse-ping` / `wb-ai-in` equivalents: GPUI animations for send pulse,
/// modal entrance and toast entrance, respecting `reduce_motion`.
pub fn send_pulse(p: &Palette) -> AnyElement {
    let brand: gpui_kit::Hsla = p.brand[5].into();
    div().w(px(7.)).h(px(7.)).rounded_full().bg(brand)
        .with_animation(
            "reqora-send-pulse",
            gpui_kit::Animation::new(std::time::Duration::from_millis(1400))
                .repeat()
                .with_easing(gpui_kit::component::animation::ease_out_cubic),
            move |this, t| {
                let halo = 5. * t;
                let alpha = 0.5 * (1. - t);
                this.shadow(vec![BoxShadow::new(px(0.), px(0.), brand.alpha(alpha))
                    .spread_radius(px(halo))])
            },
        )
        .into_any_element()
}

pub fn entrance_animation(element: Div, id: &'static str) -> AnyElement {
    element.with_animation(
        id,
        gpui_kit::Animation::new(std::time::Duration::from_millis(160))
            .with_easing(gpui_kit::component::animation::ease_out_cubic),
        |this, t| this.opacity(t),
    ).into_any_element()
}

/// Align gpui-component's built-in controls (buttons, inputs) and scrollbars
/// with Web `src/index.css` tokens for the active theme mode.
pub fn apply_scrollbar_theme(cx: &mut gpui_kit::App, mode: ThemeMode) {
    use gpui_kit::component::ThemeMode as ComponentMode;
    let p = palette(mode);
    let scroll: gpui_kit::Hsla = p.scroll.into();
    let hover: gpui_kit::Hsla = p.brand[4].into();
    let primary: gpui_kit::Hsla = p.brand[6].into();
    // Web `--wb-brand-600` with white hover/active overlays (alpha 0.25 / 0.55).
    // Keeping derived hover shades lighter preserves white button text contrast.
    let white_overlay = gpui_kit::hsla(0., 0., 1., 0.25);
    let primary_hover = primary.blend(white_overlay);
    let primary_active = primary.blend(gpui_kit::hsla(0., 0., 1., 0.55));
    let danger: gpui_kit::Hsla = p.danger.into();
    let secondary: gpui_kit::Hsla = p.surface.into();
    let secondary_hover: gpui_kit::Hsla = p.hover.into();
    let secondary_foreground: gpui_kit::Hsla = p.ink_soft.into();
    let foreground: gpui_kit::Hsla = p.ink.into();
    let white: gpui_kit::Hsla = gpui_kit::rgb(0xFFFFFF).into();
    let border: gpui_kit::Hsla = p.border.into();
    let input: gpui_kit::Hsla = p.surface_muted.into();
    let component_mode = match mode {
        ThemeMode::Light => ComponentMode::Light,
        ThemeMode::Dark => ComponentMode::Dark,
    };
    gpui_kit::component::Theme::change(component_mode, None, cx);
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.radius = px(7.);
        theme.colors.scrollbar = gpui_kit::transparent_black();
        theme.colors.scrollbar_thumb = scroll;
        theme.colors.scrollbar_thumb_hover = hover;
        theme.scrollbar_mode = gpui_kit::base::ScrollbarMode::Hover;
        theme.colors.button_primary = primary;
        theme.colors.button_primary_hover = primary_hover;
        theme.colors.button_primary_active = primary_active;
        theme.colors.button_primary_foreground = white;
        theme.colors.button_danger = danger;
        theme.colors.button_danger_hover = danger;
        theme.colors.button_danger_active = danger;
        theme.colors.button_danger_foreground = white;
        theme.colors.button_secondary = secondary;
        theme.colors.button_secondary_hover = secondary_hover;
        theme.colors.button_secondary_active = secondary_hover;
        theme.colors.button_secondary_foreground = secondary_foreground;
        theme.colors.foreground = foreground;
        theme.colors.border = border;
        theme.colors.input = input;
    });
}

pub fn styled_scroll(element: Div, axis: ScrollbarAxis) -> AnyElement {
    let handle = gpui_kit::ScrollHandle::default();
    match axis {
        ScrollbarAxis::Vertical => element.vertical_scrollbar(&handle).into_any_element(),
        ScrollbarAxis::Horizontal => element.horizontal_scrollbar(&handle).into_any_element(),
        ScrollbarAxis::Both => element.overflow_scrollbar().into_any_element(),
    }
}

pub type ClickFn = std::sync::Arc<dyn Fn() + Send + Sync>;

/// User data / response text: never passed through the UI copy dictionary.
pub fn raw_label(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = data_text(&text.into()).into();
    div().child(
        gpui_kit::component::label::Label::new(raw)
            .id(next_label_id())
            .text_size(px(size))
            .text_color(color),
    )
}

pub fn raw_mono(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = data_text(&text.into()).into();
    div().font_family("Menlo").child(
        gpui_kit::component::label::Label::new(raw)
            .id(next_label_id())
            .text_size(px(size))
            .text_color(color),
    )
}

pub fn raw_wrap(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = data_text(&text.into()).into();
    div().child(
        gpui_kit::component::label::Label::new(raw)
            .id(next_label_id())
            .text_size(px(size))
            .text_color(color),
    )
}

/// Static UI copy: translated by key/dictionary in English mode.
pub fn label(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = text.into();
    raw_label(localize_text(&raw), size, color)
}

pub fn mono(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = text.into();
    raw_mono(localize_text(&raw), size, color)
}

pub fn wrap(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba) -> Div {
    let raw: SharedString = text.into();
    raw_wrap(localize_text(&raw), size, color)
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
        element.interactivity().element_id = Some(next_widget_id());
        element.interactivity().on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| handler(),
        );
    }
    element
}

/// Click handler that can inspect the `App` (clipboard, focus, ...).
pub fn apply_click_app(mut element: Div, handler: impl Fn(&mut gpui_kit::App) + 'static) -> Div {
    element.interactivity().element_id = Some(next_widget_id());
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
    element.interactivity().element_id = Some(next_widget_id());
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
    let p = palette(cx.mode);
    apply_click(focus_visible(hoverable(element.tab_index(0), &p), &p), on_intent(cx, make))
}

pub fn clickable_many(
    cx: &Cx<'_>,
    element: Div,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> Div {
    let p = palette(cx.mode);
    apply_click(focus_visible(hoverable(element.tab_index(0), &p), &p), on_intents(cx, make))
}

/// Stateful clickable with a native tooltip. Needed for icon-only chrome
/// (rail, close buttons, reorder handles) where the icon carries no label.
pub fn clickable_tip(
    cx: &Cx<'_>,
    element: Div,
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> impl gpui_kit::IntoElement {
    let p = palette(cx.mode);
    let handler = on_intent(cx, make);
    let raw_tip: SharedString = tip.into();
    let tip: SharedString = localize_text(&raw_tip).into();
    let hover = p.hover;
    let ring = p.brand[4];
    element
        .id(id)
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus(move |style| style.border_color(ring).shadow(vec![
            BoxShadow::new(px(0.), px(0.), hsla(0.58, 0.98, 0.60, 0.40)).spread_radius(px(2.)),
        ]))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
            if let Some(handler) = &handler { handler(); }
        })
}

/// Stateful clickable that also handles double clicks (tab title rename).
pub fn clickable_double(
    cx: &Cx<'_>,
    element: Div,
    id: impl Into<ElementId>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
    on_double: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl gpui_kit::IntoElement {
    let p = palette(cx.mode);
    let handler = on_intent(cx, make);
    let hover = p.hover;
    let ring = p.brand[4];
    element
        .id(id)
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus(move |style| style.border_color(ring).shadow(vec![
            BoxShadow::new(px(0.), px(0.), hsla(0.58, 0.98, 0.60, 0.40)).spread_radius(px(2.)),
        ]))
        .on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
            if let Some(handler) = &handler { handler(); }
        })
        .on_double_click(on_double)
}

pub fn copy_clickable(text: String, element: Div, p: &Palette, _tip: &'static str) -> Div {
    let safe = crate::redact::redact_free_text(&text);
    apply_click_app(hoverable(element, p), move |app| {
        app.write_to_clipboard(ClipboardItem::new_string(safe.clone()));
    })
}

pub fn save_clickable(file: String, content: String, element: Div, p: &Palette, dispatch: Option<std::sync::Arc<dyn Fn(Intent) + Send + Sync>>) -> Div {
    let safe = crate::redact::redact_free_text(&content);
    let handler = dispatch.map(|d| {
        std::sync::Arc::new(move || d(Intent::SaveExport(file.clone(), safe.clone()))) as ClickFn
    });
    apply_click(hoverable(element, p), handler)
}

pub fn button(cx: &Cx<'_>, id: impl Into<ElementId>, text: impl Into<SharedString>, make: impl Fn() -> Intent + Send + Sync + 'static) -> Button {
    let raw: SharedString = text.into();
    let mut b = Button::new(id).label(localize_text(&raw)).secondary();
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
    let raw: SharedString = text.into();
    let mut b = Button::new(id).label(localize_text(&raw)).primary();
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
    let raw: SharedString = text.into();
    let mut b = Button::new(id).label(localize_text(&raw)).danger();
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
        .child(label(text, 10.5, if active { p.brand[6] } else { p.ink_soft }));
    clickable(cx, cell, make)
}

pub fn pill(text: impl Into<SharedString>, color: gpui_kit::Rgba, bg: gpui_kit::Rgba) -> Div {
    div().px(px(6.)).py(px(1.5)).rounded(px(4.)).bg(bg)
        .child(label(text, 9.5, color))
}

pub fn raw_pill(text: impl Into<SharedString>, color: gpui_kit::Rgba, bg: gpui_kit::Rgba) -> Div {
    div().px(px(6.)).py(px(1.5)).rounded(px(4.)).bg(bg)
        .child(raw_label(text, 9.5, color))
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
    div().flex_1().min_h(px(96.)).m(px(12.)).flex().flex_col().items_center().justify_center().gap(px(7.))
        .p(px(18.)).rounded(px(10.)).border_1().border_color(p.border).bg(p.surface_muted)
        .child(icon(IconName::Inbox, 22., p.ink_faint))
        .child(div().text_size(px(13.)).child(label(title, 13., p.ink_soft)))
        .child(div().max_w(px(420.)).text_center().child(label(hint, 10.5, p.ink_faint)))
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
        | "mock.rule.body" | "mock.rule.conditionsText" | "mock.rule.headersText"
        | "model.gen.sample" | "doc.create.body" | "step.dbSql"
        | "step.dbExtracts" | "step.dbAsserts" | "dataset.csv"
        | "proto.tcp.payload" | "grpc.message" | "grpc.files" | "grpc.headers"
        | "grpc.caPem" | "grpc.streamMessage" | "mcp.argsText" | "mcp.envText"
        | "mcp.headersText" | "mcp.args"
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

pub fn toast_bar(cx: &Cx<'_>) -> AnyElement {
    let Some(toast) = &cx.snap.toast else { return div().into_any_element() };
    let p = palette(cx.mode);
    let level = toast.get("level").and_then(Value::as_str).unwrap_or("ok");
    let (fg, bg) = match level {
        "warn" => (p.warn, p.warn_soft),
        "error" => (p.danger, p.danger_soft),
        _ => (p.ok, p.ok_soft),
    };
    let text = toast.get("text").and_then(Value::as_str).unwrap_or("");
    let close = clickable(cx, div().px(px(6.)).child(icon(IconName::X, 12., fg)), || Intent::DismissToast);
    entrance_animation(
        div().absolute().bottom(px(38.)).right(px(16.))
            .px(px(12.)).py(px(8.)).rounded(px(8.)).border_1().border_color(fg).bg(bg)
            .shadow(elevation(cx.mode))
            .flex().items_center().gap(px(12.))
            .child(label(text, 11., fg))
            .child(close),
        "reqora-toast",
    )
}

/// Conflict banner pinned under the top bar while autosave is paused after an
/// external MCP/CLI write. Buttons match Web `resolveWorkspaceConflict`:
/// reload keeps the external version, overwrite backs up then forces local.
pub fn conflict_bar(cx: &Cx<'_>) -> AnyElement {
    let Some(detail) = cx.snap.conflict.clone() else { return div().into_any_element() };
    let p = palette(cx.mode);
    div().flex_shrink_0().flex().items_center().gap(px(10.)).px(px(12.)).py(px(7.))
        .bg(p.warn_soft).border_b_1().border_color(p.warn)
        .child(icon(IconName::TriangleAlert, 14., p.warn))
        .child(div().flex().flex_col().gap(px(1.)).min_w(px(0.)).flex_1()
            .child(label("检测到外部写入（MCP / CLI），自动保存已暂停", 11., p.warn))
            .child(wrap(detail, 10., p.ink_soft)))
        .child(button(cx, "conflict-bar-reload", "刷新（保留外部改动）", || {
            Intent::ResolveConflict("remote".into())
        }))
        .child(button(cx, "conflict-bar-overwrite", "备份并覆盖", || {
            Intent::ResolveConflict("local".into())
        }))
        .into_any_element()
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

#[cfg(test)]
mod visual_widget_tests {
    use super::*;
    use gpui_kit::component::scroll::ScrollbarAxis;

    #[test]
    fn visual_widgets_construct_without_an_app_context() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(elevation(mode).len(), 2, "two-layer --wb-shadow equivalent");
            let _ = surface_shadow(div(), mode);
            let _ = modal_shadow(div(), mode);
            let p = palette(mode);
            let _ = send_pulse(&p);
            let _ = entrance_animation(div(), "reqora-test-entrance");
            let _ = empty_state("暂无请求", "创建或导入一个接口开始调试", mode);
            let _ = status_pill(200, mode);
            let _ = status_pill(500, mode);
            let _ = brand_mark(30.);
            let _ = icon(gpui_kit::assets::IconName::Inbox, 15., p.ink_faint);
            let _ = checkbox(true, &p);
            let _ = checkbox(false, &p);
            let _ = focus_visible(div(), &p);
            let _ = styled_scroll(div(), ScrollbarAxis::Vertical);
            let _ = styled_scroll(div(), ScrollbarAxis::Horizontal);
            let _ = styled_scroll(div(), ScrollbarAxis::Both);
        }
        assert_eq!(input_focus_ring(&palette(ThemeMode::Dark)), palette(ThemeMode::Dark).brand[4]);
    }

    fn element_id(element: &Div) -> Option<ElementId> {
        <Div as gpui_kit::Element>::id(element)
    }

    fn noop_click() -> ClickFn {
        std::sync::Arc::new(|| {})
    }

    #[test]
    fn click_handlers_attach_unique_element_ids() {
        reset_label_ids();
        let a = apply_click(div(), Some(noop_click()));
        let b = apply_click(div(), Some(noop_click()));
        let app = apply_click_app(div(), |_| {});
        let ev = apply_click_event(div(), |_, _| {});
        let none = apply_click(div(), None);
        for (name, element) in [
            ("apply_click a", &a),
            ("apply_click b", &b),
            ("apply_click_app", &app),
            ("apply_click_event", &ev),
        ] {
            assert!(
                element_id(element).is_some(),
                "{name} must carry an ElementId: GPUI only registers click listeners \
                 for elements with a global id"
            );
        }
        assert_ne!(element_id(&a), element_id(&b));
        assert_ne!(element_id(&app), element_id(&ev));
        assert!(
            element_id(&none).is_none(),
            "an element without a click handler allocates no click state"
        );
    }

    #[test]
    fn clickable_ids_are_unique_within_a_frame_and_repeat_after_reset() {
        reset_label_ids();
        let first = element_id(&apply_click(div(), Some(noop_click())));
        let ids: Vec<String> = (0..128)
            .map(|_| format!("{:?}", element_id(&apply_click(div(), Some(noop_click()))).expect("id")))
            .collect();
        let unique: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), 128, "every clickable in a frame gets its own id");

        reset_label_ids();
        let again = element_id(&apply_click(div(), Some(noop_click())));
        assert_eq!(again, first, "ids restart with the frame so element state survives re-renders");
        assert_eq!(widget_id_count(), 1);
    }
}
