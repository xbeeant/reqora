//! Shared GPUI primitives built from the Web design tokens. All controls emit
//! intents through the `Cx` dispatcher; none of them do IO directly.

use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::{ScrollbarAxis, ScrollableElement};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnimationExt, AnyElement, BoxShadow, ClipboardItem, Div, ElementId, FontWeight, Role,
    SharedString, StatefulInteractiveElement, Window, div, hsla, px,
};
use serde_json::Value;

use crate::state::Intent;
use crate::i18n::{data_text, localize_text};
use crate::theme::{Palette, ThemeMode, palette};

use super::Cx;

fn darken(color: gpui_kit::Rgba, factor: f32) -> gpui_kit::Rgba {
    gpui_kit::Rgba { r: color.r * factor, g: color.g * factor, b: color.b * factor, a: color.a }
}

use std::cell::Cell;

thread_local! {
    static LABEL_SEQ: Cell<u64> = const { Cell::new(0) };
    static WIDGET_SEQ: Cell<u64> = const { Cell::new(0) };
    #[cfg(test)]
    static BUTTON_IDS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Reset the per-frame label and widget id sequences at the start of each
/// render pass.
pub fn reset_label_ids() {
    LABEL_SEQ.with(|seq| seq.set(0));
    WIDGET_SEQ.with(|seq| seq.set(0));
    #[cfg(test)]
    BUTTON_IDS.with(|ids| ids.borrow_mut().clear());
}

/// Button ids registered through `wb_button*` during the current test render.
#[cfg(test)]
pub fn button_ids() -> Vec<String> {
    BUTTON_IDS.with(|ids| ids.borrow().clone())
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

/// Soft keyboard-only focus ring (`:focus-visible` equivalent). Pointer
/// clicks never trigger this, and the outside shadow does not shift layout.
pub fn focus_ring_style(style: gpui_kit::StyleRefinement, p: &Palette) -> gpui_kit::StyleRefinement {
    style
        .border_color(p.focus_ring)
        .shadow(vec![BoxShadow::new(px(0.), px(0.), hsla(0.58, 0.90, 0.66, 0.18))
            .spread_radius(px(2.))])
}

pub fn focus_visible<T: gpui_kit::InteractiveElement>(element: T, p: &Palette) -> T {
    let p = *p;
    element.focus_visible(move |style| focus_ring_style(style, &p))
}

/// Shared interaction tokens for list/menu/tab/row highlights. Only primary
/// action buttons and danger actions use saturated fills with inverted text.
pub fn apply_interactive_theme_tokens(
    colors: &mut gpui_kit::component::ThemeColor,
    p: &Palette,
) {
    colors.accent = p.hover.into();
    colors.accent_foreground = p.ink.into();
    colors.list = p.surface.into();
    colors.list_active = p.selection_bg.into();
    colors.list_active_border = gpui_kit::transparent_black();
    colors.list_hover = p.surface_hover.into();
    colors.list_highlight_foreground = p.brand[6].into();
    colors.table_active = p.selection_bg.into();
    colors.table_active_border = gpui_kit::transparent_black();
    colors.table_hover = p.surface_hover.into();
    colors.secondary_active = p.surface_hover.into();
    colors.button = p.surface.into();
    colors.button_hover = p.surface_hover.into();
    colors.button_active = p.selection_bg.into();
    colors.button_foreground = p.ink_soft.into();
    colors.sidebar = p.surface.into();
    colors.sidebar_accent = p.surface_hover.into();
    colors.sidebar_accent_foreground = p.ink.into();
    colors.sidebar_foreground = p.ink.into();
    colors.sidebar_border = p.border.into();
    colors.tab = p.surface_muted.into();
    colors.tab_active = p.surface.into();
    colors.tab_active_foreground = p.ink.into();
    colors.tab_foreground = p.ink_soft.into();
    colors.tab_bar = p.surface_muted.into();
    colors.tab_bar_segmented = p.surface_sunken.into();
    colors.selection = p.brand[1].alpha(0.55).into();
    colors.ring = p.focus_ring.into();
}

/// Selection fill for rows, menu items and compact option cards. Pointer
/// hover on an already-selected row darkens the tint slightly; `hover_bg`
/// is returned so non-selected rows only hover with `surface_hover`.
pub fn selection_fill(selected: bool, p: &Palette) -> gpui_kit::Rgba {
    if selected { p.selection_bg } else { p.surface.alpha(0.) }
}

pub fn selection_text_color(selected: bool, p: &Palette) -> gpui_kit::Rgba {
    if selected { p.text_on_selection } else { p.ink }
}

/// Subtle 2px accent bar inset on the left edge of a selected row. Rendered as
/// an absolute child so toggling selection never reflows text, badges or
/// right-hand actions.
pub fn selection_bar(p: &Palette) -> Div {
    div()
        .absolute()
        .top(px(5.))
        .bottom(px(5.))
        .left(px(2.))
        .w(px(2.))
        .rounded_full()
        .bg(p.selection_bar)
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
    let spread_y = if mode == ThemeMode::Dark { 10. } else { 8. };
    let spread_blur = if mode == ThemeMode::Dark { 16. } else { 14. };
    vec![
        BoxShadow::new(px(0.), px(1.), tint).blur_radius(px(1.)),
        BoxShadow::new(px(0.), px(spread_y), hsla(0., 0., 0., ink)).blur_radius(px(spread_blur)),
    ]
}

pub fn surface_shadow<T: gpui_kit::Styled>(element: T, mode: ThemeMode) -> T {
    element.shadow(elevation(mode))
}

pub fn modal_shadow_styles(mode: ThemeMode) -> Vec<BoxShadow> {
    let ink = if mode == ThemeMode::Dark { 0.42 } else { 0.18 };
    vec![
        BoxShadow::new(px(0.), px(14.), hsla(0., 0., 0., ink)).blur_radius(px(17.)),
        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., ink * 0.5)).blur_radius(px(2.)),
    ]
}

