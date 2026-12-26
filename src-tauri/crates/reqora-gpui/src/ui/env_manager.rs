//! Environment management modal (#213-220): environment list rail with
//! select / duplicate / delete confirmation, three view segments
//! (variables + global headers, compare & merge, baseline drift), plus the
//! GPUI-only JSON export/import section preserved at the bottom.
//!
//! Pure diff / merge / drift helpers are public so the workspace worker and
//! unit tests can share the exact same rules as the Web `environment.ts` and
//! `envDrift.ts` modules.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::{Div, FontWeight, div, px};
use serde_json::{Value, json};

use crate::state::Intent;
use crate::theme::palette;

use super::Cx;
use super::widgets::ScrollExt;
use super::context_menu::ContextMenuTarget;
use super::widgets::{
    button, checkbox, clickable, empty_state, hint_card, icon, label, modal_field, pill,
    primary_button, raw_label, raw_mono, section_title, table_cell_input,
};

static ENV_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn fresh_id(prefix: &str) -> String {
    let n = ENV_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}", n)
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn row_enabled(row: &Value) -> bool {
    row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

fn row_secret(row: &Value) -> bool {
    row.get("secret").and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SecretPolicy {
    LocalOnly,
    Shared,
    Auto,
}

/// Web `KeyValueTable` tri-state policy: `secret: true` is private, explicit
/// `secret: false` allows sharing, and an absent flag stays automatic.
fn secret_policy(row: &Value) -> SecretPolicy {
    match row.get("secret").and_then(Value::as_bool) {
        Some(true) => SecretPolicy::LocalOnly,
        Some(false) => SecretPolicy::Shared,
        None => SecretPolicy::Auto,
    }
}

pub fn env_row_value_input(env_id: &str, row_id: &str, cell: &str) -> String {
    format!("envv:{env_id}:{row_id}:{cell}")
}

pub fn env_header_input(env_id: &str, row_id: &str, cell: &str) -> String {
    format!("envh:{env_id}:{row_id}:{cell}")
}

// ------------------------------------------------------------ 纯逻辑对比 ----

#[derive(Clone, Debug, PartialEq)]
pub struct DiffRow {
    pub key: String,
    pub label: String,
    /// only-source / only-target / different / same
    pub status: &'static str,
    pub source_value: Option<String>,
    pub target_value: Option<String>,
    pub source_secret: bool,
    pub target_secret: bool,
    pub source_enabled: bool,
    pub target_enabled: bool,
}

#[derive(Clone, Debug)]
struct IndexedRow {
    key: String,
    label: String,
    value: String,
    enabled: bool,
    secret: Option<bool>,
}

fn index_rows(rows: &[Value], case_insensitive: bool) -> Vec<IndexedRow> {
    let mut out: Vec<IndexedRow> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        let label = s(row, "key").trim().to_string();
        if label.is_empty() {
            continue;
        }
        let key = if case_insensitive { label.to_lowercase() } else { label.clone() };
        let indexed = IndexedRow {
            key: key.clone(),
            label,
            value: s(row, "value").to_string(),
            enabled: row_enabled(row),
            secret: row.get("secret").and_then(Value::as_bool),
        };
        if let Some(&at) = seen.get(&key) {
            if indexed.enabled {
                out[at] = indexed;
            }
        } else {
            seen.insert(key, out.len());
            out.push(indexed);
        }
    }
    out
}

/// Diff two key/value lists. Variables are compared case-sensitively, global
/// headers case-insensitively. Order mirrors the Web helper: source rows
/// (only-source / same / different) first, then only-target rows.
pub fn diff_key_value_lists(source: &[Value], target: &[Value], case_insensitive: bool) -> Vec<DiffRow> {
    let src = index_rows(source, case_insensitive);
    let dst = index_rows(target, case_insensitive);
    let mut rows = Vec::new();
    for row in &src {
        let other = dst.iter().find(|candidate| candidate.key == row.key);
        match other {
            None => rows.push(DiffRow {
                key: row.key.clone(),
                label: row.label.clone(),
                status: "only-source",
                source_value: Some(row.value.clone()),
                target_value: None,
                source_secret: row.secret.unwrap_or(false),
                target_secret: false,
                source_enabled: row.enabled,
                target_enabled: false,
            }),
            Some(target_row) => {
                let same = target_row.value == row.value && target_row.enabled == row.enabled;
                rows.push(DiffRow {
                    key: row.key.clone(),
                    label: row.label.clone(),
                    status: if same { "same" } else { "different" },
                    source_value: Some(row.value.clone()),
                    target_value: Some(target_row.value.clone()),
                    source_secret: row.secret.unwrap_or(false),
                    target_secret: target_row.secret.unwrap_or(false),
                    source_enabled: row.enabled,
                    target_enabled: target_row.enabled,
                });
            }
        }
    }
    for row in &dst {
        if !src.iter().any(|item| item.key == row.key) {
            rows.push(DiffRow {
                key: row.key.clone(),
                label: row.label.clone(),
                status: "only-target",
                source_value: None,
                target_value: Some(row.value.clone()),
                source_secret: false,
                target_secret: row.secret.unwrap_or(false),
                source_enabled: false,
                target_enabled: row.enabled,
            });
        }
    }
    rows
}

/// Merge the selected keys from source into target. Same-name target rows keep
/// their value unless `overwrite` is set (or the target row is disabled/blank).
/// Only enabled source rows are eligible. Returns the new target row list.
pub fn apply_env_merge(
    target: &[Value],
    source: &[Value],
    selected_keys: &HashSet<String>,
    overwrite: bool,
    case_insensitive: bool,
) -> Vec<Value> {
    let mut result: Vec<Value> = target.to_vec();
    if selected_keys.is_empty() {
        return result;
    }
    let src: Vec<IndexedRow> = index_rows(source, case_insensitive).into_iter().filter(|row| row.enabled).collect();
    for key in selected_keys {
        let Some(row) = src.iter().find(|row| &row.key == key) else { continue; };
        let position = result.iter().position(|item| {
            let label = s(item, "key").trim();
            if label.is_empty() {
                return false;
            }
            let candidate = if case_insensitive { label.to_lowercase() } else { label.to_string() };
            candidate == *key
        });
        match position {
            None => {
                let mut next = json!({
                    "id": fresh_id("var"),
                    "key": row.label,
                    "value": row.value,
                    "enabled": true,
                });
                if let Some(secret) = row.secret {
                    next["secret"] = json!(secret);
                }
                result.push(next);
            }
            Some(at) => {
                let target_enabled = row_enabled(&result[at]);
                let target_blank = s(&result[at], "key").trim().is_empty();
                if overwrite || !target_enabled || target_blank {
                    let id = result[at].get("id").cloned().unwrap_or_else(|| json!(fresh_id("var")));
                    let mut next = json!({
                        "id": id,
                        "key": row.label,
                        "value": row.value,
                        "enabled": true,
                    });
                    if let Some(secret) = row.secret {
                        next["secret"] = json!(secret);
                    }
                    result[at] = next;
                }
            }
        }
    }
    result
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriftRow {
    pub key: String,
    /// changed / only-initial / only-current
    pub status: &'static str,
    pub initial_value: Option<String>,
    pub current_value: Option<String>,
    pub secret: bool,
}

/// Drift between `initialVariables` (committed baseline) and `variables`.
/// An absent baseline field returns an empty vector (feature not enabled).
pub fn diff_env_drift(environment: &Value) -> Vec<DriftRow> {
    let Some(initial_rows) = environment.get("initialVariables").and_then(Value::as_array) else {
        return Vec::new();
    };
    let index = |rows: &[Value]| -> BTreeMap<String, (String, String, bool, bool)> {
        let mut out = BTreeMap::new();
        for row in rows {
            let key = s(row, "key").trim().to_string();
            if key.is_empty() {
                continue;
            }
            out.insert(key, (
                s(row, "value").to_string(),
                s(row, "value").to_string(),
                row_enabled(row),
                row_secret(row),
            ));
        }
        out
    };
    let initial = index(initial_rows);
    let current = index(arr(environment, "variables"));
    let mut rows = Vec::new();
    for (key, (initial_value, _, initial_enabled, initial_secret)) in &initial {
        match current.get(key) {
            None => rows.push(DriftRow {
                key: key.clone(),
                status: "only-initial",
                initial_value: Some(initial_value.clone()),
                current_value: None,
                secret: *initial_secret,
            }),
            Some((current_value, _, current_enabled, current_secret)) => {
                if initial_value != current_value || initial_enabled != current_enabled {
                    rows.push(DriftRow {
                        key: key.clone(),
                        status: "changed",
                        initial_value: Some(initial_value.clone()),
                        current_value: Some(current_value.clone()),
                        secret: *initial_secret || *current_secret,
                    });
                }
            }
        }
    }
    for (key, (current_value, _, _, current_secret)) in &current {
        if !initial.contains_key(key) {
            rows.push(DriftRow {
                key: key.clone(),
                status: "only-current",
                initial_value: None,
                current_value: Some(current_value.clone()),
                secret: *current_secret,
            });
        }
    }
    rows
}

/// Snapshot the current variables as a fresh baseline (new row ids).
pub fn commit_env_initial(environment: &Value) -> Vec<Value> {
    arr(environment, "variables").iter().map(|row| {
        let mut next = row.clone();
        next["id"] = json!(fresh_id("init"));
        next
    }).collect()
}

/// Clone the committed baseline back into working variables (new row ids).
pub fn restore_env_initial(environment: &Value) -> Option<Vec<Value>> {
    let initial = environment.get("initialVariables").and_then(Value::as_array)?;
    Some(initial.iter().map(|row| {
        let mut next = row.clone();
        next["id"] = json!(fresh_id("restore"));
        next
    }).collect())
}

/// Merge environment-level global headers into a request header list.
/// Request headers win by case-insensitive name; only enabled non-empty
/// global rows are appended. Returns a fresh list.
pub fn merge_global_headers(request_headers: &[Value], global_headers: &[Value]) -> Vec<Value> {
    if global_headers.is_empty() {
        return request_headers.to_vec();
    }
    let mut seen: HashSet<String> = request_headers.iter()
        .filter(|row| row_enabled(row) && !s(row, "key").trim().is_empty())
        .map(|row| s(row, "key").trim().to_lowercase())
        .collect();
    let mut out = request_headers.to_vec();
    let mut additions = Vec::new();
    for header in global_headers {
        if !row_enabled(header) || s(header, "key").trim().is_empty() {
            continue;
        }
        let key = s(header, "key").trim().to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let mut next = header.clone();
        next["id"] = json!(fresh_id("gh"));
        next["enabled"] = json!(true);
        additions.push(next);
    }
    if !additions.is_empty() {
        out.extend(additions);
    }
    out
}

// ------------------------------------------------------------------ UI ----

fn mf(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

fn selected_env_id(cx: &Cx<'_>) -> String {
    let envs = arr(&cx.snap.snapshot, "environments");
    let selected = mf(cx, "env.selected");
    if !selected.is_empty() && envs.iter().any(|env| s(env, "id") == selected) {
        return selected;
    }
    let active = s(&cx.snap.snapshot, "activeEnvironmentId").to_string();
    if !active.is_empty() && envs.iter().any(|env| s(env, "id") == active) {
        return active;
    }
    envs.first().map(|env| s(env, "id").to_string()).unwrap_or_default()
}

fn segmented(cx: &Cx<'_>, current: &str) -> Div {
    let p = palette(cx.mode);
    let items = [
        ("edit", cx.t("modals.env.tabEdit")),
        ("compare", cx.t("modals.env.tabCompare")),
        ("drift", cx.t("modals.env.tabDrift")),
    ];
    let mut row = div().flex().items_center().gap(px(4.)).p(px(3.)).rounded(px(8.))
        .bg(p.surface_muted).border_1().border_color(p.border);
    for (view, label_text) in items {
        let active = current == view;
        let view_owned = view.to_string();
        let cell = div().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(6.))
            .bg(if active { p.surface } else { p.surface_muted })
            .border_1().border_color(if active { p.brand[3] } else { p.surface_muted.alpha(0.) })
            .child(label(label_text, 11., if active { p.brand[6] } else { p.ink_soft }).font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }));
        row = row.child(clickable(cx, cell, move || {
            Intent::SetModalField("env.view".into(), view_owned.clone())
        }));
    }
    row
}

