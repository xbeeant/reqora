//! Modal dialogs. Every dialog maps to a real workspace/service intent; for
//! capabilities that require a remote service the dialog shows the local
//! data that exists and labels the boundary instead of faking actions.

use gpui_kit::prelude::*;
use gpui_kit::base::FocusTrapElement;
use gpui_kit::{Div, MouseButton, Role, StatefulInteractiveElement, div, px};
use serde_json::{Value, json};

use crate::state::{Intent, SideView};
use crate::theme::{method_color, palette};

use super::widgets::ScrollExt;
use super::Cx;
use super::protocols;
use super::settings;
use gpui_kit::assets::IconName;
use super::widgets::{
    icon,
    button, chip, clickable, clickable_many, copy_clickable, danger_button, empty_state, field, label,
    modal_field, pill, primary_button, raw_label, raw_mono, raw_pill, result_box, section_title,
};

fn m(cx: &Cx<'_>, key: &str) -> String {
    cx.snap.modal_fields.get(key).cloned().unwrap_or_default()
}

/// Snapshot a modal field before a button closure: GPUI button callbacks own
/// captured values, not the transient render context.
fn m_static(snap: &crate::workspace::WorkspaceSnapshot, key: &str) -> String {
    snap.modal_fields.get(key).cloned().unwrap_or_default()
}

fn m_bool(cx: &Cx<'_>, key: &str, default: bool) -> bool {
    cx.snap.modal_fields.get(key).map(|v| v == "true" || v == "1").unwrap_or(default)
}

fn cancel_button(cx: &Cx<'_>, id: &'static str) -> Div {
    div().child(button(cx, id, "取消", || Intent::CloseModal))
}

fn row_actions(cx: &Cx<'_>, confirm: Div) -> Div {
    div().flex().items_center().gap(px(6.))
        .child(div().ml_auto())
        .child(cancel_button(cx, "modal-cancel"))
        .child(confirm)
}

// ---------------------------------------------------------------------------
// Search / environment / import-export / about / trash
// ---------------------------------------------------------------------------

fn search_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let q = cx.snap.search_query.to_lowercase();
    let mut results = div().flex().flex_col().gap(px(3.));
    let mut count = 0usize;
    if let Some(cols) = cx.snap.snapshot.get("collections").and_then(Value::as_array) {
        for col in cols {
            let col_name = col.get("name").and_then(Value::as_str).unwrap_or("");
            for item in col.get("items").and_then(Value::as_array).into_iter().flatten() {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                let method = item.get("method").and_then(Value::as_str).unwrap_or("GET");
                let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                if !q.is_empty()
                    && !name.to_lowercase().contains(&q)
                    && !method.to_lowercase().contains(&q)
                    && !url.to_lowercase().contains(&q)
                    && !col_name.to_lowercase().contains(&q)
                {
                    continue;
                }
                let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                count += 1;
                results = results.child(clickable(cx,
                    div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                        .child(pill("接口", p.brand[6], p.brand[0]))
                        .child(raw_label(method.to_string(), 10., method_color(method, cx.mode)))
                        .child(raw_label(name.to_string(), 11.5, p.ink))
                        .child(raw_label(col_name.to_string(), 9.5, p.ink_faint))
                        .child(raw_mono(url.to_string(), 9.5, p.ink_faint)),
                    move || Intent::SelectRequest(id.clone())));
            }
        }
    }
    if let Some(cases) = cx.snap.snapshot.get("cases").and_then(Value::as_array) {
        for case in cases {
            let name = case.get("name").and_then(Value::as_str).unwrap_or("");
            let group = case.get("group").and_then(Value::as_str).unwrap_or("");
            if !q.is_empty() && !name.to_lowercase().contains(&q) && !group.to_lowercase().contains(&q) {
                continue;
            }
            let id = case.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            count += 1;
            results = results.child(clickable(cx,
                div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(pill("用例", p.ok, p.ok_soft))
                    .child(raw_label(name.to_string(), 11.5, p.ink))
                    .child(raw_label(group.to_string(), 9.5, p.ink_faint)),
                move || Intent::CaseOp(json!({ "op": "open", "id": id.clone() }))));
        }
    }
    if let Some(scenarios) = cx.snap.snapshot.get("scenarios").and_then(Value::as_array) {
        for scenario in scenarios {
            let name = scenario.get("name").and_then(Value::as_str).unwrap_or("");
            if !q.is_empty() && !name.to_lowercase().contains(&q) {
                continue;
            }
            let id = scenario.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            count += 1;
            results = results.child(clickable(cx,
                div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(pill("场景", p.warn, p.warn_soft))
                    .child(raw_label(name.to_string(), 11.5, p.ink)),
                move || Intent::ScenarioOp(json!({ "op": "select", "id": id.clone() }))));
        }
    }
    if let Some(docs) = cx.snap.snapshot.get("docPages").and_then(Value::as_array) {
        for doc in docs {
            let title = doc.get("title").and_then(Value::as_str).unwrap_or("");
            if !q.is_empty() && !title.to_lowercase().contains(&q) {
                continue;
            }
            let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            count += 1;
            results = results.child(clickable_many(cx,
                div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                    .child(pill("文档", p.ink_soft, p.surface))
                    .child(raw_label(title.to_string(), 11.5, p.ink)),
                move || vec![
                    Intent::DocOp(json!({ "op": "select", "id": id.clone(), "view": "docs" })),
                    Intent::SetView(SideView::Docs),
                    Intent::CloseModal,
                ]));
        }
    }
    if count == 0 {
        results = results.child(empty_state("未找到匹配项", "尝试接口名、方法、URL、用例或文档标题", cx.mode));
    }
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "search.input", "搜索接口 / 用例 / 场景 / 文档…"))
        .child(label(format!("{count} 个结果"), 9.5, p.ink_faint))
        .child(div().h(px(300.)).scroll_y().child(results))
}

fn about_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let runtime = cx.snap.runtime.clone();
    let version = runtime.get("version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION"));
    let dir = runtime.get("dataDirectory").and_then(Value::as_str).unwrap_or("-");
    div().flex().flex_col().gap(px(8.))
        .child(div().flex().items_center().gap(px(8.))
            .child(super::widgets::brand_mark(34.))
            .child(div().flex().flex_col()
                .child(label(format!("Reqora GPUI 原生桌面端 v{version}"), 13., p.ink))
                .child(label("本地优先 · 多协议 API 工作台", 10.5, p.ink_faint))))
        .child(label("请求引擎：reqora-core（唯一发送链）", 11., p.ink_soft))
        .child(label("控制面：请求/用例/场景/套件/压测/历史/模型/文档/Hook 与保险库", 11., p.ink_soft))
        .child(label(format!("数据目录：{dir}"), 10., p.ink_faint))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "about-update", "检查更新", || Intent::OpenModal("update-checker".into())))
            .child(button(cx, "about-log", "错误日志", || Intent::OpenModal("error-log".into()))))
}

fn trash_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let trash = cx.snap.snapshot.get("trash").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex().flex_col().gap(px(4.));
    if trash.is_empty() {
        return col.child(empty_state(&cx.t("modals.trash.empty"), &cx.t("modals.trash.description"), cx.mode));
    }
    let mut list = div().flex().flex_col().gap(px(3.)).max_h(px(300.)).scroll_y();
    for item in &trash {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("已删除项").to_string();
        let kind = match item.get("payload").and_then(|p| p.get("kind")).and_then(Value::as_str).unwrap_or("item") {
            "request" => cx.t("modals.trash.type.request"),
            "case" => cx.t("modals.trash.type.case"),
            "scenario" => cx.t("modals.trash.type.scenario"),
            other => other.to_string(),
        };
        let r_id = id.clone();
        let d_id = id.clone();
        list = list.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).bg(p.surface_muted)
            .child(raw_pill(kind, p.brand[6], p.brand[0]))
            .child(div().flex_1().child(raw_label(name, 11., p.ink)))
            .child(button(cx, format!("trash-restore-{id}"), "还原", move || Intent::TrashOp(json!({
                "op": "restore", "id": r_id.clone(),
            }))))
            .child(button(cx, format!("trash-delete-{id}"), "永久删除", move || Intent::TrashOp(json!({
                "op": "delete", "id": d_id.clone(),
            })))));
    }
    let count_label = match crate::i18n::get_lang() {
        crate::i18n::Lang::En => format!("{} items", trash.len()),
        crate::i18n::Lang::Zh => format!("共 {} 项", trash.len()),
    };
    col = col.child(list)
        .child(div().flex().items_center().gap(px(6.))
            .child(label(count_label, 10., p.ink_faint))
            .child(div().ml_auto().child(danger_button(cx, "trash-purge-all", cx.t("modals.trash.emptyAll"), || {
                Intent::OpenModal("confirm-danger-purge-trash".into())
            }))));
    col
}

// ---------------------------------------------------------------------------
// Collections / requests / tabs context
// ---------------------------------------------------------------------------

fn collection_create_body(cx: &Cx<'_>) -> Div {
    let name = m(cx, "collection.create.name");
    div().flex().flex_col().gap(px(8.))
        .child(field(cx, "modal:collection.create.name", "集合名称"))
        .child(row_actions(cx, div().child(primary_button(cx, "collection-create-submit", "创建集合", move || {
            Intent::CollectionOp(json!({ "op": "create-collection", "name": name.clone() }))
        }))))
}

fn collection_rename_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "collection.rename.id");
    let name = m(cx, "collection.rename.name");
    div().flex().flex_col().gap(px(8.))
        .child(field(cx, "modal:collection.rename.name", "新的集合名称"))
        .child(row_actions(cx, div().child(primary_button(cx, "collection-rename-submit", "保存", move || {
            Intent::CollectionOp(json!({ "op": "rename-collection", "id": id.clone(), "name": name.clone() }))
        }))))
}

fn custom_method_body(cx: &Cx<'_>) -> Div {
    let current = m(cx, "customMethod.value");
    let error = m(cx, "method.error");
    let presets = div().flex().items_center().flex_wrap().gap(px(4.)).children(
        ["PROPFIND", "MKCOL", "REPORT", "TRACE", "PURGE"].into_iter().map(|preset| {
            let value = preset.to_string();
            button(cx, format!("preset-method-{preset}"), preset, move || {
                Intent::SetModalField("customMethod.value".into(), value.clone())
            })
        })
    );
    let mut col = div().flex().flex_col().gap(px(8.))
        .child(label("输入 RFC 9110 合法方法 token（1–32 位字母/数字及 !#$%&'*+-.^_`|~ 符号），例如 PROPFIND、MKCOL、REPORT。", 10.5, palette(cx.mode).ink_faint))
        .child(field(cx, "modal:customMethod.value", "例如 PROPFIND"))
        .child(presets);
    if !error.is_empty() {
        col = col.child(label(error, 11., palette(cx.mode).warn));
    }
    col.child(row_actions(cx, div().child(primary_button(cx, "custom-method-submit", "应用方法", move || {
        Intent::ApplyCustomMethod(current.clone())
    }))))
}

fn confirm_delete_collection_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "collection.delete.id");
    let name = m(cx, "collection.delete.name");
    div().flex().flex_col().gap(px(8.))
        .child(label(format!("将集合「{name}」及其全部接口移入回收站？"), 11., palette(cx.mode).ink))
        .child(row_actions(cx, div().child(danger_button(cx, "collection-delete-confirm", "删除集合", move || {
            Intent::CollectionOp(json!({ "op": "delete-collection", "id": id.clone() }))
        }))))
}