pub fn modal_shadow<T: gpui_kit::Styled>(element: T, mode: ThemeMode) -> T {
    element.shadow(modal_shadow_styles(mode))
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
    let hover: gpui_kit::Hsla = p.focus_ring.into();
    let primary: gpui_kit::Hsla = p.brand[6].into();
    // Web `--wb-brand-600` (light 0 108 230) with `--wb-brand-700` hover
    // (0 87 197) from `.wb-btn-primary:hover`.
    let primary_hover: gpui_kit::Hsla = p.brand[7].into();
    let danger: gpui_kit::Hsla = p.danger.into();
    let danger_hover: gpui_kit::Hsla = darken(p.danger, 0.88).into();
    let secondary: gpui_kit::Hsla = p.surface.into();
    let secondary_hover: gpui_kit::Hsla = p.surface_hover.into();
    let secondary_foreground: gpui_kit::Hsla = p.ink_soft.into();
    let foreground: gpui_kit::Hsla = p.ink.into();
    let muted_foreground: gpui_kit::Hsla = p.ink_faint.into();
    let white: gpui_kit::Hsla = gpui_kit::rgb(0xFFFFFF).into();
    let border: gpui_kit::Hsla = p.border.into();
    let background: gpui_kit::Hsla = p.surface.into();
    let muted: gpui_kit::Hsla = p.surface_muted.into();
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
        theme.colors.background = background;
        theme.colors.primary = primary;
        theme.colors.primary_hover = primary_hover;
        theme.colors.primary_active = primary_hover;
        theme.colors.primary_foreground = white;
        theme.colors.button_primary = primary;
        theme.colors.button_primary_hover = primary_hover;
        theme.colors.button_primary_active = primary_hover;
        theme.colors.button_primary_foreground = white;
        theme.colors.danger = danger;
        theme.colors.danger_hover = danger_hover;
        theme.colors.danger_active = danger_hover;
        theme.colors.button_danger = danger;
        theme.colors.button_danger_hover = danger_hover;
        theme.colors.button_danger_active = danger_hover;
        theme.colors.button_danger_foreground = white;
        theme.colors.button_secondary = secondary;
        theme.colors.button_secondary_hover = secondary_hover;
        theme.colors.button_secondary_active = secondary_hover;
        theme.colors.button_secondary_foreground = secondary_foreground;
        theme.colors.foreground = foreground;
        theme.colors.muted = muted;
        theme.colors.muted_foreground = muted_foreground;
        theme.colors.border = border;
        theme.colors.input = border;
        theme.colors.ring = p.focus_ring.into();
        apply_interactive_theme_tokens(&mut theme.colors, &p);
        theme.list.active_highlight = true;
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

/// Styled static text node (localized) with explicit weight/size/color.
pub fn text(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba, weight: FontWeight) -> Div {
    let raw: SharedString = text.into();
    let localized: SharedString = localize_text(&raw).into();
    div().text_size(px(size)).text_color(color).font_weight(weight).child(localized)
}

/// Styled user-data text node (never dictionary-translated).
pub fn raw_text(text: impl Into<SharedString>, size: f32, color: gpui_kit::Rgba, weight: FontWeight) -> Div {
    let raw: SharedString = data_text(&text.into()).into();
    div().text_size(px(size)).text_color(color).font_weight(weight).child(raw)
}

pub fn hoverable<T: gpui_kit::InteractiveElement>(element: T, p: &Palette) -> T {
    use gpui_kit::StyleRefinement;
    let hover_color = p.hover;
    element.hover(move |style| StyleRefinement {
        background: Some(gpui_kit::Fill::Color(hover_color.into())),
        ..style
    })
}

pub fn apply_click<T: gpui_kit::InteractiveElement>(mut element: T, handler: Option<ClickFn>) -> T {
    if let Some(handler) = handler {
        element.interactivity().element_id.get_or_insert_with(next_widget_id);
        element.interactivity().on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| handler(),
        );
    }
    element
}