fn env_list(cx: &Cx<'_>, envs: &[Value], active_id: &str, selected_id: &str) -> Div {
    let p = palette(cx.mode);
    let mut col = div().w(px(192.)).flex_shrink_0().flex().flex_col().gap(px(6.));
    col = col.child(div().px(px(2.))
        .child(label(cx.t("modals.env.listHeader"), 10., p.ink_faint).font_weight(FontWeight::SEMIBOLD)));
    let mut list = div().flex().flex_col().gap(px(3.)).flex_1().min_h(px(0.)).scroll_y();
    for env in envs {
        let id = s(env, "id").to_string();
        let name = s(env, "name");
        let display = if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() };
        let active = id == active_id;
        let selected = id == selected_id;
        let select_id = id.clone();
        let dup_id = id.clone();
        let del_id = id.clone();
        let row = div().flex().flex_shrink_0().items_center().gap(px(4.)).px(px(6.)).h(px(32.)).rounded(px(6.))
            .border_1()
            .border_color(if selected { p.brand[3] } else { p.surface_muted.alpha(0.) })
            .bg(if selected { p.brand[0] } else if active { p.surface_muted } else { p.surface.alpha(0.) })
            .child(clickable(cx,
                div().flex_1().min_w(px(0.)).flex().items_center().gap(px(6.)).h_full()
                    .child(icon(if active { IconName::CircleCheck } else { IconName::Circle }, 12.,
                        if active { p.brand[6] } else { p.ink_faint }))
                    .child(raw_label(display, 11., if selected { p.ink } else { p.ink_soft })),
                move || Intent::EnvOp(json!({ "op": "select", "id": select_id.clone() }))))
            .child(super::widgets::clickable_tip(cx,
                div().w(px(22.)).h(px(22.)).flex().items_center().justify_center().rounded(px(5.))
                    .child(icon(IconName::Plus, 12., p.ink_faint)),
                format!("env-dup-{id}"),
                cx.t("modals.env.duplicateAria"),
                move || Intent::EnvOp(json!({ "op": "duplicate", "id": dup_id.clone() }))))
            .child(super::widgets::clickable_tip(cx,
                div().w(px(22.)).h(px(22.)).flex().items_center().justify_center().rounded(px(5.))
                    .child(icon(IconName::Trash, 12., p.ink_faint)),
                format!("env-del-{id}"),
                cx.t("modals.env.deleteAria"),
                move || Intent::EnvOp(json!({ "op": "request-delete", "id": del_id.clone() }))));
        list = list.child(row);
    }
    col = col.child(div().flex_1().min_h(px(0.)).child(list));
    col = col.child(button(cx, "env-create", cx.t("modals.env.newEnv"), || {
        Intent::EnvOp(json!({ "op": "create" }))
    }));
    col
}