fn collection_folder_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "collection.folder.id");
    let name = m(cx, "collection.folder.name");
    let parent = m(cx, "collection.folder.parent");
    let full_name = if parent.is_empty() { name } else { format!("{parent}/{name}") };
    div().flex().flex_col().gap(px(8.))
        .child(field(cx, "modal:collection.folder.name", "文件夹名称（支持 父/子 路径）"))
        .child(label("文件夹按路径组织集合内的接口；新建接口后可在接口右键菜单中调整。", 10., p.ink_faint))
        .child(row_actions(cx, div().child(primary_button(cx, "collection-folder-submit", "创建文件夹", move || {
            Intent::CollectionOp(json!({ "op": "create-folder", "collectionId": id.clone(), "name": full_name.clone() }))
        }))))
}

fn folder_rename_body(cx: &Cx<'_>) -> Div {
    let cid = m(cx, "folder.ctx.collectionId");
    let path = m(cx, "folder.ctx.path");
    let name = m(cx, "folder.rename.name");
    let parent = path.rsplit_once('/').map(|(p, _)| format!("{p}/")).unwrap_or_default();
    div().flex().flex_col().gap(px(8.))
        .child(field(cx, "modal:folder.rename.name", "新的文件夹名称"))
        .child(row_actions(cx, div().child(primary_button(cx, "folder-rename-submit", "保存", move || {
            let target = format!("{parent}{}", name.trim());
            Intent::CollectionOp(json!({
                "op": "rename-folder", "collectionId": cid.clone(), "from": path.clone(), "to": target,
            }))
        }))))
}

fn confirm_delete_folder_body(cx: &Cx<'_>) -> Div {
    let cid = m(cx, "folder.ctx.collectionId");
    let path = m(cx, "folder.ctx.path");
    div().flex().flex_col().gap(px(8.))
        .child(label(format!("确定删除文件夹「{path}」吗？其中的接口会上移到上一级文件夹，不会被删除。"), 11., palette(cx.mode).ink))
        .child(row_actions(cx, div().child(danger_button(cx, "folder-delete-confirm", "删除文件夹", move || {
            Intent::CollectionOp(json!({ "op": "delete-folder", "collectionId": cid.clone(), "path": path.clone() }))
        }))))
}

fn collection_actions_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "collection.ctx.id");
    let name = m(cx, "collection.ctx.name");
    let collection_auth = cx.snap.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find(|col| col.get("id").and_then(Value::as_str) == Some(id.as_str())))
        .and_then(|col| col.get("auth")).cloned().unwrap_or_else(|| json!({ "type": "none" }));
    let auth_field = |key: &str| collection_auth.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let auth_type = collection_auth.get("type").and_then(Value::as_str).unwrap_or("none").to_string();
    let c1 = id.clone();
    let c2 = id.clone();
    let c3 = id.clone();
    let c4 = id.clone();
    let c5 = id;
    let n1 = name.clone();
    let n2 = name.clone();
    let auth_prefill = vec![
        Intent::SetModalField("collection.auth.id".into(), c2),
        Intent::SetModalField("collection.auth.type".into(), auth_type),
        Intent::SetModalField("collection.auth.token".into(), auth_field("token")),
        Intent::SetModalField("collection.auth.username".into(), auth_field("username")),
        Intent::SetModalField("collection.auth.password".into(), auth_field("password")),
        Intent::SetModalField("collection.auth.key".into(), auth_field("key")),
        Intent::SetModalField("collection.auth.value".into(), auth_field("value")),
        Intent::OpenModal("collection-auth".into()),
    ];
    let action_btn = |text: &str| div().px(px(8.)).py(px(4.)).rounded(px(5.)).border_1().border_color(p.border)
        .bg(p.surface_muted).child(raw_label(text.to_string(), 10., p.ink_soft));
    div().flex().flex_col().gap(px(6.))
        .child(label(format!("集合：{name}"), 11., p.ink))
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(clickable_many(cx, action_btn("重命名"), move || vec![
                Intent::SetModalField("collection.rename.id".into(), c1.clone()),
                Intent::SetModalField("collection.rename.name".into(), n1.clone()),
                Intent::OpenModal("collection-rename".into()),
            ]))
            .child(clickable_many(cx, action_btn("鉴权设置"), move || auth_prefill.clone()))
            .child(clickable_many(cx, action_btn("+ 新建接口"), move || vec![
                Intent::SetModalField("request.createCollectionId".into(), c3.clone()),
                Intent::SetModalField("request.create.name".into(), "".into()),
                Intent::OpenModal("request-create".into()),
            ]))
            .child(clickable_many(cx, action_btn("删除集合"), move || vec![
                Intent::SetModalField("collection.delete.id".into(), c4.clone()),
                Intent::SetModalField("collection.delete.name".into(), n2.clone()),
                Intent::OpenModal("confirm-delete-collection".into()),
            ])))
        .child(label(format!("集合 ID: {c5}"), 9., p.ink_faint))
        .child(row_actions(cx, div()))
}

fn collection_auth_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "collection.auth.id");
    let auth_type = {
        let v = m(cx, "collection.auth.type");
        if v.is_empty() { "none".to_string() } else { v }
    };
    let auth_for_save = |cx: &Cx<'_>| {
        let kind = m(cx, "collection.auth.type");
        match kind.as_str() {
            "bearer" => json!({ "type": "bearer", "token": m(cx, "collection.auth.token") }),
            "basic" => json!({ "type": "basic", "username": m(cx, "collection.auth.username"), "password": m(cx, "collection.auth.password") }),
            "apiKey" => json!({ "type": "apiKey", "key": m(cx, "collection.auth.key"), "value": m(cx, "collection.auth.value") }),
            _ => json!({ "type": "none" }),
        }
    };
    let auth = auth_for_save(cx);
    let cid = id;
    let mut col = div().flex().flex_col().gap(px(6.));
    let mut chips = div().flex().items_center().gap(px(5.));
    for (key, text) in [("none", "无"), ("bearer", "Bearer"), ("basic", "Basic"), ("apiKey", "API Key")] {
        chips = chips.child(chip(cx, text, auth_type == key, move || Intent::SetModalField("collection.auth.type".into(), key.into())));
    }
    col = col.child(chips);
    match auth_type.as_str() {
        "bearer" => col = col.child(field(cx, "modal:collection.auth.token", "Token 或 {{token}}")),
        "basic" => col = col.child(field(cx, "modal:collection.auth.username", "用户名"))
            .child(field(cx, "modal:collection.auth.password", "密码")),
        "apiKey" => col = col.child(field(cx, "modal:collection.auth.key", "Header / Query 名"))
            .child(field(cx, "modal:collection.auth.value", "值")),
        _ => col = col.child(label("该集合下的请求在「继承集合」鉴权时使用此配置。", 10., p.ink_faint)),
    }
    col.child(row_actions(cx, div().child(primary_button(cx, "collection-auth-save", "保存鉴权", move || {
        Intent::CollectionOp(json!({ "op": "set-auth", "collectionId": cid.clone(), "auth": auth.clone() }))
    }))))
}

/// Folder-level auth / scripts / variables. Variables live in the unified
/// variables modal; this dialog covers the folder override that requests
/// inherit (`inherit` = fall back to the parent folder or collection).
fn folder_config_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let collection_id = m(cx, "folder.ctx.collectionId");
    let path = m(cx, "folder.ctx.path");
    let collection = cx.snap.snapshot.get("collections").and_then(Value::as_array)
        .and_then(|cols| cols.iter().find(|col| col.get("id").and_then(Value::as_str) == Some(collection_id.as_str())));
    let config = collection
        .and_then(|col| col.get("folderConfigs").and_then(Value::as_object))
        .and_then(|configs| configs.get(&path));
    let current_auth = config.and_then(|config| config.get("auth"));
    let auth_type = {
        let value = m(cx, "folder.config.authType");
        if value.is_empty() {
            current_auth.and_then(|auth| auth.get("type")).and_then(Value::as_str).unwrap_or("inherit").to_string()
        } else {
            value
        }
    };
    let mut col = div().flex().flex_col().gap(px(6.));
    let mut chips = div().flex().items_center().gap(px(5.)).flex_wrap();
    for (key, text) in [
        ("inherit", "继承上级"),
        ("none", "无"),
        ("bearer", "Bearer"),
        ("basic", "Basic"),
        ("apiKey", "API Key"),
    ] {
        let key_owned = key;
        chips = chips.child(chip(cx, text, auth_type == key, move || {
            Intent::SetModalField("folder.config.authType".into(), key_owned.into())
        }));
    }
    col = col.child(chips);
    match auth_type.as_str() {
        "bearer" => col = col.child(super::widgets::field(cx, "modal:folder.config.token", "Token 或 {{token}}")),
        "basic" => col = col.child(super::widgets::field(cx, "modal:folder.config.username", "用户名"))
            .child(super::widgets::field(cx, "modal:folder.config.password", "密码")),
        "apiKey" => col = col.child(super::widgets::field(cx, "modal:folder.config.key", "Header / Query 名"))
            .child(super::widgets::field(cx, "modal:folder.config.value", "值")),
        _ => col = col.child(label("继承上级 = 未配置覆盖；显式「无」会关闭父级鉴权。", 10., p.ink_faint)),
    }
    col = col
        .child(modal_field(
            cx,
            "folder.config.preScript",
            "Pre-request 脚本（根 → 子文件夹 → 请求执行）",
            "vars.set('baseUrl', 'https://api.example.com');",
            Some(84.),
        ))
        .child(modal_field(
            cx,
            "folder.config.postScript",
            "Post-response 脚本（请求 → 子文件夹 → 父文件夹执行）",
            "test('状态 2xx', response.status >= 200 && response.status < 300);",
            Some(84.),
        ));
    let auth_type_static = m_static(cx.snap, "folder.config.authType");
    let token_static = m_static(cx.snap, "folder.config.token");
    let username_static = m_static(cx.snap, "folder.config.username");
    let password_static = m_static(cx.snap, "folder.config.password");
    let key_static = m_static(cx.snap, "folder.config.key");
    let value_static = m_static(cx.snap, "folder.config.value");
    let pre_script_static = m_static(cx.snap, "folder.config.preScript");
    let post_script_static = m_static(cx.snap, "folder.config.postScript");
    let save = primary_button(cx, "folder-config-save", "保存文件夹配置", move || {
        let mut auth = match auth_type_static.as_str() {
            "none" => json!({ "type": "none" }),
            "bearer" => json!({ "type": "bearer", "token": token_static.clone() }),
            "basic" => json!({ "type": "basic", "username": username_static.clone(), "password": password_static.clone() }),
            "apiKey" => json!({ "type": "apiKey", "key": key_static.clone(), "value": value_static.clone(), "location": "header" }),
            _ => Value::Null,
        };
        if auth.get("type").and_then(Value::as_str) == Some("apiKey")
            && value_static.trim().is_empty()
            && !token_static.trim().is_empty()
        {
            auth["value"] = json!(token_static.clone());
        }
        Intent::CollectionOp(json!({
            "op": "set-folder-config",
            "collectionId": collection_id.clone(),
            "path": path.clone(),
            "auth": auth,
            "preScript": pre_script_static.clone(),
            "postScript": post_script_static.clone(),
        }))
    });
    col.child(row_actions(cx, div().child(save)))
}

fn request_create_body(cx: &Cx<'_>) -> Div {
    let collection_id = m(cx, "request.createCollectionId");
    let name = m(cx, "request.create.name");
    div().flex().flex_col().gap(px(8.))
        .child(field(cx, "modal:request.create.name", "接口名称（留空自动命名）"))
        .child(label(if collection_id.is_empty() { "将创建到第一个集合".to_string() } else { format!("目标集合: {collection_id}") }, 9.5, palette(cx.mode).ink_faint))
        .child(row_actions(cx, div().child(primary_button(cx, "request-create-submit", "创建接口", move || {
            Intent::CollectionOp(json!({ "op": "create-request", "collectionId": collection_id.clone(), "name": name.clone() }))
        }))))
}