/// Click handler with an explicit, stable `ElementId`. Prefer this for rows
/// generated inside loops: render-order ids shift when rows are inserted or
/// reordered, so GPUI's pending mouse-down state would attach to the wrong row.
pub fn apply_click_id(mut element: Div, id: impl Into<ElementId>, handler: Option<ClickFn>) -> Div {
    if let Some(handler) = handler {
        let _ = next_widget_id();
        element.interactivity().element_id = Some(id.into());
        element.interactivity().on_click(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| handler(),
        );
    }
    element
}

/// Click handler that can inspect the `App` (clipboard, focus, ...).
pub fn apply_click_app<T: gpui_kit::InteractiveElement>(mut element: T, handler: impl Fn(&mut gpui_kit::App) + 'static) -> T {
    element.interactivity().element_id.get_or_insert_with(next_widget_id);
    element.interactivity().on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, app: &mut gpui_kit::App| {
        handler(app);
    });
    element
}

/// Click handler that can inspect the mouse event (double clicks).
pub fn apply_click_event<T: gpui_kit::InteractiveElement>(
    mut element: T,
    handler: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::App) + 'static,
) -> T {
    element.interactivity().element_id.get_or_insert_with(next_widget_id);
    element.interactivity().on_click(move |event: &gpui_kit::ClickEvent, _: &mut Window, app: &mut gpui_kit::App| {
        handler(event, app);
    });
    element
}

/// Click handler that can inspect both the `Window` (focus, caret) and `App`.
pub fn apply_click_window<T: gpui_kit::InteractiveElement>(
    mut element: T,
    handler: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> T {
    element.interactivity().element_id.get_or_insert_with(next_widget_id);
    element.interactivity().on_click(move |event: &gpui_kit::ClickEvent, window: &mut Window, app: &mut gpui_kit::App| {
        handler(event, window, app);
    });
    element
}

/// Focusable hoverable clickable with a native tooltip and a Window/App-aware
/// handler (used for script helper rows that insert at the textarea caret).
pub fn clickable_tip_window(
    cx: &Cx<'_>,
    element: Div,
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    handler: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl gpui_kit::IntoElement {
    let p = palette(cx.mode);
    let raw_tip: SharedString = tip.into();
    let tip: SharedString = localize_text(&raw_tip).into();
    let hover = p.hover;
    let aria_tip: SharedString = tip.clone();
    element
        .id(id)
        .role(Role::Button)
        .aria_label(aria_tip)
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus_visible(move |style| focus_ring_style(style, &p))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |event: &gpui_kit::ClickEvent, window: &mut Window, app: &mut gpui_kit::App| {
            handler(event, window, app);
        })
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
    let aria_tip: SharedString = tip.clone();
    element
        .id(id)
        .role(Role::Button)
        .aria_label(aria_tip)
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus_visible(move |style| focus_ring_style(style, &p))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
            if let Some(handler) = &handler { handler(); }
        })
}