fn kv_table(cx: &Cx<'_>, env_id: &str, field: &str, rows: &[Value], is_header: bool) -> Div {
    let p = palette(cx.mode);
    let border_soft = p.border.alpha(0.7);
    let mut table = div().flex().flex_col().flex_shrink_0().rounded(px(8.)).border_1().border_color(p.border)
        .bg(p.surface).overflow_hidden();
    let header = div().flex().flex_shrink_0().items_center().border_b_1().border_color(p.border).bg(p.surface_muted)
        .text_size(px(11.)).line_height(px(16.)).text_color(p.ink_faint).font_weight(FontWeight::MEDIUM)
        .child(div().w(px(34.)).py(px(6.)).flex().justify_center().child(checkbox(true, &p)))
        .child(div().flex_1().min_w(px(0.)).py(px(6.)).pl(px(8.)).border_l_1().border_color(border_soft)
            .child(cx.t(if is_header { "modals.env.headerKeyPlaceholder" } else { "modals.env.varKeyPlaceholder" })))
        .child(div().flex_1().min_w(px(0.)).py(px(6.)).pl(px(8.)).border_l_1().border_color(border_soft)
            .child(cx.t(if is_header { "modals.env.headerValuePlaceholder" } else { "modals.env.varValuePlaceholder" })))
        .child(div().w(px(92.)).py(px(6.)).flex().items_center().justify_center().gap(px(4.))
            .border_l_1().border_color(border_soft)
            .child(icon(IconName::LockKeyhole, 12., p.ink_faint))
            .child(label(cx.t("request.kv.col.secret"), 10., p.ink_faint)))
        .child(div().w(px(34.)));
    table = table.child(header);

    for row in rows {
        let row_id = s(row, "id").to_string();
        let enabled = row_enabled(row);
        let policy = secret_policy(row);
        let is_secret = policy == SecretPolicy::LocalOnly;
        let key_id = if is_header {
            env_header_input(env_id, &row_id, "key")
        } else {
            env_row_value_input(env_id, &row_id, "key")
        };
        let value_id = if is_header {
            env_header_input(env_id, &row_id, "value")
        } else {
            env_row_value_input(env_id, &row_id, "value")
        };
        let toggle_op = json!({
            "op": "toggle-env-row-enabled", "envId": env_id, "field": field,
            "rowId": row_id, "enabled": (!enabled).to_string(),
        });
        let secret_op = json!({
            "op": "toggle-env-row-secret", "envId": env_id, "field": field, "rowId": row_id,
        });
        let policy_op = json!({
            "op": "toggle-env-row-secret-policy", "envId": env_id, "field": field, "rowId": row_id,
        });
        let delete_op = json!({
            "op": "delete-env-row", "envId": env_id, "field": field, "rowId": row_id,
        });
        let toggle = clickable(cx,
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                .child(checkbox(enabled, &p)),
            move || Intent::EnvOp(toggle_op.clone()));
        let (policy_label, policy_color) = match policy {
            SecretPolicy::LocalOnly => (cx.t("request.kv.localOnly"), p.warn),
            SecretPolicy::Shared => (cx.t("request.kv.policy.shared"), p.ok),
            SecretPolicy::Auto => (cx.t("request.kv.policy.auto"), p.ink_faint),
        };
        let policy_text = raw_label(policy_label, 10., policy_color).font_weight(FontWeight::MEDIUM);
        let policy_text = if is_secret {
            policy_text
        } else {
            clickable(cx, policy_text, move || Intent::EnvOp(policy_op.clone()))
        };
        let secret_cell = div().w(px(92.)).h(px(36.)).flex().items_center().justify_center().gap(px(4.))
            .border_l_1().border_color(border_soft)
            .when(is_secret, |el| el.bg(p.warn_soft))
            .child(clickable(cx,
                checkbox(is_secret, &p),
                move || Intent::EnvOp(secret_op.clone())))
            .child(policy_text);
        let delete = clickable(cx,
            div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                .child(icon(IconName::Trash, 13., p.ink_faint)),
            move || Intent::EnvOp(delete_op.clone()));
        let key_placeholder = cx.t(if is_header { "modals.env.headerKeyPlaceholder" } else { "modals.env.varKeyPlaceholder" });
        let value_placeholder = if is_secret { "••••••••".to_string() } else if is_header { cx.t("modals.env.headerValuePlaceholder") } else { cx.t("modals.env.varValuePlaceholder") };
        table = table.child(
            div().flex().flex_shrink_0().items_center().border_b_1().border_color(border_soft)
                .when(!enabled, |el| el.opacity(0.55))
                .child(toggle)
                .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                    .border_l_1().border_color(border_soft)
                    .child(table_cell_input(cx, &key_id, &key_placeholder)))
                .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                    .border_l_1().border_color(border_soft)
                    .child(table_cell_input(cx, &value_id, &value_placeholder)))
                .child(secret_cell)
                .child(div().border_l_1().border_color(border_soft).child(delete)));
    }
    // Trailing placeholder row: editing promotes it in place.
    let placeholder_id = crate::workspace::placeholder_row_id(rows);
    let key_placeholder = cx.t(if is_header { "modals.env.headerKeyPlaceholder" } else { "modals.env.varKeyPlaceholder" });
    let value_placeholder = cx.t(if is_header { "modals.env.headerValuePlaceholder" } else { "modals.env.varValuePlaceholder" });
    let key_id = if is_header {
        env_header_input(env_id, &placeholder_id, "key")
    } else {
        env_row_value_input(env_id, &placeholder_id, "key")
    };
    let value_id = if is_header {
        env_header_input(env_id, &placeholder_id, "value")
    } else {
        env_row_value_input(env_id, &placeholder_id, "value")
    };
    table = table.child(
        div().flex().flex_shrink_0().items_center()
            .child(div().w(px(34.)).h(px(36.)).flex().items_center().justify_center()
                .child(checkbox(false, &p)))
            .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                .border_l_1().border_color(border_soft)
                .child(table_cell_input(cx, &key_id, &key_placeholder)))
            .child(div().flex_1().min_w(px(0.)).h(px(36.)).flex().items_center()
                .border_l_1().border_color(border_soft)
                .child(table_cell_input(cx, &value_id, &value_placeholder)))
            .child(div().w(px(92.)).h(px(36.)).border_l_1().border_color(border_soft))
            .child(div().w(px(34.)).h(px(36.)).border_l_1().border_color(border_soft)));
    table
}