fn request_actions_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "request.ctx.id");
    let name = m(cx, "request.ctx.name");
    let col = m(cx, "request.ctx.collectionId");
    let move_col = m(cx, "request.move.collectionId");
    let rename_name = m(cx, "request.rename.name");
    let open_id = id.clone();
    let dup_id = id.clone();
    let ren_id = id.clone();
    let mov_id = id.clone();
    let del_id = id.clone();
    let mut col_choices = div().flex().items_center().gap(px(4.)).flex_wrap();
    let cols = cx.snap.snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
    for c in cols {
        let cid = c.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let cname = c.get("name").and_then(Value::as_str).unwrap_or("集合").to_string();
        let target = cid.clone();
        let req_for_move = id.clone();
        col_choices = col_choices.child(clickable(cx,
            div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(if cid == col { p.selection_border } else { p.border })
                .bg(if cid == col { p.brand[0] } else { p.surface_muted })
                .child(raw_label(cname, 9.5, p.ink_soft)),
            move || Intent::CollectionOp(json!({
                "op": "move-request", "requestId": req_for_move.clone(), "collectionId": target.clone(),
            }))));
    }
    div().flex().flex_col().gap(px(6.))
        .child(label(format!("接口：{name}"), 11., p.ink))
        .child(div().flex().items_center().gap(px(5.)).flex_wrap()
            .child(button(cx, "req-act-open", "打开", move || Intent::SelectRequest(open_id.clone())))
            .child(button(cx, "req-act-dup", "复制", move || Intent::CollectionOp(json!({
                "op": "duplicate-request", "id": dup_id.clone(),
            }))))
            .child(button(cx, "req-act-del", "移入回收站", move || Intent::CollectionOp(json!({
                "op": "delete-request", "id": del_id.clone(),
            })))))
        .child(label("重命名", 10., p.ink_soft))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().child(field(cx, "modal:request.rename.name", "新的接口名称")))
            .child(button(cx, "req-act-rename", "保存名称", move || Intent::CollectionOp(json!({
                "op": "rename-request", "id": ren_id.clone(), "name": rename_name.clone(),
            })))))
        .child(label("移动到集合", 10., p.ink_soft))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().child(col_choices))
            .child(button(cx, "req-act-move", "移动", move || Intent::CollectionOp(json!({
                "op": "move-request", "requestId": mov_id.clone(), "collectionId": move_col.clone(),
            })))))
}

fn confirm_delete_case_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "case.delete.id");
    let name = m(cx, "case.delete.name");
    div().flex().flex_col().gap(px(8.))
        .child(label(format!("删除用例「{name}」？删除后可在回收站还原。"), 11., palette(cx.mode).ink))
        .child(row_actions(cx, div().child(danger_button(cx, "case-delete-confirm", "删除用例", move || {
            Intent::CaseOp(json!({ "op": "delete", "id": id.clone() }))
        }))))
}

fn case_create_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let request_id = m(cx, "case.create.requestId");
    let name = m(cx, "case.create.name");
    let group = m(cx, "case.create.group");
    let desc = m(cx, "case.create.desc");
    let expected_raw = m(cx, "case.create.expected");
    let expected: Option<u64> = expected_raw.trim().parse::<u64>().ok();
    div().flex().flex_col().gap(px(6.))
        .child(label(if request_id.is_empty() { "基于当前编辑器草稿创建用例".to_string() } else { format!("基于接口 {request_id} 创建用例") }, 10., p.ink_faint))
        .child(field(cx, "modal:case.create.name", "用例名称"))
        .child(field(cx, "modal:case.create.group", "分组（如 正向 / 异常 / 边界）"))
        .child(field(cx, "modal:case.create.expected", "期望状态码（留空不校验状态码）"))
        .child(field(cx, "modal:case.create.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "case-create-submit", "创建用例", move || {
            Intent::CaseOp(json!({
                "op": "create", "requestId": request_id.clone(), "name": name.clone(), "group": group.clone(),
                "description": desc.clone(), "expectedStatus": expected,
            }))
        }))))
}

fn case_edit_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "case.edit.id");
    let name = m(cx, "case.edit.name");
    let group = m(cx, "case.edit.group");
    let expected_raw = m(cx, "case.edit.expected");
    let expected: Option<u64> = expected_raw.trim().parse::<u64>().ok();
    let desc = m(cx, "case.edit.desc");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:case.edit.name", "用例名称"))
        .child(field(cx, "modal:case.edit.group", "分组"))
        .child(field(cx, "modal:case.edit.expected", "期望状态码"))
        .child(field(cx, "modal:case.edit.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "case-edit-submit", "保存用例", move || {
            Intent::CaseOp(json!({
                "op": "update", "id": id.clone(), "name": name.clone(), "group": group.clone(),
                "description": desc.clone(), "expectedStatus": if expected.is_some() { json!(expected) } else { Value::Null },
            }))
        }))))
}

// ---------------------------------------------------------------------------
// Scenarios / suites
// ---------------------------------------------------------------------------

fn scenario_create_body(cx: &Cx<'_>) -> Div {
    let name = m(cx, "scenario.create.name");
    let desc = m(cx, "scenario.create.desc");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:scenario.create.name", "场景名称"))
        .child(field(cx, "modal:scenario.create.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "scenario-create-submit", "创建场景", move || {
            Intent::ScenarioOp(json!({ "op": "create", "name": name.clone(), "description": desc.clone() }))
        }))))
}

fn scenario_edit_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "scenario.edit.id");
    let name = m(cx, "scenario.edit.name");
    let desc = m(cx, "scenario.edit.desc");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:scenario.edit.name", "场景名称"))
        .child(field(cx, "modal:scenario.edit.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "scenario-edit-submit", "保存场景", move || {
            Intent::ScenarioOp(json!({ "op": "update", "id": id.clone(), "name": name.clone(), "description": desc.clone() }))
        }))))
}

fn step_edit_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let scenario_id = m(cx, "step.scenarioId");
    let step_id = m(cx, "step.id");
    let name = m(cx, "step.name");
    let kind = {
        let v = m(cx, "step.kind");
        if v.is_empty() { "inline".to_string() } else { v }
    };
    let case_id = m(cx, "step.caseId");
    let wait_ms = m(cx, "step.waitMs");
    let db_url = m(cx, "step.dbUrl");
    let db_sql = m(cx, "step.dbSql");
    let url = m(cx, "step.url");
    let method = m(cx, "step.method");
    let repeat_count = m(cx, "step.repeatCount");
    let repeat_over = m(cx, "step.repeatOver");
    let repeat_item_var = m(cx, "step.repeatItemVar");
    let repeat_index_var = m(cx, "step.repeatIndexVar");
    let condition_var = m(cx, "step.conditionVar");
    let condition_op = {
        let value = m(cx, "step.conditionOp");
        if value.trim().is_empty() { "eq".to_string() } else { value }
    };
    let condition_value = m(cx, "step.conditionValue");
    let db_mode = {
        let value = m(cx, "step.dbMode");
        if value.is_empty() { "query".to_string() } else { value }
    };
    let db_max_rows = {
        let value = m(cx, "step.dbMaxRows");
        if value.trim().is_empty() { "100".to_string() } else { value }
    };
    let db_extracts = m(cx, "step.dbExtracts");
    let db_asserts = m(cx, "step.dbAsserts");
    let is_new = step_id.is_empty();
    let mut kinds = div().flex().items_center().gap(px(5.)).flex_wrap();
    for (key, text) in [("inline", "当前接口"), ("case", "引用用例"), ("wait", "等待"), ("db", "数据库步骤")] {
        kinds = kinds.child(chip(cx, text, kind == key, move || Intent::SetModalField("step.kind".into(), key.into())));
    }
    let mut col = div().flex().flex_col().gap(px(6.)).max_h(px(430.)).scroll_y();
    col = col.child(div().flex().items_center().gap(px(6.))
        .child(label("步骤类型", 10.5, p.ink_soft)).child(kinds));
    let mut payload = json!({
        "scenarioId": scenario_id, "stepId": step_id, "name": name, "kind": kind,
        "caseId": case_id, "waitMs": wait_ms, "dbUrl": db_url, "dbSql": db_sql,
        "url": url, "method": method,
        "repeatCount": repeat_count, "repeatOver": repeat_over,
        "repeatItemVar": repeat_item_var, "repeatIndexVar": repeat_index_var,
        "conditionVar": condition_var, "conditionOp": condition_op, "conditionValue": condition_value,
        "dbMode": db_mode, "dbMaxRows": db_max_rows,
        "dbExtracts": db_extracts, "dbAsserts": db_asserts,
    });
    payload["op"] = json!(if is_new { "add-step" } else { "update-step" });
    let submit = primary_button(cx, if is_new { "step-add-submit" } else { "step-edit-submit" }, if is_new { "添加步骤" } else { "保存步骤" }, move || {
        Intent::ScenarioOp(payload.clone())
    });
    col = col.child(modal_field(cx, "step.name", "步骤名称", "步骤名称", None));
    match kind.as_str() {
        "wait" => col = col.child(modal_field(cx, "step.waitMs", "等待毫秒数（0-60000）", "1000", None)),
        "case" => col = col.child(modal_field(cx, "step.caseId", "用例 ID", "用例 ID", None)),
        "db" => {
            let mut modes = div().flex().items_center().gap(px(5.));
            for (key, text) in [("query", "查询 rows"), ("execute", "执行受影响行数")] {
                modes = modes.child(chip(cx, text, db_mode == key, move || Intent::SetModalField("step.dbMode".into(), key.into())));
            }
            col = col.child(div().flex().items_center().gap(px(6.))
                    .child(label("执行模式", 10.5, p.ink_soft)).child(modes))
                .child(modal_field(cx, "step.dbUrl", "数据库连接串（也支持 {{变量}}）", "postgres://user@host/db", None))
                .child(modal_field(cx, "step.dbSql", "SQL（URL 与 SQL 均做 {{变量}} 替换）", "select 1", Some(70.)))
                .child(modal_field(cx, "step.dbMaxRows", "查询最大行数（1-100000）", "100", None))
                .child(modal_field(cx, "step.dbExtracts", "结果提取（每行 varName=column@row）", "userId=id@0", Some(62.)));
            if db_mode != "execute" {
                col = col.child(modal_field(
                    cx, "step.dbAsserts", "结果断言（每行 rows eq 2 或 cell.column@row contains value）",
                    "rows eq 2", Some(62.),
                ));
            }
        }
        _ => col = col.child(modal_field(cx, "step.url", "请求 URL", "https://{{baseUrl}}/health", None))
            .child(modal_field(cx, "step.method", "方法", "GET", None)),
    }
    if kind != "wait" {
        col = col.child(label("循环控制（次数或遍历变量，二选一；单步上限 100 次）", 10., p.ink_soft))
            .child(modal_field(cx, "step.repeatCount", "固定次数（1-100，留空表示不循环）", "1", None))
            .child(modal_field(cx, "step.repeatOver", "遍历数组变量名（JSON 数组字符串，优先于次数）", "items", None))
            .child(modal_field(cx, "step.repeatItemVar", "元素变量名（默认 item）", "item", None))
            .child(modal_field(cx, "step.repeatIndexVar", "下标变量名（可选，0 起）", "index", None));
    }
    let mut ops = div().flex().items_center().gap(px(4.)).flex_wrap();
    for op in ["eq", "ne", "gt", "gte", "lt", "lte", "contains", "exists"] {
        ops = ops.child(chip(cx, op, condition_op == op, move || Intent::SetModalField("step.conditionOp".into(), op.into())));
    }
    col = col.child(label("条件门（变量不存在或条件不满足时跳过本步骤，不中断链路）", 10., p.ink_soft))
        .child(modal_field(cx, "step.conditionVar", "条件变量名（留空表示无条件）", "userId", None))
        .child(div().flex().items_center().gap(px(6.)).child(label("操作符", 10.5, p.ink_soft)).child(ops))
        .child(modal_field(cx, "step.conditionValue", "条件值", "42", None));
    col.child(row_actions(cx, div().child(submit)))
}