/// Stateful clickable with a native tooltip that dispatches several intents.
pub fn clickable_tip_many(
    cx: &Cx<'_>,
    element: Div,
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    make: impl Fn() -> Vec<Intent> + Send + Sync + 'static,
) -> impl gpui_kit::IntoElement {
    let p = palette(cx.mode);
    let handler = on_intents(cx, make);
    let raw_tip: SharedString = tip.into();
    let tip: SharedString = localize_text(&raw_tip).into();
    let hover = p.hover;
    let aria_tip: SharedString = tip.clone();
    element
        .id(id)
        .role(Role::Button)
        .aria_label(aria_tip)
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus_visible(move |style| focus_ring_style(style, &p))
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
    element
        .id(id)
        .role(Role::Button)
        .aria_label("双击重命名")
        .tab_index(0)
        .hover(move |style| gpui_kit::StyleRefinement {
            background: Some(gpui_kit::Fill::Color(hover.into())),
            ..style
        })
        .focus_visible(move |style| focus_ring_style(style, &p))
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

/// Web `.wb-btn` / `ui.tsx` Button variants. All Reqora buttons go through
/// these wrappers so native controls never inherit gpui-component's default
/// Medium (14px) sizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

struct BtnPalette {
    bg: gpui_kit::Rgba,
    bg_hover: gpui_kit::Rgba,
    fg: gpui_kit::Rgba,
    fg_hover: gpui_kit::Rgba,
    border: Option<gpui_kit::Rgba>,
    shadow: Option<gpui_kit::Rgba>,
}

fn btn_palette(kind: BtnKind, p: &Palette) -> BtnPalette {
    let white = gpui_kit::rgb(0xFFFFFF);
    match kind {
        BtnKind::Primary => BtnPalette {
            bg: p.brand[6],
            bg_hover: p.brand[7],
            fg: white,
            fg_hover: white,
            border: None,
            shadow: Some(p.brand[6].alpha(0.22)),
        },
        BtnKind::Secondary => BtnPalette {
            bg: p.surface,
            bg_hover: p.surface_hover,
            fg: p.ink,
            fg_hover: p.text_on_selection,
            border: Some(p.border),
            shadow: None,
        },
        BtnKind::Ghost => BtnPalette {
            bg: p.surface.alpha(0.),
            bg_hover: p.surface_hover,
            fg: p.ink_soft,
            fg_hover: p.ink,
            border: None,
            shadow: None,
        },
        BtnKind::Danger => {
            let hover = darken(p.danger, 0.88);
            BtnPalette {
                bg: p.danger,
                bg_hover: hover,
                fg: white,
                fg_hover: white,
                border: None,
                shadow: Some(p.danger.alpha(0.22)),
            }
        }
    }
}

/// Shared `<select>` trigger used by the editor, env manager, import/export
/// and settings panes. Opens the pointer-anchored picker in one click.
pub fn select_box(
    cx: &Cx<'_>,
    current_label: impl Into<String>,
    target: crate::ui::context_menu::ContextMenuTarget,
    x: f32,
    y: f32,
) -> Div {
    let p = palette(cx.mode);
    clickable(
        cx,
        div().h(px(30.)).px(px(9.)).flex().items_center().justify_between().gap(px(8.))
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(current_label.into(), 11., p.ink))
            .child(icon(IconName::ChevronDown, 12., p.ink_faint)),
        move || Intent::OpenContextMenu(Box::new(target.clone()), x, y),
    )
}

/// Full-width tall variant used by the settings center.
pub fn select_box_full(
    cx: &Cx<'_>,
    current_label: impl Into<String>,
    target: crate::ui::context_menu::ContextMenuTarget,
    x: f32,
    y: f32,
) -> Div {
    let p = palette(cx.mode);
    clickable(
        cx,
        div().h(px(32.)).w_full().flex().items_center().justify_between().gap(px(8.))
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
            .px(px(10.))
            .child(raw_text(current_label.into(), 11.5, p.ink, FontWeight::NORMAL))
            .child(icon(IconName::ChevronDown, 12., p.ink_faint)),
        move || Intent::OpenContextMenu(Box::new(target.clone()), x, y),
    )
}