/// Own the bounded modal height and let `gpui-component`'s scroll area track
/// the offset. A bare `overflow: scroll` div has no element state without an
/// explicit id, so GPUI never enabled scrolling on the edit column.
fn scroll_pane(col: Div) -> Div {
    div().flex().flex_col().flex_1().min_w(px(0.)).min_h(px(0.))
        .child(col.overflow_y_scrollbar())
}

fn edit_view(cx: &Cx<'_>, env: &Value, active_id: &str) -> Div {
    let p = palette(cx.mode);
    let env_id = s(env, "id").to_string();
    let name = s(env, "name");
    let active = env_id == active_id;
    let variables = arr(env, "variables");
    let headers = arr(env, "headers");
    let name_display = if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() };
    let mut col = div().flex().flex_col().gap(px(10.));

    let dup_id = env_id.clone();
    let set_active_id = env_id.clone();
    let mut name_row = div().flex().items_end().gap(px(8.))
        .child(div().flex_1().min_w(px(0.)).child(modal_field(
            cx, "env.name", &cx.t("modals.env.nameLabel"), &name_display, None,
        )));
    if !active {
        name_row = name_row.child(primary_button(cx, format!("env-set-current-{env_id}"), cx.t("modals.env.setCurrent"), move || {
            Intent::EnvOp(json!({ "op": "set-active", "id": set_active_id.clone() }))
        }));
    } else {
        name_row = name_row.child(pill(cx.t("modals.env.currentEnv"), p.brand[6], p.brand[0]));
    }
    name_row = name_row.child(button(cx, format!("env-dup-btn-{env_id}"), cx.t("modals.env.duplicate"), move || {
        Intent::EnvOp(json!({ "op": "duplicate", "id": dup_id.clone() }))
    }));
    col = col.child(name_row.flex_shrink_0());

    let vars_title = cx.t("modals.env.variablesLabel").replace("{count}", &variables.len().to_string());
    col = col.child(section_title(vars_title, &p).flex_shrink_0());
    col = col.child(kv_table(cx, &env_id, "variables", variables, false));
    col = col.child(hint_card(cx.t("modals.env.variablesHint"), &p).flex_shrink_0());

    let headers_title = cx.t("modals.env.headersLabel").replace("{count}", &headers.len().to_string());
    col = col.child(section_title(headers_title, &p).flex_shrink_0());
    col = col.child(kv_table(cx, &env_id, "headers", headers, true));
    col = col.child(hint_card(cx.t("modals.env.headersDesc"), &p).flex_shrink_0());

    // GPUI extra: JSON export / import of environments (preserved).
    let extras_open = mf(cx, "env.extras") == "1";
    let import_text = mf(cx, "env.import.text");
    let mut extras = div().flex().flex_col().gap(px(6.)).pt(px(4.))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "env-export", cx.t("core.export"), move || {
                Intent::EnvOp(json!({ "op": "export" }))
            }))
            .child(super::widgets::icon_button(cx, "env-extras-toggle", IconName::ChevronDown, 26., 13., extras_open,
                Some(cx.t("core.import").into()), move || {
                    Intent::SetModalField("env.extras".into(), if extras_open { "0" } else { "1" }.into())
                })));
    if extras_open {
        extras = extras.child(modal_field(cx, "env.import.text", &cx.t("core.import.title"), "粘贴 environments 数组或含 environments 的对象", Some(76.)))
            .child(div().flex().items_center().gap(px(6.))
                .child(button(cx, "env-import", cx.t("core.import"), move || {
                    Intent::EnvOp(json!({
                        "op": "import", "text": import_text,
                    }))
                }))
                .child(label(cx.t("modals.env.secretHint"), 9.5, p.ink_faint)));
    } else {
        extras = extras.child(label(cx.t("modals.env.secretHint"), 9.5, p.ink_faint));
    }
    col = col.child(hint_card(cx.t("modals.env.description"), &p).flex_shrink_0());
    col = col.child(extras.flex_shrink_0());
    scroll_pane(col)
}