fn extract_add_body(cx: &Cx<'_>) -> Div {
    let scenario_id = m(cx, "extract.scenarioId");
    let step_id = m(cx, "extract.stepId");
    let var = m(cx, "extract.var");
    let source = {
        let v = m(cx, "extract.source");
        if v.is_empty() { "json".to_string() } else { v }
    };
    let path = m(cx, "extract.path");
    let mut sources = div().flex().items_center().gap(px(5.));
    for (key, text) in [("json", "JSONPath"), ("header", "响应头"), ("status", "状态码")] {
        sources = sources.child(chip(cx, text, source == key, move || Intent::SetModalField("extract.source".into(), key.into())));
    }
    div().flex().flex_col().gap(px(6.))
        .child(label("提取到的值会写入场景变量，供后续步骤 {{变量}} 使用", 10., palette(cx.mode).ink_faint))
        .child(field(cx, "modal:extract.var", "变量名"))
        .child(div().flex().items_center().gap(px(6.)).child(label("来源", 10.5, palette(cx.mode).ink_soft)).child(sources))
        .child(field(cx, "modal:extract.path", "路径（JSONPath 如 $.data.id / 响应头名 / 留空）"))
        .child(row_actions(cx, div().child(primary_button(cx, "extract-add-submit", "添加提取", move || {
            Intent::ScenarioOp(json!({
                "op": "add-extract", "scenarioId": scenario_id.clone(), "stepId": step_id.clone(),
                "varName": var.clone(), "source": source.clone(), "path": path.clone(),
            }))
        }))))
}

fn dataset_edit_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let scenario_id = m(cx, "dataset.scenarioId");
    let csv = m(cx, "dataset.csv");
    div().flex().flex_col().gap(px(6.))
        .child(label("CSV 首行为表头，每行数据是一轮执行；行内键值注入场景变量（覆盖环境变量，不覆盖步骤提取结果），最多 200 行。", 10., p.ink_faint))
        .child(modal_field(cx, "dataset.csv", "数据集 CSV", "userId,name\n1,Ada", Some(220.)))
        .child(row_actions(cx, div().child(primary_button(cx, "dataset-save-submit", "应用数据集", move || {
            Intent::ScenarioOp(json!({
                "op": "set-dataset", "scenarioId": scenario_id.clone(), "csv": csv.clone(),
            }))
        }))))
}

fn suite_create_body(cx: &Cx<'_>) -> Div {
    let name = m(cx, "suite.create.name");
    let desc = m(cx, "suite.create.desc");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:suite.create.name", "套件名称"))
        .child(field(cx, "modal:suite.create.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "suite-create-submit", "创建套件", move || {
            Intent::SuiteOp(json!({ "op": "create", "name": name.clone(), "description": desc.clone() }))
        }))))
}

fn suite_edit_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "suite.edit.id");
    let name = m(cx, "suite.edit.name");
    let desc = m(cx, "suite.edit.desc");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:suite.edit.name", "套件名称"))
        .child(field(cx, "modal:suite.edit.desc", "描述"))
        .child(row_actions(cx, div().child(primary_button(cx, "suite-edit-submit", "保存套件", move || {
            Intent::SuiteOp(json!({ "op": "update", "id": id.clone(), "name": name.clone(), "description": desc.clone() }))
        }))))
}

fn confirm_delete_suite_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "suite.delete.id");
    div().flex().flex_col().gap(px(8.))
        .child(label("删除该套件及其成员编排？（不会删除被引用的用例和场景）", 11., p.ink))
        .child(row_actions(cx, div().child(danger_button(cx, "suite-delete-confirm", "删除套件", move || {
            Intent::SuiteOp(json!({ "op": "delete", "id": id.clone() }))
        }))))
}

// ---------------------------------------------------------------------------
// Models / docs / revisions / mock rule
// ---------------------------------------------------------------------------

fn model_generate_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "model.gen.id");
    let name = m(cx, "model.gen.name");
    let sample = m(cx, "model.gen.sample");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:model.gen.name", "模型名称"))
        .child(modal_field(cx, "model.gen.sample", "示例 JSON", "粘贴示例 JSON，自动推断 JSON Schema", Some(140.)))
        .child(row_actions(cx, div().child(primary_button(cx, "model-generate-submit", "生成 Schema", move || {
            Intent::ModelOp(json!({
                "op": "generate", "id": id.clone(), "name": name.clone(), "sample": sample.clone(),
            }))
        }))))
}

fn confirm_delete_model_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "model.delete.id");
    div().flex().flex_col().gap(px(8.))
        .child(label("删除该数据模型？", 11., palette(cx.mode).ink))
        .child(row_actions(cx, div().child(danger_button(cx, "model-delete-confirm", "删除模型", move || {
            Intent::ModelOp(json!({ "op": "delete", "id": id.clone() }))
        }))))
}

fn doc_create_body(cx: &Cx<'_>) -> Div {
    let title = m(cx, "doc.create.title");
    let slug = m(cx, "doc.create.slug");
    let group = m(cx, "doc.create.group");
    let body = m(cx, "doc.create.body");
    div().flex().flex_col().gap(px(6.))
        .child(field(cx, "modal:doc.create.title", "文档标题"))
        .child(field(cx, "modal:doc.create.slug", "Slug（如 api-guide）"))
        .child(field(cx, "modal:doc.create.group", "分组（如 指南）"))
        .child(modal_field(cx, "doc.create.body", "Markdown 正文", "# 标题\n\n内容…", Some(120.)))
        .child(row_actions(cx, div().child(primary_button(cx, "doc-create-submit", "创建文档", move || {
            Intent::DocOp(json!({
                "op": "create", "title": title.clone(), "slug": slug.clone(), "group": group.clone(), "body": body.clone(),
            }))
        }))))
}

fn confirm_delete_doc_body(cx: &Cx<'_>) -> Div {
    let id = m(cx, "doc.delete.id");
    div().flex().flex_col().gap(px(8.))
        .child(label("删除该文档页？生成站点将不再包含此页。", 11., palette(cx.mode).ink))
        .child(row_actions(cx, div().child(danger_button(cx, "doc-delete-confirm", "删除文档", move || {
            Intent::DocOp(json!({ "op": "delete", "id": id.clone() }))
        }))))
}

fn docs_page_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let pages = cx.snap.snapshot.get("docPages").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut col = div().flex().flex_col().gap(px(5.));
    if pages.is_empty() {
        col = col.child(empty_state("暂无文档页", "创建文档页后可在文档视图编辑并导出站点", cx.mode));
    }
    for page in &pages {
        let id = page.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let title = page.get("title").and_then(Value::as_str).unwrap_or("文档").to_string();
        let slug = page.get("slug").and_then(Value::as_str).unwrap_or("").to_string();
        let select_id = id;
        col = col.child(clickable_many(cx,
            div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
                .child(raw_label(title, 11., p.ink))
                .child(raw_mono(slug, 9.5, p.ink_faint)),
            move || vec![
                Intent::DocOp(json!({ "op": "select", "id": select_id.clone() })),
                Intent::SetView(SideView::Docs),
                Intent::CloseModal,
            ]));
    }
    col = col.child(row_actions(cx, div().child(primary_button(cx, "docs-page-generate", "生成文档站点", || {
        Intent::DocOp(json!({ "op": "export-site" }))
    }))));
    col
}

fn docs_site_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let path = m(cx, "docsSitePath");
    let html = m(cx, "docsSiteHtml");
    let html_for_copy = html.clone();
    let copy = copy_clickable(html_for_copy,
        div().px(px(7.)).py(px(3.)).rounded(px(5.)).border_1().border_color(p.border).bg(p.surface)
            .child(label("复制 HTML", 9.5, p.ink_soft)), &p, "复制");
    div().flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(6.))
            .child(label(if path.is_empty() { "尚未生成".to_string() } else { format!("已导出: {path}") }, 10.5, p.ink_soft))
            .child(div().ml_auto().flex().items_center().gap(px(5.))
                .child(copy)
                .child(button(cx, "docs-site-regenerate", "重新生成", || Intent::DocOp(json!({ "op": "export-site" }))))))
        .child(div().h(px(300.)).scroll_y().rounded(px(6.)).border_1().border_color(p.border)
            .bg(p.code_bg).p(px(8.))
            .child(if html.is_empty() { label("点击「重新生成」由本地工作区生成只读静态 HTML 文档站点", 9.5, p.code_ink) } else { raw_mono(html, 9.5, p.code_ink) }))
}