/// Form `<select>` trigger shared by editor sub-tab pickers (M1). The caller
/// attaches the pointer-anchored picker via `attach_picker` so the menu opens
/// at the click position. `mono` switches the label to the raw mono face.
pub fn select_box_trigger(
    cx: &Cx<'_>,
    current: impl Into<SharedString>,
    height: f32,
    mono: bool,
) -> Div {
    let p = palette(cx.mode);
    let current: SharedString = current.into();
    let label = if mono {
        raw_mono(current, 11., p.ink)
    } else {
        raw_label(current, 11., p.ink)
    };
    div()
        .h(px(height))
        .w_full()
        .px(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(label)
        .child(icon(IconName::ChevronDown, 12., p.ink_faint))
}

/// N5: clamp a desired modal/panel width against the real viewport so small
/// windows never clip or overflow the dialog. Desktop sizes are untouched.
pub fn clamp_modal_width(cx: &Cx<'_>, desired: f32) -> f32 {
    let available = (cx.window_width - 32.).max(280.);
    desired.min(available).max(240.)
}

/// N5: clamp a desired modal/panel height against the real viewport.
pub fn clamp_modal_height(cx: &Cx<'_>, desired: f32) -> f32 {
    let available = (cx.window_height - 48.).max(220.);
    desired.min(available).max(180.)
}

/// N5: viewport-clamped popup extent (context menus / pickers).
pub fn clamp_popup_extent(viewport: f32, desired: f32, margin: f32) -> f32 {
    desired.min((viewport - margin * 2.).max(28.))
}

/// `.wb-btn`: h34, radius 7, px 14, gap 6, 12px/600.
pub fn wb_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    kind: BtnKind,
    icon_name: Option<IconName>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::Stateful<Div> {
    wb_button_shape(cx, id, kind, icon_name, text, None, false, false, None, make)
}

/// `.wb-btn` with optional fixed width, half-radius split corners and a
/// divider on the left edge (Web `.wb-send-group` / `.wb-send-toggle`).
#[allow(clippy::too_many_arguments)]
pub fn wb_button_shape(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    kind: BtnKind,
    icon_name: Option<IconName>,
    text: impl Into<SharedString>,
    width: Option<f32>,
    only_left_radius: bool,
    only_right_radius: bool,
    border_left: Option<gpui_kit::Rgba>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::Stateful<Div> {
    let p = palette(cx.mode);
    let c = btn_palette(kind, &p);
    let raw: SharedString = text.into();
    let text: SharedString = localize_text(&raw).into();
    let id: ElementId = id.into();
    #[cfg(test)]
    BUTTON_IDS.with(|ids| ids.borrow_mut().push(format!("{id:?}")));
    let (tl, tr, bl, br) = if only_left_radius {
        (7., 0., 7., 0.)
    } else if only_right_radius {
        (0., 7., 0., 7.)
    } else {
        (7., 7., 7., 7.)
    };
    let mut el = div()
        .h(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .when_some(width, |el, w| el.w(px(w)).px(px(0.)))
        .when(width.is_none(), |el| el.px(px(14.)))
        .rounded_tl(px(tl))
        .rounded_tr(px(tr))
        .rounded_bl(px(bl))
        .rounded_br(px(br))
        .bg(c.bg)
        .text_color(c.fg)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(16.))
        .id(id)
        .role(Role::Button)
        .aria_label(text.clone());
    if let Some(border) = c.border {
        el = el.border_1().border_color(border);
    }
    if let Some(border) = border_left {
        el = el.border_l_1().border_color(border);
    }
    if let Some(shadow) = c.shadow {
        el = el.shadow(vec![BoxShadow::new(px(0.), px(2.), shadow.into()).blur_radius(px(4.))]);
    }
    if let Some(name) = icon_name {
        el = el.child(icon(name, 14., c.fg));
    }
    el = el.child(text);
    let (hover_bg, hover_fg) = (c.bg_hover, c.fg_hover);
    apply_click(
        focus_visible(
            el.tab_index(0).hover(move |style| style.bg(hover_bg).text_color(hover_fg)),
            &p,
        ),
        on_intent(cx, make),
    )
}

/// Ghost button with an icon that copies `content` (redacted) to the
/// clipboard on click. Mirrors `.wb-btn.wb-btn-ghost` + clipboard action.
pub fn wb_copy_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    icon_name: IconName,
    text: impl Into<SharedString>,
    content: String,
) -> gpui_kit::Stateful<Div> {
    let p = palette(cx.mode);
    let raw: SharedString = text.into();
    let text: SharedString = localize_text(&raw).into();
    let id: ElementId = id.into();
    let safe = crate::redact::redact_free_text(&content);
    let el = div()
        .h(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(14.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_color(p.ink_soft)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(16.))
        .child(icon(icon_name, 14., p.ink_soft))
        .child(text.clone())
        .id(id)
        .role(Role::Button)
        .aria_label(text);
    let hover_bg = p.hover;
    let hover_fg = p.ink;
    apply_click_app(
        focus_visible(
            el.tab_index(0).hover(move |style| style.bg(hover_bg).text_color(hover_fg)),
            &p,
        ),
        move |app| {
            app.write_to_clipboard(ClipboardItem::new_string(safe.clone()));
        },
    )
}

/// `.wb-btn-ghost`: bordered surface button, ink-soft label → ink on hover.
pub fn button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::Stateful<Div> {
    wb_button(cx, id, BtnKind::Ghost, None, text, make)
}

pub fn primary_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::Stateful<Div> {
    wb_button(cx, id, BtnKind::Primary, None, text, make)
}

pub fn danger_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> gpui_kit::Stateful<Div> {
    wb_button(cx, id, BtnKind::Danger, None, text, make)
}

/// `.wb-icon-btn`: 28×28 (or `dim`), radius 7, ink-faint → hover bg hover +
/// ink; active bg brand-50 + brand-600 (dark brand-300).
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    cx: &Cx<'_>,
    id: impl Into<ElementId>,
    name: IconName,
    dim: f32,
    icon_size: f32,
    active: bool,
    tip: Option<SharedString>,
    make: impl Fn() -> Intent + Send + Sync + 'static,
) -> AnyElement {
    let p = palette(cx.mode);
    let active_bg = p.selection_bg;
    let active_fg = p.icon_on_selection;
    let fg = if active { active_fg } else { p.ink_faint };
    let hover_bg = p.surface_hover;
    let hover_fg = p.ink;
    let id: ElementId = id.into();
    let a11y_label: SharedString = tip.clone().unwrap_or_else(|| format!("{name:?}").into());
    let base = div()
        .w(px(dim))
        .h(px(dim))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(if active { active_bg } else { p.surface.alpha(0.) })
        .tab_index(0)
        .hover(move |style| {
            let bg = if active { p.selection_bg_hover } else { hover_bg };
            let fg = if active { active_fg } else { hover_fg };
            style.bg(bg).text_color(fg)
        })
        .child(icon(name, icon_size, fg))
        .id(id)
        .role(Role::Button)
        .aria_label(a11y_label);
    let base = focus_visible(base, &p);
    if let Some(tip) = tip {
        let handler = on_intent(cx, make);
        base
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut gpui_kit::App| {
                if let Some(handler) = &handler { handler(); }
            })
            .into_any_element()
    } else {
        apply_click(base, on_intent(cx, make)).into_any_element()
    }
}