fn value_cell(value: Option<&String>, secret: bool) -> String {
    match value {
        None => "—".into(),
        Some(_) if secret => "••••••••".into(),
        Some(text) => text.clone(),
    }
}

fn status_pill(cx: &Cx<'_>, status: &str) -> Div {
    let p = palette(cx.mode);
    let (text, color, bg) = match status {
        "same" => (cx.t("modals.env.status.same"), p.ok, p.ok_soft),
        "different" => (cx.t("modals.env.status.different"), p.warn, p.warn_soft),
        "only-source" => (cx.t("modals.env.status.onlySource"), p.brand[6], p.brand[0]),
        "only-target" => (cx.t("modals.env.status.onlyTarget"), p.ink_soft, p.surface_sunken),
        _ => (status.to_string(), p.ink_soft, p.surface_sunken),
    };
    pill(text, color, bg)
}

fn selected_set(cx: &Cx<'_>, field: &str) -> HashSet<String> {
    serde_json::from_str::<Vec<String>>(&mf(cx, field)).unwrap_or_default().into_iter().collect()
}

fn diff_table(
    cx: &Cx<'_>,
    title: String,
    rows: Vec<DiffRow>,
    selection_field: &str,
) -> Div {
    let p = palette(cx.mode);
    let border_soft = p.border.alpha(0.7);
    let selected = selected_set(cx, selection_field);
    let actionable_keys: Vec<String> = rows.iter()
        .filter(|row| row.status == "different" || row.status == "only-source")
        .map(|row| row.key.clone())
        .collect();
    let all_selected = !actionable_keys.is_empty() && actionable_keys.iter().all(|key| selected.contains(key));
    let header_title = cx.t("modals.env.mergeableCount")
        .replace("{title}", &title)
        .replace("{count}", &actionable_keys.len().to_string());
    let mut section = div().flex().flex_col().gap(px(4.)).flex_shrink_0();
    let mut head_row = div().flex().items_center().gap(px(8.))
        .child(div().flex_1().min_w(px(0.)).child(label(header_title, 10.5, p.ink_soft).font_weight(FontWeight::SEMIBOLD)));
    if !actionable_keys.is_empty() {
        let select_all_keys = actionable_keys;
        let select_all_field = selection_field.to_string();
        let select_all = clickable(cx,
            div().flex().items_center().gap(px(6.)).child(checkbox(all_selected, &p))
                .child(label(cx.t("modals.env.selectAll"), 10.5, p.ink_soft)),
            move || {
                let next: Vec<String> = if all_selected { Vec::new() } else { select_all_keys.clone() };
                Intent::SetModalField(select_all_field.clone(), serde_json::to_string(&next).unwrap_or_else(|_| "[]".into()))
            });
        head_row = head_row.child(select_all);
    }
    section = section.child(head_row);

    if rows.is_empty() {
        return section.child(hint_card(cx.t("modals.env.diffEmpty"), &p));
    }
    let mut table = div().flex().flex_col().flex_shrink_0().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).overflow_hidden();
    table = table.child(div().flex().flex_shrink_0().items_center().bg(p.surface_muted).border_b_1().border_color(p.border)
        .text_size(px(10.5)).text_color(p.ink_faint).font_weight(FontWeight::MEDIUM)
        .child(div().w(px(30.)).py(px(5.)).flex().justify_center())
        .child(div().w(px(160.)).py(px(5.)).pl(px(8.)).child("Key"))
        .child(div().flex_1().min_w(px(0.)).py(px(5.)).pl(px(8.)).child(cx.t("modals.env.sourceValue")))
        .child(div().flex_1().min_w(px(0.)).py(px(5.)).pl(px(8.)).child(cx.t("modals.env.targetValue")))
        .child(div().w(px(84.)).py(px(5.)).flex().justify_center().child(cx.t("modals.env.statusHeader"))));
    for row in &rows {
        let actionable = row.status == "different" || row.status == "only-source";
        let checked = actionable && selected.contains(&row.key);
        let select_cell = div().w(px(30.)).h(px(34.)).flex().items_center().justify_center()
            .child(checkbox(checked, &p));
        let toggle_cell = if actionable {
            let key = row.key.clone();
            let field = selection_field.to_string();
            clickable(cx, select_cell, move || Intent::EnvOp(json!({
                "op": "toggle-merge-select", "field": field, "key": key,
            })))
        } else {
            select_cell
        };
        table = table.child(div().flex().items_center().border_b_1().border_color(border_soft)
            .when(row.status == "same", |el| el.opacity(0.72))
            .child(toggle_cell)
            .child(div().w(px(160.)).h(px(34.)).pl(px(8.)).flex().items_center()
                .child(raw_mono(&row.label, 11., p.ink)))
            .child(div().flex_1().min_w(px(0.)).h(px(34.)).pl(px(8.)).flex().items_center().border_l_1().border_color(border_soft)
                .child(raw_mono(value_cell(row.source_value.as_ref(), row.source_secret), 10.5, p.ink_soft)))
            .child(div().flex_1().min_w(px(0.)).h(px(34.)).pl(px(8.)).flex().items_center().border_l_1().border_color(border_soft)
                .child(raw_mono(value_cell(row.target_value.as_ref(), row.target_secret), 10.5, p.ink_soft)))
            .child(div().w(px(84.)).h(px(34.)).flex().items_center().justify_center().border_l_1().border_color(border_soft)
                .child(status_pill(cx, row.status))));
    }
    section.child(table)
}

fn select_box(
    cx: &Cx<'_>,
    current_label: impl Into<String>,
    target: ContextMenuTarget,
    x: f32,
    y: f32,
) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().h(px(30.)).px(px(9.)).flex().items_center().justify_between().gap(px(8.))
            .rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted)
            .child(label(current_label.into(), 11., p.ink))
            .child(icon(IconName::ChevronDown, 12., p.ink_faint)),
        move || Intent::OpenContextMenu(Box::new(target.clone()), x, y))
}