fn revision_diff_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let Some(diff) = cx.snap.revision_diff.clone() else {
        return label("暂无比较结果", 11., p.ink_faint);
    };
    let rev = diff.get("revision").cloned().unwrap_or(Value::Null);
    let cur = diff.get("current").cloned().unwrap_or(Value::Null);
    let changes = diff.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut change_col = div().flex().flex_col().gap(px(1.));
    if changes.is_empty() {
        change_col = change_col.child(label("内容指纹一致，无行为字段变化", 10., p.ink_faint));
    } else {
        for change in changes {
            let text = change.as_str().unwrap_or_default();
            if !text.is_empty() {
                change_col = change_col.child(raw_label(format!("• {text}"), 10., p.ink_soft));
            }
        }
    }
    let mut rows = div().flex().flex_col().gap(px(3.));
    for key in ["protocol", "method", "url", "headers", "query", "body", "auth", "preScript", "postScript", "assertions", "stream"] {
        let old_v = rev.get(key).cloned().unwrap_or(Value::Null);
        let new_v = cur.get(key).cloned().unwrap_or(Value::Null);
        if old_v == new_v { continue; }
        let old_text = match &old_v {
            Value::String(text) => text.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        let new_text = match &new_v {
            Value::String(text) => text.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        rows = rows.child(div().flex().flex_col().gap(px(1.)).px(px(6.)).py(px(4.)).rounded(px(5.)).bg(p.surface_muted)
            .child(raw_label(key.to_string(), 10., p.ink_soft))
            .child(raw_mono(format!("- {old_text}"), 9.5, p.danger))
            .child(raw_mono(format!("+ {new_text}"), 9.5, p.ok)));
    }
    let revision_id = diff.get("revisionId").and_then(Value::as_str).unwrap_or_default().to_string();
    let at = diff.get("at").and_then(Value::as_u64).unwrap_or(0);
    let lineage = if at > 0 {
        format!("旧修订 {} · 记录于 {} ms", if revision_id.is_empty() { "—" } else { revision_id.as_str() }, at)
    } else {
        "旧修订".to_string()
    };
    div().flex().flex_col().gap(px(6.))
        .child(div().flex().items_center().gap(px(5.))
                .child(label("旧修订", 11., p.ink_soft))
                .child(super::widgets::icon(IconName::ArrowRight, 10., p.ink_faint))
                .child(label("当前保存版本", 11., p.ink_soft))
                .child(raw_label(lineage, 9., p.ink_faint)))
        .child(label("变更摘要（对照 Web RevisionList）", 10.5, p.ink_soft))
        .child(div().rounded(px(6.)).border_1().border_color(p.border).bg(p.surface_muted).p(px(6.)).child(change_col))
        .child(div().h(px(240.)).scroll_y().child(rows))
        .child(row_actions(cx, div().child(primary_button(cx, "revision-restore-from-diff", "恢复此修订", move || {
            Intent::RevisionOp(json!({ "op": "restore", "id": revision_id.clone() }))
        }))))
}

fn history_compare_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let baseline = m(cx, "history.compare.baseline");
    let target = m(cx, "history.compare.target");
    let items = cx.snap.history_items.clone();
    let mut col = div().flex().flex_col().gap(px(5.));
    if items.len() < 2 {
        return col.child(empty_state("至少需要两条历史记录", "发送请求或运行用例/场景后，可在此选择基线与目标响应做对比", cx.mode));
    }
    col = col.child(div().flex().items_center().gap(px(8.)).flex_wrap()
        .child(pill("基线", p.brand[6], p.brand[0]))
        .child(if baseline.is_empty() { label("未选择", 10., p.ink_soft) } else { raw_label(baseline.chars().take(28).collect::<String>(), 10., p.ink_soft) })
        .child(icon(IconName::ArrowRight, 10., p.ink_faint))
        .child(pill("目标", p.ok, p.ok_soft))
        .child(if target.is_empty() { label("未选择", 10., p.ink_soft) } else { raw_label(target.chars().take(28).collect::<String>(), 10., p.ink_soft) }));
    let mut list = div().flex().flex_col().gap(px(3.));
    for item in &items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = item.get("name").and_then(Value::as_str)
            .or_else(|| item.get("subjectName").and_then(Value::as_str))
            .unwrap_or("历史记录").to_string();
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("api").to_string();
        let status = item.get("status").and_then(Value::as_u64).unwrap_or(0);
        let at = item.get("at").and_then(Value::as_u64).unwrap_or(0);
        let time_ms = item.get("timeMs").and_then(Value::as_u64).unwrap_or(0);
        let is_baseline = baseline == id;
        let is_target = target == id;
        let base_id = id.clone();
        list = list.child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(5.)).rounded(px(6.))
            .border_1().border_color(if is_baseline || is_target { p.selection_border } else { p.border })
            .bg(if is_baseline { p.brand[0] } else if is_target { p.ok_soft } else { p.surface_muted })
            .child(raw_pill(kind, p.brand[6], p.brand[0]))
            .child(raw_label(name, 10.5, p.ink))
            .child(raw_label(format!("#{} · {} · {}ms", fmt_time(at), if status > 0 { format!("{status}") } else { "ERR".into() }, time_ms), 9.5, p.ink_faint))
            .child(div().ml_auto().flex().items_center().gap(px(4.))
                .child(small_select_action(cx, "设为基线", is_baseline, "history.compare.baseline", base_id))
                .child(small_select_action(cx, "设为目标", is_target, "history.compare.target", id))));
    }
    let base_for_compare = baseline;
    let target_for_compare = target;
    col = col.child(div().max_h(px(300.)).scroll_y().child(list))
        .child(row_actions(cx, div().child(primary_button(cx, "history-compare-run", "对比响应", move || {
            Intent::HistoryOp(json!({
                "op": "compare", "baselineId": base_for_compare.clone(), "targetId": target_for_compare.clone(),
            }))
        }))));
    col
}

fn small_select_action(cx: &Cx<'_>, text: &str, active: bool, key: &'static str, value: String) -> Div {
    let p = palette(cx.mode);
    clickable(cx,
        div().px(px(6.)).py(px(3.)).rounded(px(4.))
            .border_1().border_color(if active { p.selection_border } else { p.border })
            .bg(if active { p.selection_bg } else { p.surface })
            .child(label(text.to_string(), 9.5, if active { p.text_on_selection } else { p.ink_soft })),
        move || Intent::SetModalField(key.into(), value.clone()))
}

fn fmt_time(ms: u64) -> String {
    if ms == 0 { return "-".into(); }
    let total_seconds = ms / 1000;
    format!("{:02}:{:02}:{:02}", (total_seconds / 3600) % 24, (total_seconds / 60) % 60, total_seconds % 60)
}

fn mock_rule_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "mock.rule.id");
    let method = {
        let v = m(cx, "mock.rule.method");
        if v.is_empty() { "GET".to_string() } else { v }
    };
    let path = m(cx, "mock.rule.path");
    let status = m(cx, "mock.rule.status");
    let ct = m(cx, "mock.rule.contentType");
    let body = m(cx, "mock.rule.body");
    let delay = m(cx, "mock.rule.delayMs");
    let desc = m(cx, "mock.rule.description");
    let smart = m_bool(cx, "mock.rule.smart", false);
    let conditions_text = m(cx, "mock.rule.conditionsText");
    let headers_text = m(cx, "mock.rule.headersText");
    let status_num = status.trim().parse::<u64>().unwrap_or(200);
    let delay_num = delay.trim().parse::<u64>().unwrap_or(0);
    let mut methods = div().flex().items_center().gap(px(4.)).flex_wrap();
    for mth in crate::mock_tools::MOCK_SUPPORTED_METHODS {
        methods = methods.child(chip(cx, mth, method == mth, move || Intent::SetModalField("mock.rule.method".into(), mth.into())));
    }
    let preview_port = cx
        .snap
        .mock_status
        .as_ref()
        .and_then(|status| status.get("port"))
        .and_then(Value::as_u64)
        .or_else(|| m(cx, "mock.port").trim().parse::<u64>().ok());
    let preview = preview_port
        .filter(|port| *port > 0)
        .map(|port| crate::mock_tools::mock_url_for(Some(port), &json!({ "path": if path.is_empty() { "/" } else { path.as_str() } })));
    div().flex().flex_col().gap(px(6.)).max_h(px(420.)).scroll_y()
        .child(div().flex().items_center().gap(px(6.)).flex_wrap()
            .child(label("方法", 10.5, p.ink_soft)).child(methods)
            .child(div().ml_auto().child(chip(cx, "smart 动态响应", smart, {
                let next = (!smart).to_string();
                move || Intent::SetModalField("mock.rule.smart".into(), next.clone())
            }))))
        .child(field(cx, "modal:mock.rule.path", "匹配路径，如 /users/1"))
        .when(preview.is_some(), |col| col.child(raw_label(
            format!("Mock URL: {}", preview.unwrap_or_default()), 9.5, p.brand[6],
        )))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(100.)).child(field(cx, "modal:mock.rule.status", "状态码 100-599")))
            .child(div().flex_1().child(field(cx, "modal:mock.rule.contentType", "Content-Type")))
            .child(div().w(px(100.)).child(field(cx, "modal:mock.rule.delayMs", "延迟 ms"))))
        .child(field(cx, "modal:mock.rule.description", "规则描述"))
        .child(modal_field(cx, "mock.rule.body", "响应体", "响应内容（smart 模式支持 @token 模板动态响应）", Some(90.)))
        .child(modal_field(
            cx, "mock.rule.conditionsText",
            "匹配条件（每行 source.key op value；source=query/header/body/cookie，op=eq/ne/exists/contains）",
            "query.userId eq 42\nheader.X-Test contains demo", Some(52.),
        ))
        .child(modal_field(
            cx, "mock.rule.headersText", "响应头（每行 Key: Value，如 Set-Cookie: a=b）",
            "X-Trace: abc", Some(44.),
        ))
        .child(row_actions(cx, div().child(primary_button(cx, "mock-rule-submit", "保存规则", move || {
            Intent::MockOp(json!({
                "op": if id.is_empty() { "add-rule" } else { "update-rule" },
                "id": id.clone(), "method": method.clone(), "path": path.clone(), "status": status_num,
                "contentType": ct.clone(), "body": body.clone(), "delayMs": delay_num,
                "description": desc.clone(), "smart": smart,
                "conditionsText": conditions_text.clone(), "headersText": headers_text.clone(),
            }))
        }))))
}

// ---------------------------------------------------------------------------
// AI / projects / update / boundary dialogs
// ---------------------------------------------------------------------------

fn ai_generate_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let prompt = m(cx, "ai.prompt");
    let model = cx.snap.snapshot.get("settings").and_then(|s| s.get("aiModel")).and_then(Value::as_str).unwrap_or("未配置模型").to_string();
    let base = cx.snap.snapshot.get("settings").and_then(|s| s.get("aiBaseUrl")).and_then(Value::as_str).unwrap_or("未配置端点").to_string();
    let mut col = div().flex().flex_col().gap(px(6.))
        .child(raw_label(format!("模型: {model} · 端点: {base}"), 9.5, p.ink_faint))
        .child(modal_field(cx, "ai.prompt", "描述你想要的请求", "例如：POST JSON 到 /users，字段 name 与 email", Some(90.)))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "ai-generate-run", "生成请求", move || Intent::AiGenerate(json!({ "prompt": prompt.clone() }))))
            .child(button(cx, "ai-open-settings", "配置 AI", || Intent::OpenModal("settings".into()))));
    if let Some(result) = cx.snap.ai_result.clone() {
        if let Some(text) = result.get("text").and_then(Value::as_str) {
            let apply_text = text.to_string();
            col = col.child(label("生成结果", 10.5, p.ink_soft))
                .child(div().max_h(px(150.)).scroll_y().rounded(px(6.))
                    .border_1().border_color(p.border).bg(p.code_bg).p(px(8.))
                    .child(raw_mono(text.to_string(), 9.5, p.code_ink)))
                .child(div().flex().items_center().gap(px(6.))
                    .child(primary_button(cx, "ai-apply", "应用到当前请求", move || {
                        Intent::AiGenerate(json!({ "applyText": apply_text.clone() }))
                    }))
                    .child(label("应用前请确认方法、URL 与请求体", 9.5, p.ink_faint)));
        } else if let Some(error) = result.get("error").and_then(Value::as_str) {
            col = col.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.danger_soft)
                .child(raw_label(error.to_string(), 10.5, p.danger)));
        } else if result.get("loading").and_then(Value::as_bool).unwrap_or(false) {
            col = col.child(label("生成中…", 10.5, p.brand[6]));
        } else if result.get("applied").and_then(Value::as_bool).unwrap_or(false) {
            col = col.child(label("已应用到当前请求", 10.5, p.ok));
        }
    }
    col.child(row_actions(cx, div()))
}

fn project_switcher_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let projects = cx.snap.projects.clone();
    let active_id = cx.snap.project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut list = div().flex().flex_col().gap(px(4.));
    for project in &projects {
        let id = project.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = project.get("name").and_then(Value::as_str).unwrap_or("未命名项目").to_string();
        let active = id == active_id;
        let switch_id = id.clone();
        list = list.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.))
            .bg(if active { p.selection_bg } else { p.surface_muted })
            .child(icon(if active { IconName::CircleCheck } else { IconName::Circle }, 10., p.brand[5]))
            .child(div().flex_1().child(raw_label(name, 11., p.ink)))
            .child(raw_mono(id, 9., p.ink_faint))
            .when(!active, |el| el.child(button(cx, format!("proj-switch-{switch_id}"), "切换", move || {
                Intent::ProjectOp(json!({ "op": "switch", "id": switch_id.clone() }))
            }))));
    }
    let new_name = m(cx, "project.newName");
    let rename_name = m(cx, "project.renameName");
    let rename_id = active_id;
    div().flex().flex_col().gap(px(6.))
        .child(section_title(format!("项目 · {}", projects.len()), &p))
        .child(div().h(px(180.)).scroll_y().child(list))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().child(field(cx, "modal:project.newName", "新项目名称")))
            .child(button(cx, "proj-create", "创建项目", move || Intent::ProjectOp(json!({
                "op": "create", "name": new_name.clone(),
            })))))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().flex_1().child(field(cx, "modal:project.renameName", "重命名当前项目")))
            .child(button(cx, "proj-rename", "重命名", move || Intent::ProjectOp(json!({
                "op": "rename", "id": rename_id.clone(), "name": rename_name.clone(),
            })))))
        .child(label("切换项目会重新加载对应项目目录的工作区与历史库；未保存草稿会随旧项目标签清空。", 9.5, p.ink_faint))
        .child(row_actions(cx, div()))
}