/// `.wb-mini-badge`: 15px high, 9px/700, radius 4, surface-sunken.
pub fn mini_badge(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .min_w(px(15.))
        .h(px(15.))
        .px(px(3.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(p.surface_sunken)
        .text_size(px(9.))
        .font_weight(FontWeight::BOLD)
        .text_color(p.ink_soft)
        .child(SharedString::from(localize_text(&text.into())))
}

/// `.wb-chip`: h28, px 9, gap 6, radius 7, 11px ink-soft; hover bg hover.
pub fn chip(cx: &Cx<'_>, text: impl Into<SharedString>, active: bool, make: impl Fn() -> Intent + Send + Sync + 'static) -> Div {
    let p = palette(cx.mode);
    let raw: SharedString = text.into();
    let label_text: SharedString = localize_text(&raw).into();
    let fg = if active { p.text_on_selection } else { p.ink_soft };
    let cell = div()
        .h(px(28.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(if active { p.selection_border } else { p.border })
        .bg(if active { p.selection_bg } else { p.surface })
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(fg)
        .child(label_text);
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

/// Outlined capsule marking the native GPUI build in the topbar and settings header.
pub fn gpui_badge(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().h(px(18.)).px(px(6.)).flex().items_center().rounded(px(5.))
        .border_1().border_color(p.border).bg(p.surface_sunken)
        .child(raw_label(cx.t("GPUI"), 9.5, p.ink_soft))
}

pub fn section_title(title: impl Into<SharedString>, p: &Palette) -> Div {
    // `.wb-section-head`: 10px/700 ink-faint, uppercase, 0.08em tracking.
    div().min_h(px(24.)).flex().items_center().justify_between().gap(px(4.))
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .text_color(p.ink_faint)
        .child(localize_text(&title.into()))
}

pub fn empty_state(title: &str, hint: &str, mode: ThemeMode) -> Div {
    let p = palette(mode);
    // `.wb-empty`: no card, full-height centered, padding 24, gap 8,
    // min-height 150; Inbox 32px at 50% opacity, title 12.5/600 ink-soft,
    // hint 12px ink-faint.
    div().flex_1().min_h(px(150.)).flex().flex_col().items_center().justify_center().gap(px(8.))
        .p(px(24.)).text_center()
        .child(div().opacity(0.5).child(icon(IconName::Inbox, 32., p.ink_faint)))
        .child(label(title, 12.5, p.ink_soft).font_weight(FontWeight::SEMIBOLD))
        .child(div().max_w(px(384.)).text_center()
            .child(label(hint, 12., p.ink_faint)))
}

pub fn card(p: &Palette) -> Div {
    div().p(px(10.)).rounded(px(8.)).border_1().border_color(p.border).bg(p.surface)
}

/// Styled text input. Web form controls: 11px text on surface-muted, 1px
/// border, radius 6–7; URL inputs use 12px Menlo (`.wb-url-input`).
#[allow(clippy::too_many_arguments)]
pub fn styled_input(
    cx: &Cx<'_>,
    id: &str,
    placeholder: &str,
    height: f32,
    size: f32,
    mono_font: bool,
    radius: f32,
    pad_x: f32,
) -> Div {
    let p = palette(cx.mode);
    cx.inputs.get(id).map(|state| {
        let aria_label = if placeholder.is_empty() { id.to_string() } else { placeholder.to_string() };
        let mut input = Input::new(state)
            .id(format!("in-{id}"))
            .aria_label(aria_label)
            .h(px(height))
            .px(px(pad_x))
            .text_size(px(size))
            .text_color(p.ink)
            .bg(p.surface_muted)
            .border_1()
            .border_color(p.border)
            .rounded(px(radius));
        if mono_font {
            input = input.font_family("Menlo");
        }
        div().h(px(height)).flex().items_center().flex_1().min_w(px(0.)).child(input)
    }).unwrap_or_else(|| {
        div()
            .h(px(height))
            .px(px(pad_x))
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(0.))
            .rounded(px(radius))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_muted)
            .text_size(px(size))
            .text_color(p.ink_faint)
            .child(label(placeholder, size, p.ink_faint))
    })
}

pub fn input_box(cx: &Cx<'_>, id: &str, placeholder: &str, height: f32) -> Div {
    styled_input(cx, id, placeholder, height, 11., false, 6., 8.)
}

/// `.wb-url-input`: h34, radius 7, px 11, 12px Menlo mono on surface-muted.
pub fn url_input(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    styled_input(cx, id, placeholder, 34., 12., true, 7., 11.)
}

/// Dropdown anchored below any single-line `VariableInput`. Mirrors
/// `editor::variable_menu` and dispatches completions through the field's
/// owning `InputBinding`; used for Header/Query/Body/Auth fields.
pub fn var_menu_for(cx: &Cx<'_>, menu: &crate::ui::VarMenu) -> Div {
    crate::ui::editor::variable_menu(cx, menu)
}

pub fn area_box(cx: &Cx<'_>, id: &str, height: f32) -> Div {
    let p = palette(cx.mode);
    cx.textareas.get(id).map(|state| {
        div().h(px(height)).px(px(8.)).py(px(4.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.code_bg)
            .child(Textarea::new(state).aria_label(id.to_string()).h(px(height - 10.)).w_full().text_size(px(11.)))
    }).unwrap_or_else(|| {
        div().h(px(height)).p(px(8.)).rounded(px(6.))
            .border_1().border_color(p.border).bg(p.code_bg)
            .child(label("多行编辑", 10.5, p.ink_faint))
    })
}

pub fn field(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    input_box(cx, id, placeholder, 30.)
}

/// Borderless mono input used inside Web `.wb-table` / KeyValueTable cells
/// (12px Menlo, h36, transparent cell background, 8px horizontal padding).
pub fn table_cell_input(cx: &Cx<'_>, id: &str, placeholder: &str) -> Div {
    let p = palette(cx.mode);
    cx.inputs.get(id).map(|state| {
        let aria_label = if placeholder.is_empty() { id.to_string() } else { placeholder.to_string() };
        let input = Input::new(state)
            .id(format!("in-{id}"))
            .aria_label(aria_label)
            .h(px(36.))
            .px(px(8.))
            .text_size(px(12.))
            .font_family("Menlo")
            .text_color(p.ink)
            .bg(p.surface.alpha(0.))
            .border_1()
            .border_color(p.surface.alpha(0.))
            .rounded(px(0.));
        div().flex().items_center().flex_1().min_w(px(0.)).child(input)
    }).unwrap_or_else(|| {
        div().h(px(36.)).px(px(8.)).flex().flex_1().min_w(px(0.)).items_center()
            .font_family("Menlo").text_size(px(12.)).text_color(p.ink_faint)
            .child(label(placeholder, 12., p.ink_faint))
    })
}

/// `.wb-hint`: radius 7, surface-muted, padding 9×11, 10.5px/1.7 ink-faint.
pub fn hint_card(text: impl Into<SharedString>, p: &Palette) -> Div {
    let raw: SharedString = text.into();
    let localized: SharedString = localize_text(&raw).into();
    div().rounded(px(7.)).bg(p.surface_muted).px(px(11.)).py(px(9.))
        .text_size(px(10.5)).line_height(px(18.)).text_color(p.ink_faint)
        .child(localized)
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
        | "folder.config.preScript" | "folder.config.postScript"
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
    div().px(px(5.)).py(px(1.)).rounded(px(4.)).border_1().border_b_2().border_color(p.border).bg(p.surface_muted)
        .child(div().text_size(px(9.)).text_color(p.ink_faint).child(SharedString::from(localize_text(text))))
}

pub fn input_focus_ring(p: &Palette) -> gpui_kit::Rgba {
    p.brand[4]
}

pub fn any_child(element: Div) -> AnyElement {
    element.into_any_element()
}

/// Attach an ARIA role and label to a stateful element. GPUI only exposes
/// accessibility roles on `Stateful<E>` (elements carrying an `ElementId`), so
/// dialogs, menus and overlays use this helper to expose the AccessKit tree.
pub fn with_accessibility(
    element: Div,
    id: impl Into<ElementId>,
    role: gpui_kit::Role,
    label: impl Into<SharedString>,
) -> AnyElement {
    use gpui_kit::StatefulInteractiveElement as _;
    element.id(id).role(role).aria_label(label).into_any_element()
}

/// Scroll styling that keeps the concrete `Div` type (so callers can keep
/// building `Div` trees). `gpui-component`'s scrollbar wrapper changes the type
/// to `Scrollable<Div>`.
///
/// GPUI only initializes a scroll offset (and installs wheel handlers) when the
/// element has a stable `ElementId` and its `Interactivity::base_style` declares
/// `Overflow::Scroll`. A plain `Div` without an id has no element state to hold
/// the offset, so setting overflow alone silently disables scrolling.
pub trait ScrollExt: gpui_kit::InteractiveElement + Sized {
    #[track_caller]
    fn scroll_y(mut self) -> Self {
        let interactivity = self.interactivity();
        interactivity.element_id.get_or_insert_with(|| {
            gpui_kit::ElementId::CodeLocation(*std::panic::Location::caller())
        });
        interactivity.base_style.overflow.y = Some(gpui_kit::Overflow::Scroll);
        self
    }

    #[track_caller]
    fn scroll_x(mut self) -> Self {
        let interactivity = self.interactivity();
        interactivity.element_id.get_or_insert_with(|| {
            gpui_kit::ElementId::CodeLocation(*std::panic::Location::caller())
        });
        interactivity.base_style.overflow.x = Some(gpui_kit::Overflow::Scroll);
        self
    }

    /// Explicit stable scroll id for containers created inside loops: a shared
    /// code-location id would make every row share one scroll offset and trip
    /// duplicate a11y node assertions.
    fn scroll_y_id(mut self, id: impl Into<ElementId>) -> Self {
        let interactivity = self.interactivity();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.y = Some(gpui_kit::Overflow::Scroll);
        self
    }

    fn scroll_x_id(mut self, id: impl Into<ElementId>) -> Self {
        let interactivity = self.interactivity();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.x = Some(gpui_kit::Overflow::Scroll);
        self
    }
}

impl<T: gpui_kit::InteractiveElement> ScrollExt for T {}

#[cfg(test)]
mod visual_widget_tests {
    use super::*;
    use gpui_kit::component::scroll::ScrollbarAxis;

    #[test]
    fn scroll_ext_registers_base_overflow_and_stable_element_id() {
        use gpui_kit::{InteractiveElement, Overflow};

        let mut vertical = div().scroll_y();
        let mut horizontal = div().scroll_x();
        assert_eq!(vertical.interactivity().base_style.overflow.y, Some(Overflow::Scroll));
        assert_eq!(horizontal.interactivity().base_style.overflow.x, Some(Overflow::Scroll));
        assert!(vertical.interactivity().element_id.is_some());
        assert!(horizontal.interactivity().element_id.is_some());
        // Each call site gets a stable code-location id, not a fresh counter.
        assert_eq!(div().scroll_y().interactivity().element_id, vertical.interactivity().element_id);
    }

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
    fn explicit_stable_ids_survive_reordering_and_scroll_loops() {
        let a = apply_click_id(div(), "row:r1", Some(noop_click()));
        let b = apply_click_id(div(), "row:r2", Some(noop_click()));
        assert_eq!(element_id(&a), element_id(&apply_click_id(div(), "row:r1", Some(noop_click()))));
        assert_ne!(element_id(&a), element_id(&b));
        let mut s1 = div().scroll_y_id("scroll:r1");
        let mut s2 = div().scroll_y_id("scroll:r2");
        let first_id = s1.interactivity().element_id.clone();
        assert_eq!(s1.interactivity().element_id, first_id);
        assert_ne!(s1.interactivity().element_id, s2.interactivity().element_id);
        assert_eq!(s1.interactivity().base_style.overflow.y, Some(gpui_kit::Overflow::Scroll));
        assert_eq!(s2.interactivity().base_style.overflow.y, Some(gpui_kit::Overflow::Scroll));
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