fn compare_view(cx: &Cx<'_>, envs: &[Value], target: &Value) -> Div {
    let p = palette(cx.mode);
    let target_id = s(target, "id").to_string();
    let target_name = {
        let name = s(target, "name");
        if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() }
    };
    if envs.len() < 2 {
        return scroll_pane(div().flex().flex_col().child(empty_state(
            &cx.t("modals.env.compareEmptyTitle"), &cx.t("modals.env.compareEmptyDesc"), cx.mode,
        )));
    }
    let compare_source = mf(cx, "env.compareSource");
    let source = envs.iter()
        .find(|env| s(env, "id") != target_id && s(env, "id") == compare_source)
        .or_else(|| envs.iter().find(|env| s(env, "id") != target_id))
        .cloned()
        .unwrap_or_else(|| target.clone());
    let source_id = s(&source, "id").to_string();
    let source_name = {
        let name = s(&source, "name");
        if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() }
    };
    let options: Vec<(String, String)> = envs.iter()
        .filter(|env| s(env, "id") != target_id)
        .map(|env| {
            let id = s(env, "id").to_string();
            let name = s(env, "name");
            (id, if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() })
        })
        .collect();
    let picker = select_box(
        cx,
        source_name,
        ContextMenuTarget::ModalSelect {
            key: "env.compareSource".into(),
            title: cx.t("modals.env.sourceEnv"),
            options,
            current: source_id.clone(),
        },
        420.,
        140.,
    );
    let overwrite = mf(cx, "env.overwrite") == "1";
    let var_rows = diff_key_value_lists(arr(&source, "variables"), arr(target, "variables"), false);
    let header_rows = diff_key_value_lists(arr(&source, "headers"), arr(target, "headers"), true);
    let mut col = div().flex().flex_col().gap(px(10.));
    col = col.child(div().flex().flex_shrink_0().items_center().gap(px(10.)).flex_wrap()
        .child(label(cx.t("modals.env.target").replace("{name}", &target_name), 11., p.ink_soft))
        .child(div().w(px(200.)).child(picker)));
    let merged_count = mf(cx, "env.mergedCount");
    if !merged_count.is_empty() {
        let note = cx.t("modals.env.mergedNote")
            .replace("{count}", &merged_count)
            .replace("{source}", &mf(cx, "env.mergedSource"))
            .replace("{target}", &mf(cx, "env.mergedTarget"));
        col = col.child(hint_card(note, &p).flex_shrink_0());
    }
    col = col.child(diff_table(cx, cx.t("modals.env.variablesDiff"), var_rows.clone(), "env.merge.vars").flex_shrink_0());
    col = col.child(diff_table(cx, cx.t("modals.env.headersDiff"), header_rows.clone(), "env.merge.headers").flex_shrink_0());

    let actionable_vars: Vec<String> = var_rows.iter()
        .filter(|row| row.status == "different" || row.status == "only-source")
        .map(|row| row.key.clone()).collect();
    let actionable_headers: Vec<String> = header_rows.iter()
        .filter(|row| row.status == "different" || row.status == "only-source")
        .map(|row| row.key.clone()).collect();
    let selected_vars = selected_set(cx, "env.merge.vars");
    let selected_headers = selected_set(cx, "env.merge.headers");
    let var_keys: Vec<String> = actionable_vars.into_iter().filter(|key| selected_vars.contains(key)).collect();
    let header_keys: Vec<String> = actionable_headers.into_iter().filter(|key| selected_headers.contains(key)).collect();
    let merge_count = var_keys.len() + header_keys.len();
    let label_merge = cx.t("modals.env.mergeSelected").replace("{count}", &merge_count.to_string());
    let target_owned = target_id;
    let source_owned = source_id;
    let overwrite_field = "env.overwrite".to_string();
    let overwrite_next = !overwrite;
    let overwrite_toggle = clickable(cx,
        div().flex().items_center().gap(px(6.))
            .child(checkbox(overwrite, &p))
            .child(label(cx.t("modals.env.overwrite"), 10.5, p.ink_soft)),
        move || Intent::SetModalField(overwrite_field.clone(), if overwrite_next { "1" } else { "0" }.into()));
    let merge_button = if merge_count == 0 {
        div().ml_auto().opacity(0.45)
            .child(primary_button(cx, "env-merge-none", label_merge, || Intent::EnvOp(json!({ "op": "noop" }))))
    } else {
        let payload = json!({
            "op": "merge-env", "targetId": target_owned, "sourceId": source_owned,
            "variableKeys": var_keys, "headerKeys": header_keys, "overwrite": overwrite,
        });
        div().ml_auto().child(primary_button(cx, "env-merge", label_merge, move || Intent::EnvOp(payload.clone())))
    };
    col = col.child(div().flex().flex_shrink_0().items_center().gap(px(8.)).border_t_1().border_color(p.border).pt(px(6.))
        .child(overwrite_toggle)
        .child(merge_button));
    scroll_pane(col)
}