fn update_checker_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let checking = m(cx, "updateChecking") == "1";
    let result = m(cx, "updateResult");
    let runtime = cx.snap.runtime.clone();
    let configured = runtime.get("updateManifestConfigured").and_then(Value::as_bool).unwrap_or(false);
    let mut col = div().flex().flex_col().gap(px(6.))
        .child(label(format!("当前版本 v{}", runtime.get("version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION"))), 11., p.ink));
    if checking {
        col = col.child(label("正在校验更新清单…", 10.5, p.brand[6]));
    } else if result.is_empty() {
        col = col.child(label(if configured { "点击「检查更新」校验签名清单".to_string() } else { "未配置更新清单 URL（Config.update_manifest_url）；本地构建不会连接任何外部更新服务。".to_string() }, 10.5, p.ink_faint));
    } else if let Ok(parsed) = serde_json::from_str::<Value>(&result) {
        if let Some(err) = parsed.get("error").and_then(Value::as_str) {
            col = col.child(div().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.danger_soft)
                .child(label(format!("检查失败: {err}"), 10.5, p.danger)));
        } else {
            col = col.child(raw_mono(serde_json::to_string_pretty(&parsed).unwrap_or_default(), 10., p.code_ink));
        }
    } else {
        col = col.child(raw_mono(result, 10., p.code_ink));
    }
    col.child(row_actions(cx, div().child(button(cx, "update-check-run", "检查更新", || {
        Intent::OpenModal("update-checker".into())
    }))))
}

fn error_log_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let log_text = m(cx, "errorLogText");
    let mut col = div().flex().flex_col().gap(px(6.));
    if !log_text.is_empty() {
        col = col.child(div().h(px(240.)).scroll_y().rounded(px(6.))
            .border_1().border_color(p.border).bg(p.code_bg).p(px(8.))
            .child(raw_mono(log_text.clone(), 9.5, p.code_ink)));
    }
    if cx.snap.logs.is_empty() && log_text.is_empty() {
        col = col.child(label("暂无日志", 10.5, p.ink_faint));
    }
    if !cx.snap.logs.is_empty() {
        let mut logs = div().flex().flex_col().gap(px(2.));
        for line in cx.snap.logs.iter().rev().take(30) {
            logs = logs.child(raw_label(line.as_str(), 10., p.ink_soft));
        }
        col = col.child(div().h(px(120.)).scroll_y().child(logs));
    }
    col.child(label("诊断日志写入本机数据目录；错误信息发送前脱敏，不记录密钥与私密变量值。", 9.5, p.ink_faint))
        .child(row_actions(cx, div()))
}

fn sync_op(op: &str) -> Intent {
    Intent::SyncOp(json!({ "op": op }))
}

fn mode_op(mode: &str) -> Intent {
    Intent::SyncOp(json!({ "op": "set-mode", "mode": mode }))
}

fn git_sync_op(op: &str, action: &str) -> Intent {
    Intent::SyncOp(json!({ "op": op, "action": action }))
}

fn sync_mode_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let snap = cx.snap;
    let is_git = snap.sync_mode == "git";
    let mut col = div().flex().flex_col().gap(px(6.))
        .child(label("本机存储模式：每个项目使用独立本地目录（WorkspaceStore + 加密历史库）。", 10.5, p.ink_soft))
        .child(div().flex().items_center().gap(px(6.))
            .child(label("同步通道", 10.5, p.ink_soft))
            .child(chip(cx, "本机", !is_git, || mode_op("local")))
            .child(chip(cx, "Git 目录", is_git, || mode_op("git")))
            .child(label("云端通道依赖远端服务与签名配置，此处不提供伪操作", 9.5, p.ink_faint)));
    if is_git {
        let dir_value = m(cx, "gitSyncDir");
        let auto_pull = snap.git_auto_pull;
        let commit_message = m(cx, "gitCommitMessage");
        col = col.child(div().flex().items_center().gap(px(6.))
            .child(div().w(px(300.)).child(field(cx, "modal:gitSyncDir", "Git 同步目录（reqora.*.yaml）")))
            .child(button(cx, "sync-pick-dir", "选择目录", || sync_op("pick-dir")))
            .child(button(cx, "sync-apply-dir", "应用目录", move || {
                Intent::SyncOp(json!({ "op": "set-dir", "dir": dir_value.clone() }))
            })));
        col = col.child(div().flex().items_center().gap(px(6.))
            .child(chip(cx, "拉取后自动合并", snap.git_auto_pull, || sync_op("set-auto-pull")))
            .child(button(cx, "sync-refresh-status", "刷新状态", || sync_op("refresh-status")))
            .child(button(cx, "sync-now", "同步", move || Intent::SyncOp(json!({
                "op": "sync", "pull": auto_pull, "commit": false, "push": false
            }))))
            .child(button(cx, "sync-pull", "拉取", || git_sync_op("run-action", "pull")))
            .child(button(cx, "sync-commit", "提交", move || {
                Intent::SyncOp(json!({ "op": "run-action", "action": "commit", "message": if commit_message.trim().is_empty() { None } else { Some(commit_message.clone()) } }))
            }))
            .child(button(cx, "sync-push", "推送", || git_sync_op("run-action", "push")))
            .child(button(cx, "sync-init", "初始化仓库", || git_sync_op("run-action", "init"))));
        col = col.child(div().w(px(360.)).child(field(cx, "modal:gitCommitMessage", "提交说明（可选）")));
        if let Some(status) = snap.git_status.as_ref() {
            let available = status.get("available").and_then(Value::as_bool).unwrap_or(false);
            let repo = status.get("repo").and_then(Value::as_bool).unwrap_or(false);
            let branch = status.get("branch").and_then(Value::as_str).unwrap_or_default();
            let dirty = status.get("dirty").and_then(Value::as_bool).unwrap_or(false);
            let changed = status.get("changedFiles").and_then(Value::as_array).cloned().unwrap_or_default();
            let summary = if !available {
                if let Some(error) = status.get("error").and_then(Value::as_str) {
                    format!("Git 不可用: {}", crate::redact::redact_free_text(error))
                } else {
                    "未检测到 git 可执行文件".into()
                }
            } else if !repo {
                "目录不是 Git 仓库，可点「初始化仓库」".into()
            } else {
                format!("分支 {branch} · {} · {} 个变更文件", if dirty { "有未提交改动" } else { "工作区干净" }, changed.len())
            };
            col = col.child(raw_label(summary, 10., p.ink_soft));
            if !changed.is_empty() {
                col = col.child(raw_mono(changed.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "), 9.5, p.ink_faint));
            }
        }
        if snap.git_last_sync_at > 0 {
            col = col.child(label(format!("最近成功同步时间: {}", snap.git_last_sync_at), 9.5, p.ink_faint));
        }
        if snap.git_busy {
            col = col.child(label("同步进行中…", 10., p.brand[6]));
        }
        if let Some(text) = snap.git_error.as_deref().map(crate::redact::redact_free_text) {
            col = col.child(raw_label(text, 10., p.danger));
        }
        if let Some(text) = snap.git_notice.as_deref().map(crate::redact::redact_free_text) {
            col = col.child(raw_label(text, 10., p.ok));
        }
        if !snap.git_conflicts.is_empty() {
            col = col.child(label(format!("Git 同步冲突 · {} 项", snap.git_conflicts.len()), 10.5, p.warn));
            let mut list = div().max_h(px(130.)).scroll_y().flex().flex_col().gap(px(3.));
            for conflict in &snap.git_conflicts {
                let domain = conflict.get("domain").and_then(Value::as_str).unwrap_or_default().to_string();
                let id = conflict.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let name = conflict.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
                let key = format!("{domain}:{id}");
                let choice = snap.git_resolutions.get(&key).cloned().unwrap_or_default();
                let (dom_local, id_local) = (domain.clone(), id.clone());
                let (dom_git, id_git) = (domain.clone(), id.clone());
                list = list.child(div().flex().items_center().gap(px(6.)).px(px(6.)).py(px(3.)).rounded(px(5.)).bg(p.surface_muted)
                    .child(raw_label(format!("{domain} · {name} ({id})"), 9.5, p.ink_soft))
                    .child(chip(cx, "用本地", choice == "local", move || {
                        Intent::SyncOp(json!({ "op": "resolve", "domain": dom_local, "id": id_local, "choice": "local" }))
                    }))
                    .child(chip(cx, "用 Git", choice == "git", move || {
                        Intent::SyncOp(json!({ "op": "resolve", "domain": dom_git, "id": id_git, "choice": "git" }))
                    })));
            }
            col = col.child(list)
                .child(div().flex().items_center().gap(px(6.))
                    .child(primary_button(cx, "sync-apply-resolutions", "应用裁决并同步", || sync_op("apply-resolutions")))
                    .child(button(cx, "sync-clear-conflicts", "清除冲突记录", || sync_op("clear-conflicts"))));
        }
        col = col.child(label("同步仅读写白名单 reqora.*.yaml 与 MANIFEST；凭据保持本地脱敏/还原，冲突未裁决时不写入快照或文件；无 CRDT 自动合并。", 9.5, p.ink_faint));
    }
    col.child(div().flex().items_center().gap(px(6.))
        .child(button(cx, "sync-convert-git", "导出到 Git 并切换", || sync_op("convert-git")))
        .child(button(cx, "sync-open-export", "导出工作区迁移", || Intent::OpenModal("import-export".into())))
        .child(button(cx, "sync-open-conflict", "外部写入冲突合并", || Intent::OpenModal("conflict-merge".into()))))
        .child(row_actions(cx, div()))
}

fn cloud_pull_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let project = cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("当前项目").to_string();
    div().flex().flex_col().gap(px(6.))
        .child(label(format!("当前项目：{project}"), 11., p.ink))
        .child(label("边界说明：未配置云端同步服务与远端签名公钥，reqora-lib 中没有云端快照拉取后端；为避免伪造，本对话框不提供拉取按钮。", 10.5, p.ink_soft))
        .child(label("可用的本机替代：使用「导入 / 导出」在设备间迁移脱敏后的工作区 JSON，或切换到对应本地项目目录。", 10., p.ink_faint))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "cloud-open-import", "打开导入 / 导出", || Intent::OpenModal("import-export".into())))
            .child(button(cx, "cloud-open-projects", "切换本地项目", || Intent::OpenModal("project-switcher".into()))))
        .child(row_actions(cx, div()))
}

fn org_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let projects = cx.snap.projects.len();
    let project = cx.snap.project.get("name").and_then(Value::as_str).unwrap_or("默认项目").to_string();
    div().flex().flex_col().gap(px(6.))
        .child(label(format!("本机组织范围：{project} · 共 {projects} 个本地项目"), 11., p.ink))
        .child(label("边界说明：成员、角色、权限与审计由服务端 Org 服务管理；当前无 Org 后端，此处只展示真实的本机项目列表。", 10.5, p.ink_soft))
        .child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "org-projects", "项目列表", || Intent::OpenModal("project-switcher".into())))
            .child(button(cx, "org-cloud", "云端拉取说明", || Intent::OpenModal("cloud-pull".into()))))
        .child(row_actions(cx, div()))
}