fn drift_view(cx: &Cx<'_>, target: &Value) -> Div {
    let p = palette(cx.mode);
    let env_id = s(target, "id").to_string();
    let has_baseline = target.get("initialVariables").and_then(Value::as_array).is_some();
    let rows = diff_env_drift(target);
    let mut col = div().flex().flex_col().gap(px(8.));
    let commit_id = env_id.clone();
    let restore_id = env_id;
    col = col.child(div().flex().flex_shrink_0().items_center().gap(px(8.))
        .child(primary_button(cx, "env-drift-commit", cx.t("modals.env.driftCommit"), move || {
            Intent::EnvOp(json!({ "op": "commit-baseline", "envId": commit_id.clone() }))
        }))
        .child(button(cx, "env-drift-restore", cx.t("modals.env.driftRestore"), move || {
            Intent::EnvOp(json!({ "op": "restore-baseline", "envId": restore_id.clone() }))
        })));
    col = col.child(hint_card(cx.t("modals.env.driftDesc"), &p).flex_shrink_0());
    if !has_baseline {
        return scroll_pane(col.child(empty_state("", &cx.t("modals.env.driftEmpty"), cx.mode)));
    }
    if rows.is_empty() {
        return scroll_pane(col.child(hint_card(cx.t("modals.env.driftNoChanges"), &p).flex_shrink_0()));
    }
    let border_soft = p.border.alpha(0.7);
    let mut table = div().flex().flex_col().flex_shrink_0().rounded(px(8.)).border_1().border_color(p.border).bg(p.surface).overflow_hidden();
    table = table.child(div().flex().flex_shrink_0().items_center().bg(p.surface_muted).border_b_1().border_color(p.border)
        .text_size(px(10.5)).text_color(p.ink_faint).font_weight(FontWeight::MEDIUM)
        .child(div().w(px(160.)).py(px(5.)).pl(px(8.)).child("Key"))
        .child(div().flex_1().py(px(5.)).pl(px(8.)).child(cx.t("modals.env.driftInitial")))
        .child(div().flex_1().py(px(5.)).pl(px(8.)).child(cx.t("modals.env.driftCurrent")))
        .child(div().w(px(96.)).py(px(5.)).flex().justify_center().child(cx.t("modals.env.statusHeader"))));
    for row in &rows {
        table = table.child(div().flex().flex_shrink_0().items_center().border_b_1().border_color(border_soft)
            .child(div().w(px(160.)).h(px(32.)).pl(px(8.)).flex().items_center().child(raw_mono(&row.key, 11., p.ink)))
            .child(div().flex_1().h(px(32.)).pl(px(8.)).flex().items_center().border_l_1().border_color(border_soft)
                .child(raw_mono(value_cell(row.initial_value.as_ref(), row.secret), 10.5, p.ink_soft)))
            .child(div().flex_1().h(px(32.)).pl(px(8.)).flex().items_center().border_l_1().border_color(border_soft)
                .child(raw_mono(value_cell(row.current_value.as_ref(), row.secret), 10.5, p.ink_soft)))
            .child(div().w(px(96.)).h(px(32.)).flex().items_center().justify_center().border_l_1().border_color(border_soft)
                .child(status_pill(cx, row.status))));
    }
    col = col.child(table);
    scroll_pane(col)
}

fn delete_confirm(cx: &Cx<'_>) -> Option<Div> {
    let pending = mf(cx, "env.pendingDelete");
    if pending.is_empty() {
        return None;
    }
    let p = palette(cx.mode);
    let env = arr(&cx.snap.snapshot, "environments").iter().find(|env| s(env, "id") == pending)?;
    let name = {
        let raw = s(env, "name");
        if raw.trim().is_empty() { cx.t("modals.env.unnamed") } else { raw.to_string() }
    };
    let active = s(&cx.snap.snapshot, "activeEnvironmentId") == pending;
    let active_suffix = if active { cx.t("modals.env.deleteMessageActive") } else { String::new() };
    let message = cx.t("modals.env.deleteMessage").replace("{name}", &name) + &active_suffix;
    let delete_id = pending.clone();
    let cancel_dispatch = Intent::EnvOp(json!({ "op": "cancel-delete" }));
    let delete_op = Intent::EnvOp(json!({ "op": "delete", "id": delete_id }));
    Some(div().flex().items_center().gap(px(8.)).p(px(10.)).rounded(px(8.))
        .border_1().border_color(p.danger).bg(p.danger_soft)
        .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.))
            .child(label(cx.t("modals.env.deleteTitle"), 11.5, p.danger).font_weight(FontWeight::SEMIBOLD))
            .child(label(message, 10.5, p.ink_soft)))
        .child(button(cx, "env-delete-cancel", cx.t("modals.importExport.cancel"), move || cancel_dispatch.clone()))
        .child(super::widgets::danger_button(cx, "env-delete-confirm", cx.t("modals.env.deleteTitle"), move || delete_op.clone())))
}

/// Modal body: 192px environment list column + the active view pane.
pub fn body(cx: &Cx<'_>) -> Div {
    let envs = arr(&cx.snap.snapshot, "environments");
    let active_id = s(&cx.snap.snapshot, "activeEnvironmentId").to_string();
    let selected_id = selected_env_id(cx);
    let view = mf(cx, "env.view");
    let view = if view.is_empty() { "edit".to_string() } else { view };

    let mut right = div().flex().flex_col().gap(px(8.)).flex_1().min_w(px(0.)).min_h(px(0.));
    let target = envs.iter().find(|env| s(env, "id") == selected_id).cloned();
    match target {
        None => {
            right = right.child(empty_state(
                &cx.t("modals.env.emptyTitle"), &cx.t("modals.env.emptyDesc"), cx.mode,
            ));
        }
        Some(target) => {
            let target_label = {
                let name = s(&target, "name");
                let display = if name.trim().is_empty() { cx.t("modals.env.unnamed") } else { name.to_string() };
                cx.t("modals.env.target").replace("{name}", &display)
            };
            right = right.child(div().flex().items_center().justify_between().gap(px(8.))
                .child(segmented(cx, &view))
                .child(label(target_label, 10., palette(cx.mode).ink_faint)));
            right = right.child(match view.as_str() {
                "compare" => compare_view(cx, envs, &target),
                "drift" => drift_view(cx, &target),
                _ => edit_view(cx, &target, &active_id),
            });
        }
    }
    if let Some(confirm) = delete_confirm(cx) {
        right = right.child(confirm);
    }
    div().flex().gap(px(12.)).h(px(452.)).min_h(px(0.))
        .child(env_list(cx, envs, &active_id, &selected_id))
        .child(div().w(px(1.)).h_full().bg(palette(cx.mode).border))
        .child(right)
}

/// Modal footer: single Done action on the right.
pub fn footer(cx: &Cx<'_>) -> Div {
    div().flex().items_center().justify_end().gap(px(8.)).pt(px(2.))
        .child(primary_button(cx, "env-done", cx.t("modals.env.done"), || Intent::CloseModal))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, key: &str, value: &str, enabled: bool, secret: bool) -> Value {
        json!({ "id": id, "key": key, "value": value, "enabled": enabled, "secret": secret })
    }

    #[test]
    fn secret_policy_distinguishes_private_shared_and_auto() {
        assert_eq!(secret_policy(&row("p", "TOKEN", "x", true, true)), SecretPolicy::LocalOnly);
        assert_eq!(secret_policy(&row("s", "TOKEN", "x", true, false)), SecretPolicy::Shared);
        assert_eq!(
            secret_policy(&json!({ "id": "a", "key": "BASE", "value": "x", "enabled": true })),
            SecretPolicy::Auto
        );
    }

    #[test]
    fn kv_table_root_does_not_shrink_inside_scroll_column() {
        use std::collections::HashMap;
        use crate::state::{DetailTab, EditorTab, ResponseTab, SideView};
        use crate::theme::ThemeMode;
        use crate::ui::Cx;
        use crate::workspace::WorkspaceSnapshot;
        use gpui_kit::Styled;

        let snap = WorkspaceSnapshot {
            snapshot: json!({
                "environments": [{
                    "id": "e1", "name": "开发",
                    "variables": [
                        { "id": "v1", "key": "BASE", "value": "https://api.test", "enabled": true },
                        { "id": "v2", "key": "TOKEN", "value": "secret", "enabled": true, "secret": true },
                    ],
                    "headers": [{ "id": "h1", "key": "X-Tenant", "value": "acme", "enabled": true, "secret": false }],
                }],
                "activeEnvironmentId": "e1",
                "settings": {},
            }),
            ..Default::default()
        };
        let inputs = HashMap::new();
        let textareas = HashMap::new();
        let cx = Cx {
            snap: &snap, mode: ThemeMode::Light, view: SideView::Apis, detail_tab: DetailTab::Debug,
            editor_tab: EditorTab::Params, response_tab: ResponseTab::Body,
            show_console: false, stacked: false, dispatch: None,
            inputs: &inputs, textareas: &textareas, var_menu: None,
            context_menu: None, window_width: 1440., window_height: 900.,
            split_h: None, split_v: None,
        };
        let env = &snap.snapshot["environments"][0];
        for (field, rows, is_header) in [
            ("variables", arr(env, "variables"), false),
            ("headers", arr(env, "headers"), true),
        ] {
            let mut table = kv_table(&cx, "e1", field, rows, is_header);
            assert_eq!(
                table.style().flex_shrink,
                Some(0.0),
                "{field} table root must keep its fixed row height instead of collapsing in the 452px modal",
            );
        }
    }

    #[test]
    fn diff_key_values_matches_web_rules() {
        let source = vec![row("a", "baseUrl", "https://a", true, false), row("b", "token", "t", true, false)];
        let target = vec![row("c", "baseUrl", "https://b", true, false), row("d", "only", "x", true, false)];
        let rows = diff_key_value_lists(&source, &target, false);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].key, "baseUrl");
        assert_eq!(rows[0].status, "different");
        assert_eq!(rows[1].status, "only-source");
        assert_eq!(rows[2].status, "only-target");
        // Case-insensitive header compare.
        let src = vec![row("a", "X-Tenant", "1", true, false)];
        let dst = vec![row("b", "x-tenant", "1", true, false)];
        assert_eq!(diff_key_value_lists(&src, &dst, true)[0].status, "same");
        assert_eq!(diff_key_value_lists(&src, &dst, false)[1].status, "only-target");
    }

    #[test]
    fn merge_selected_respects_overwrite_and_target_values() {
        let target = vec![row("t1", "BASE", "local", true, false), row("t2", "KEEP", "old", true, false)];
        let source = vec![
            row("s1", "BASE", "remote", true, true),
            row("s2", "NEW", "added", true, false),
            row("s3", "OFF", "disabled", false, false),
        ];
        let mut selected: HashSet<String> = ["BASE", "NEW", "OFF"].iter().map(|k| k.to_string()).collect();
        let kept = apply_env_merge(&target, &source, &selected, false, false);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0]["value"], "local");
        assert_eq!(kept[2]["key"], "NEW");
        assert_eq!(kept[2]["value"], "added");
        assert!(kept.iter().all(|row| row["key"] != "OFF"));
        let overwritten = apply_env_merge(&target, &source, &selected, true, false);
        assert_eq!(overwritten[0]["value"], "remote");
        assert_eq!(overwritten[0]["secret"], true);
        assert_eq!(overwritten[0]["id"], "t1");
        selected.clear();
        assert_eq!(apply_env_merge(&target, &source, &selected, true, false), target);
    }

    #[test]
    fn drift_requires_baseline_and_reports_changes() {
        let env = json!({ "id": "e1", "name": "x", "variables": [row("v1", "A", "1", true, false)] });
        assert!(diff_env_drift(&env).is_empty());
        let env = json!({
            "id": "e1", "name": "x",
            "initialVariables": [row("i1", "A", "1", true, false), row("i2", "B", "2", true, false), row("i3", "C", "3", true, true)],
            "variables": [row("v1", "A", "changed", true, false), row("v2", "C", "3", true, true), row("v3", "D", "4", true, false)],
        });
        let rows = diff_env_drift(&env);
        let status_of = |key: &str| rows.iter().find(|row| row.key == key).map(|row| row.status);
        assert_eq!(status_of("A"), Some("changed"));
        assert_eq!(status_of("B"), Some("only-initial"));
        assert_eq!(status_of("D"), Some("only-current"));
        assert!(rows.iter().find(|row| row.key == "A").is_some_and(|row| !row.secret));
        assert!(rows.iter().find(|row| row.key == "C").is_none());
        let baseline = commit_env_initial(&env);
        assert_eq!(baseline.len(), 3);
        assert_ne!(baseline[0]["id"], "v1");
        let mut with_baseline = env;
        with_baseline["initialVariables"] = json!(baseline);
        let restored = restore_env_initial(&with_baseline).unwrap();
        assert_eq!(restored.len(), 3);
        assert_eq!(restored[0]["value"], "changed");
    }

    #[test]
    fn global_headers_append_but_request_wins() {
        let request = vec![row("r1", "authorization", "Bearer local", true, false)];
        let global = vec![
            row("g1", "Authorization", "Bearer global", true, false),
            row("g2", "X-Tenant", "acme", true, false),
            row("g3", "X-Off", "no", false, false),
        ];
        let merged = merge_global_headers(&request, &global);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0]["value"], "Bearer local");
        assert_eq!(merged[1]["key"], "X-Tenant");
        assert_ne!(merged[1]["id"], "g2");
    }
}