fn conflict_merge_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let detail = cx.snap.conflict.clone();
    let has_conflict = detail.is_some();
    let mut col = div().flex().flex_col().gap(px(6.))
        .child(if let Some(detail) = detail { raw_label(detail, 11., p.ink_soft) } else { label("检测到工作区被外部修改，请选择保留本地或采用外部版本。", 11., p.ink_soft) });
    if has_conflict {
        col = col.child(div().flex().items_center().gap(px(6.))
            .child(button(cx, "conflict-learned-remote", "刷新（保留外部改动）", || Intent::ResolveConflict("remote".into())))
            .child(button(cx, "conflict-learned-local", "备份并覆盖", || Intent::ResolveConflict("local".into()))));
    }
    col.child(row_actions(cx, div()))
}

fn bulk_edit_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let selected = cx.snap.selected_requests.clone();
    let method = m(cx, "bulk.method");
    let mut chips = div().flex().items_center().gap(px(4.));
    for mth in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        chips = chips.child(chip(cx, mth, method == mth, move || Intent::SetModalField("bulk.method".into(), mth.into())));
    }
    div().flex().flex_col().gap(px(6.))
        .child(label(format!("已选中 {} 个接口", selected.len()), 11., p.ink))
        .child(if selected.is_empty() {
            div().child(label("请先在侧边栏勾选要批量编辑的接口。", 10.5, p.ink_faint))
        } else {
            raw_mono(selected.join(", "), 9.5, p.ink_faint)
        })
        .child(div().flex().items_center().gap(px(6.)).child(label("统一方法", 10.5, p.ink_soft)).child(chips))
        .child(label("应用后将批量修改选中接口的 HTTP 方法；变更会随快照持久化。", 9.5, p.ink_faint))
        .child(row_actions(cx, div().child(primary_button(cx, "bulk-edit-apply", "应用到选中接口", move || {
            Intent::BulkEdit(json!({ "ids": selected.clone(), "method": m_method_or_empty(&method) }))
        }))))
}

fn m_method_or_empty(method: &str) -> String {
    method.to_string()
}

fn code_template_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let result = m(cx, "templateResult");
    let templates: [(&str, &str, &str); 8] = [
        ("auth-bearer", "Bearer 鉴权", "写入 auth.type=bearer 与 {{token}}"),
        ("json", "JSON 请求体", "写入 application/json 示例体"),
        ("form", "表单请求体", "写入 formUrlEncoded 示例行"),
        ("pre-script", "前置脚本片段", "在 preScript 追加注释片段"),
        ("assertion", "状态码断言", "新增 status == 200 断言"),
        ("soap", "SOAP 信封", "切换 protocol=soap 并写入信封"),
        ("graphql", "GraphQL 查询", "写入 query 与 variables"),
        ("health", "健康检查", "GET {{baseUrl}}/health"),
    ];
    let mut grid = div().flex().flex_col().gap(px(4.));
    for (key, title, hint) in templates {
        let supported = true;
        let cell = div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).rounded(px(6.)).bg(p.surface_muted)
            .child(label(title, 11., if supported { p.ink } else { p.ink_faint }))
            .child(label(hint, 9.5, p.ink_faint));
        grid = grid.child(if supported {
            clickable(cx, cell, move || Intent::ApplyTemplate(key.into()))
        } else {
            cell.opacity(0.6)
        });
    }
    div().flex().flex_col().gap(px(6.))
        .child(grid)
        .child(label(if result.is_empty() { "模板会写入当前请求草稿，可在编辑器继续调整后保存。".to_string() } else { format!("最近应用: {result}") }, 10.5, p.ink_soft))
        .child(row_actions(cx, div()))
}

fn confirm_close_tab_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    let id = m(cx, "confirmTab");
    let name = cx.snap.tabs.iter().find(|tab| tab.id == id).map(|tab| tab.name.clone()).unwrap_or_else(|| "当前标签页".into());
    let save_id = id.clone();
    let drop_id = id;
    div().flex().flex_col().gap(px(8.))
        .child(label(format!("「{name}」有未保存修改，关闭前如何处理？"), 11., p.ink))
        .child(div().flex().items_center().gap(px(6.))
            .child(div().ml_auto())
            .child(cancel_button(cx, "close-tab-cancel"))
            .child(button(cx, "close-tab-discard", "丢弃并关闭", move || Intent::CloseTabForce(drop_id.clone())))
            .child(primary_button(cx, "close-tab-save", "保存并关闭", move || Intent::SaveAndCloseTab(save_id.clone()))))
}

fn confirm_reset_workspace_body(cx: &Cx<'_>) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(8.))
        .child(label(cx.t("shell.resetConfirmMsg"), 11., p.ink))
        .child(row_actions(cx, div().child(danger_button(
            cx,
            "danger-confirm-reset",
            cx.t("shell.confirmReset"),
            || Intent::SettingsOp(json!({ "op": "reset-workspace" })),
        ))))
}

fn confirm_danger_body(cx: &Cx<'_>, kind: &str) -> Div {
    let p = palette(cx.mode);
    let (title, confirm_text) = match kind {
        "clear-cookies" => ("清空 Cookie 罐中的全部会话 Cookie？", "清空 Cookie"),
        "purge-trash" => ("永久清空回收站？此操作不可恢复。", "永久清空"),
        _ => ("清空本机加密运行历史库中的全部记录？此操作不可恢复。", "清空历史"),
    };
    let kind_owned = kind.to_string();
    div().flex().flex_col().gap(px(8.))
        .child(label(title, 11., p.ink))
        .child(row_actions(cx, div().child(danger_button(cx, "danger-confirm-ok", confirm_text, move || {
            match kind_owned.as_str() {
                "clear-cookies" => Intent::ProtocolOp(json!({ "op": "cookie-clear" })),
                "purge-trash" => Intent::TrashOp(json!({ "op": "purge-all" })),
                _ => Intent::ClearHistory,
            }
        }))))
}

// ---------------------------------------------------------------------------
// Generic confirm fallback
// ---------------------------------------------------------------------------

fn generic_confirm_body(cx: &Cx<'_>, title: &str, hint: &str) -> Div {
    let p = palette(cx.mode);
    div().flex().flex_col().gap(px(8.))
        .child(label(title.to_string(), 11., p.ink))
        .child(label(hint.to_string(), 10., p.ink_faint))
        .child(row_actions(cx, div().child(button(cx, "confirm-generic-ok", "确定", || Intent::ConfirmModal))))
}

// ---------------------------------------------------------------------------
// Overlay & dispatch
// ---------------------------------------------------------------------------

pub fn modal_overlay(cx: &Cx<'_>) -> gpui_kit::AnyElement {
    modal_overlay_inner(cx, None)
}

pub fn modal_overlay_with_focus(
    cx: &Cx<'_>,
    focus_handle: &gpui_kit::FocusHandle,
) -> gpui_kit::AnyElement {
    modal_overlay_inner(cx, Some(focus_handle))
}

fn modal_overlay_inner(
    cx: &Cx<'_>,
    focus_handle: Option<&gpui_kit::FocusHandle>,
) -> gpui_kit::AnyElement {
    let key = cx.snap.modal.clone();
    if key.is_empty() {
        return div().into_any_element();
    }
    if key == "settings" {
        return settings::settings_center(cx);
    }
    let p = palette(cx.mode);
    let trash_title = cx.t("modals.trash.title");
    let trash_hint = cx.t("modals.trash.description");
    let mut dyn_title: Option<String> = None;
    let mut dyn_hint: Option<String> = None;
    let (title, hint, width, body): (&str, &str, f32, Div) = match key.as_str() {
        "search" => ("全局搜索", "搜索集合、接口、用例、场景与文档", 620., search_body(cx)),
        "environment" => ("", "", 900., super::env_manager::body(cx)),
        "settings" => ("设置中心", "请求、上限、AI、脚本、数据库、项目、运行时、协作、组织、管理与危险操作", 820., settings::settings_body(cx)),
        "import-export" => ("", "", 880., super::import_export::body(cx)),
        "curl-current" => ("从 cURL 导入当前请求", "解析 cURL 命令并写入当前编辑器（不执行任何 shell）", 640., {
            let text = m(cx, "curl.text");
            div().flex().flex_col().gap(px(6.))
                .child(modal_field(cx, "curl.text", "cURL 命令", "curl -X POST https://api.example.com/users -H 'Content-Type: application/json' -d '{}'", Some(130.)))
                .child(row_actions(cx, div().child(primary_button(cx, "curl-import-submit", "导入到当前编辑器", move || {
                    Intent::ImportText("curl-current".into(), text.clone())
                }))))
        }),
        "bulk-query" => ("批量粘贴查询参数", "支持 a=1&b=2、完整 URL 或每行一组，自动 URL 解码后追加到 Params", 620., {
            let text = m(cx, "bulk.text");
            div().flex().flex_col().gap(px(6.))
                .child(modal_field(cx, "bulk.text", "查询串", "a=1&b=hello+world&c=%E4%B8%AD", Some(120.)))
                .child(row_actions(cx, div().child(primary_button(cx, "bulk-query-submit", "解析并追加", move || {
                    Intent::BulkQueryPaste(text.clone())
                }))))
        }),
        "about" => ("关于 Reqora", "本地优先、多协议 API 工作台（GPUI 原生桌面端）", 540., about_body(cx)),
        "trash" => (&trash_title, &trash_hint, 620., trash_body(cx)),
        "mcp" => ("MCP 服务", "通过 reqora-lib MCP 客户端连接 stdio / HTTP 服务并调用工具", 700., {
            div().flex().flex_col().gap(px(6.)).child(protocols::mcp_panel(cx)).child(result_box(cx))
        }),
        "grpc" => ("gRPC 调试", "反射列出服务方法或发起调用（由 reqora-lib gRPC 会话执行）", 700., {
            div().flex().flex_col().gap(px(6.)).child(protocols::grpc_panel(cx)).child(result_box(cx))
        }),
        "error-log" => ("错误日志", "本地诊断日志（外发前脱敏）", 680., error_log_body(cx)),
        "bulk-edit" => ("批量编辑", "批量修改选中接口的方法", 540., bulk_edit_body(cx)),
        "conflict-merge" => ("冲突合并", "工作区被外部修改时的冲突处理", 560., conflict_merge_body(cx)),
        "code-template" => ("代码模板", "插入常用鉴权、请求体、脚本与断言片段到当前请求", 620., code_template_body(cx)),
        "docs-page" => ("文档总览", "打开文档页或由当前工作区生成只读静态站点", 620., docs_page_body(cx)),
        "docs-site" => ("文档站点分享", "本地生成的只读 HTML 文档站点（exports/docs-site.html）", 700., docs_site_body(cx)),
        "cloud-pull" => ("云端拉取", "当前无云端同步后端，仅展示本机可用替代", 560., cloud_pull_body(cx)),
        "org" => ("组织设置", "本机项目范围与 Org 服务边界", 560., org_body(cx)),
        "sync-mode" => ("同步模式", "本机存储路径、项目隔离与同步边界", 620., sync_mode_body(cx)),
        "update-checker" => ("更新检查", "校验更新清单与签名（未配置时不会连接外部服务）", 620., update_checker_body(cx)),
        "confirm" => ("确认操作", "请确认是否继续", 520., generic_confirm_body(cx, "确认执行该操作？", "此操作不可撤销。")),
        "confirm-close-tab" => ("未保存修改", "关闭标签页前保存或丢弃草稿", 520., confirm_close_tab_body(cx)),
        "confirm-danger-reset" => ("危险操作", "重置工作区", 520., confirm_reset_workspace_body(cx)),
        "confirm-danger-clear-history" => ("危险操作", "清空运行历史", 520., confirm_danger_body(cx, "clear-history")),
        "confirm-danger-clear-cookies" => ("危险操作", "清空 Cookie 罐", 520., confirm_danger_body(cx, "clear-cookies")),
        "confirm-danger-purge-trash" => ("危险操作", "永久清空回收站", 520., confirm_danger_body(cx, "purge-trash")),
        "collection-create" => ("新建集合", "集合用于组织接口与集合级鉴权", 520., collection_create_body(cx)),
        "collection-rename" => ("重命名集合", "修改集合显示名称", 520., collection_rename_body(cx)),
        "custom-method" => ("自定义 HTTP 方法", "支持 PROPFIND / MKCOL / REPORT 等合法方法扩展 token", 520., custom_method_body(cx)),
        "collection-folder-create" => ("新建子文件夹", "在集合内按路径创建文件夹", 520., collection_folder_body(cx)),
        "folder-rename" => ("重命名文件夹", "只修改末级文件夹名称", 520., folder_rename_body(cx)),
        "confirm-delete-folder" => ("删除文件夹", "其中接口上移到上一级文件夹", 520., confirm_delete_folder_body(cx)),
        "request-rename" => ("重命名接口", "修改接口显示名称", 520., request_actions_body(cx)),

        "confirm-delete-collection" => ("删除集合", "集合及接口移入回收站", 520., confirm_delete_collection_body(cx)),
        "collection-actions" => ("集合操作", "右键集合的快捷操作", 560., collection_actions_body(cx)),
        "collection-auth" => ("集合鉴权", "集合下的请求可选择继承此鉴权配置", 620., collection_auth_body(cx)),
        "folder-config" => ("文件夹配置", "文件夹级鉴权与前 / 后置脚本，子文件夹与请求可继承", 640., folder_config_body(cx)),
        "request-create" => ("新建接口", "在集合下创建新请求并打开标签页", 520., request_create_body(cx)),
        "request-actions" => ("接口操作", "右键接口的快捷操作", 620., request_actions_body(cx)),
        "case-create" => ("新建用例", "由接口/草稿创建可重复执行的用例", 560., case_create_body(cx)),
        "case-edit" => ("编辑用例", "修改用例名称、分组与期望状态", 560., case_edit_body(cx)),
        "confirm-delete-case" => ("删除用例", "移入回收站", 520., confirm_delete_case_body(cx)),
        "scenario-create" => ("新建场景", "编排跨接口步骤、变量提取与断言", 560., scenario_create_body(cx)),
        "scenario-edit" => ("编辑场景", "修改场景名称与描述", 560., scenario_edit_body(cx)),
        "step-edit" => ("编辑步骤", "当前接口 / 用例 / 等待 / 数据库步骤 · 循环 / 条件 / 提取 / 断言", 660., step_edit_body(cx)),
        "extract-add" => ("添加变量提取", "从步骤响应提取变量供后续步骤使用", 560., extract_add_body(cx)),
        "dataset-edit" => ("场景数据集", "CSV 每行一轮执行，注入场景变量", 620., dataset_edit_body(cx)),
        "suite-create" => ("新建套件", "组合用例与场景批量运行并输出报告", 560., suite_create_body(cx)),
        "suite-edit" => ("编辑套件", "修改套件名称与描述", 560., suite_edit_body(cx)),
        "confirm-delete-suite" => ("删除套件", "移入回收站？不会删除被引用用例", 520., confirm_delete_suite_body(cx)),
        "model-generate" => ("由示例生成模型", "粘贴 JSON 示例，自动推断 JSON Schema", 620., model_generate_body(cx)),
        "confirm-delete-model" => ("删除模型", "不可恢复", 520., confirm_delete_model_body(cx)),
        "doc-create" => ("新建文档", "创建 Markdown 文档页", 620., doc_create_body(cx)),
        "confirm-delete-doc" => ("删除文档", "删除后站点不再包含此页", 520., confirm_delete_doc_body(cx)),
        "revision-diff" => ("修订比较", "旧修订与当前草稿的差异", 660., revision_diff_body(cx)),
        "history-compare" => ("历史响应对比", "选择基线与目标记录，对比状态、耗时、大小、响应头、响应体与 JSON 字段（仅本机解密）", 700., history_compare_body(cx)),
        "mock-rule" => ("Mock 规则", "规则按顺序匹配方法 + 路径，命中返回响应", 640., mock_rule_body(cx)),
        "ai-generate" => ("AI 生成请求", "由自然语言生成请求草稿，应用前可确认", 640., ai_generate_body(cx)),
        "project-switcher" => ("项目切换", "本机项目目录隔离，切换会重新加载工作区", 600., project_switcher_body(cx)),
        "bulk-edit-rows" => {
            let target = cx.snap.modal_fields.get("bulk.target").map(String::as_str).unwrap_or("query");
            let description_key = match target {
                "headers" => "request.editor.bulk.headers",
                "formUrlEncoded" => "request.editor.bulk.formUrlEncoded",
                "formData" => "request.editor.bulk.formData",
                _ => "request.editor.bulk.query",
            };
            dyn_title = Some(cx.t("request.bulk.title"));
            dyn_hint = Some(cx.t(description_key));
            ("", "", 900., super::editor_subtabs::bulk_edit_body(cx))
        }
        "script-save" => {
            dyn_title = Some(cx.t("testing.script.prompt.title"));
            dyn_hint = Some(String::new());
            ("", "", 440., super::editor_subtabs::script_save_body(cx))
        }
        other => ("操作", "请确认", 520., generic_confirm_body(cx, other, "该对话框当前没有可用操作。")),
    };
    let (title, hint) = match (dyn_title.as_deref(), dyn_hint.as_deref()) {
        (Some(dynamic), dynamic_hint) => (dynamic, dynamic_hint.unwrap_or(hint)),
        (None, _) => (title, hint),
    };
    let title = if title.is_empty() && key == "environment" {
        cx.t("modals.env.title")
    } else if title.is_empty() && key == "import-export" {
        cx.t("modals.importExport.title")
    } else {
        title.to_string()
    };
    let hint = if hint.is_empty() && key == "environment" {
        cx.t("modals.env.description")
    } else if hint.is_empty() && key == "import-export" {
        cx.t("modals.importExport.description")
    } else {
        hint.to_string()
    };
    let footer = match key.as_str() {
        "environment" => Some(super::env_manager::footer(cx)),
        "import-export" => super::import_export::footer(cx),
        _ => None,
    };
    let close_tip: gpui_kit::SharedString = crate::i18n::localize_text("关闭").into();
    let width = super::widgets::clamp_modal_width(cx, width);
    let max_h = super::widgets::clamp_modal_height(cx, 620.);
    let close = super::widgets::icon_button(
        cx, "modal-close", gpui_kit::assets::IconName::X, 28., 16., false, Some(close_tip),
        || Intent::CloseModal,
    );
    let backdrop_dispatch = cx.dispatch.clone();
    let backdrop = div().absolute().inset_0().bg(gpui_kit::rgb(0x000000)).opacity(0.45)
        .on_mouse_down(MouseButton::Left, move |_, _, _| {
            if let Some(dispatch) = &backdrop_dispatch { dispatch(Intent::CloseModal); }
        });
    let dialog = div().occlude()
        .shadow(super::widgets::modal_shadow_styles(cx.mode))
        .w(px(width)).max_h(px(max_h)).rounded(px(12.))
        .border_1().border_color(p.border).bg(p.surface)
        .p(px(20.)).flex().flex_col().gap(px(10.))
        .child(div().flex().items_center().gap(px(8.))
            .child(super::widgets::text(title.clone(), 14., p.ink, gpui_kit::FontWeight::SEMIBOLD))
            .child(div().ml_auto().child(close)))
        .child(label(hint, 10.5, p.ink_faint))
        .child(div().h(px(1.)).bg(p.border))
        .child(div().flex_1().min_h(px(0.)).min_w(px(0.)).scroll_y().child(body))
        .when_some(footer, |el, footer| el
            .child(div().h(px(1.)).bg(p.border))
            .child(footer));
    let dialog = if let Some(focus_handle) = focus_handle {
        dialog
            .id("reqora-modal-dialog")
            .tab_stop(false)
            .role(Role::Dialog)
            .aria_label(title)
            .focus_trap("reqora-modal-focus-trap", focus_handle)
            .into_any_element()
    } else {
        super::widgets::with_accessibility(
        // Block mouse hit-testing from falling through the dialog to
        // the backdrops behind it: otherwise every click on content
        // inside the dialog also triggers the backdrop's CloseModal.
        dialog,
        "reqora-modal-dialog",
        gpui_kit::Role::Dialog,
        title,
        )
    };
    super::widgets::entrance_animation(
        div().absolute().inset_0().flex().items_center().justify_center()
            .child(backdrop)
            .child(dialog),
        "reqora-modal",
    )
}

/// Startup loading mask: covers the workbench until the local workspace load
/// resolves, and offers retry / error-log / dismiss on failure.
pub fn load_overlay_visible(snap: &crate::workspace::WorkspaceSnapshot) -> bool {
    snap.loading || snap.load_error.is_some()
}

pub fn load_overlay(cx: &Cx<'_>) -> gpui_kit::AnyElement {
    if !load_overlay_visible(cx.snap) {
        return div().into_any_element();
    }
    let p = palette(cx.mode);
    let body = if cx.snap.loading {
        div().flex().items_center().gap(px(10.))
            .child(super::widgets::brand_mark(34.))
            .child(super::widgets::send_pulse(&p))
            .child(div().flex().flex_col().gap(px(2.))
                .child(label("正在加载本机工作区…", 13., p.ink))
                .child(label("读取工作区快照、环境与历史索引", 10., p.ink_faint)))
    } else {
        let error = cx.snap.load_error.clone().unwrap_or_default();
        let fg = if cx.mode == crate::theme::ThemeMode::Dark { gpui_kit::rgb(0x0f141f) } else { gpui_kit::rgb(0xffffff) };
        div().flex().flex_col().gap(px(10.))
            .child(div().flex().items_center().gap(px(8.))
                .child(super::widgets::icon(IconName::TriangleAlert, 18., p.warn))
                .child(label("加载工作区失败", 13., p.ink)))
            .child(div().max_w(px(420.)).child(raw_label(error, 10.5, p.warn)))
            .child(div().flex().items_center().gap(px(6.))
                .child(super::widgets::clickable_many(cx,
                    div().px(px(10.)).py(px(4.)).rounded(px(6.)).bg(p.brand[5])
                        .border_1().border_color(p.brand[6])
                        .child(label("重试加载", 10.5, fg)),
                    || vec![Intent::RetryLoadWorkspace, Intent::LoadWorkspace]))
                .child(button(cx, "load-dismiss", "忽略", || Intent::DismissLoadError))
                .child(button(cx, "load-error-log", "错误日志", || Intent::OpenModal("error-log".into()))))
    };
    super::widgets::entrance_animation(
        // The loading mask covers the whole window; block mouse hit-testing
        // from reaching the workbench behind it.
        div().occlude().absolute().inset_0().flex().items_center().justify_center()
            .child(div().absolute().inset_0().bg(gpui_kit::rgb(0x0b1220)).opacity(0.55))
            .child(super::widgets::modal_shadow(
                div().p(px(18.)).rounded(px(12.)).border_1().border_color(p.border).bg(p.surface)
                    .child(body),
                cx.mode,
            )),
        "reqora-loading",
    )
}


