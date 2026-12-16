use crate::{Error, Result, app::Session, ffi};
use serde_json::Value;
use std::{
    collections::HashSet,
    ffi::{CString, c_char},
    mem::size_of,
    path::PathBuf,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuKind {
    #[default]
    Command,
    Submenu,
    Separator,
    Checkbox,
    Radio,
}

impl MenuKind {
    fn value(self) -> u32 {
        match self {
            Self::Command => 0,
            Self::Submenu => 1,
            Self::Separator => 2,
            Self::Checkbox => 3,
            Self::Radio => 4,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MenuIcon {
    pub path: Option<PathBuf>,
    pub data: Vec<u8>,
    pub codepoint: u32,
}

impl MenuIcon {
    pub fn path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::default()
        }
    }

    pub fn codepoint(codepoint: u32) -> Self {
        Self {
            codepoint,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MenuItem {
    pub id: Option<String>,
    pub parent_id: Option<String>,
    pub label: String,
    pub accelerator: Option<String>,
    pub kind: MenuKind,
    pub disabled: bool,
    pub checked: bool,
    pub danger: bool,
    pub icon: Option<MenuIcon>,
}

#[derive(Clone, Debug, Default)]
pub struct ContextMenuItem {
    pub id: Option<String>,
    pub parent_id: Option<String>,
    pub label: String,
    pub accelerator: Option<String>,
    pub role: Option<String>,
    pub kind: MenuKind,
    pub disabled: bool,
    pub checked: bool,
    pub danger: bool,
    pub icon: Option<MenuIcon>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MenuPosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Default)]
struct Buffers {
    strings: Vec<CString>,
    data: Vec<Vec<u8>>,
}

impl Buffers {
    fn text(&mut self, text: Option<&str>) -> Result<*const c_char> {
        match text {
            Some(text) => {
                self.strings.push(CString::new(text)?);
                Ok(self
                    .strings
                    .last()
                    .map_or(std::ptr::null(), |text| text.as_ptr()))
            }
            None => Ok(std::ptr::null()),
        }
    }

    fn icon(&mut self, icon: Option<&MenuIcon>) -> Result<ffi::MenuIconDesc> {
        let Some(icon) = icon else {
            return Ok(ffi::MenuIconDesc::default());
        };
        let data = icon.data.clone();
        let pointer = if data.is_empty() {
            std::ptr::null()
        } else {
            data.as_ptr()
        };
        if !data.is_empty() {
            self.data.push(data);
        }
        let path = match &icon.path {
            Some(path) => self
                .text(Some(path.to_str().ok_or_else(|| {
                    Error::message("Menu icon paths must be valid UTF-8")
                })?))?,
            None => std::ptr::null(),
        };
        Ok(ffi::MenuIconDesc {
            icon_path: path,
            icon_data: pointer,
            icon_data_size: icon.data.len(),
            icon_codepoint: icon.codepoint,
        })
    }
}

fn flags(disabled: bool, checked: bool, danger: bool) -> u32 {
    u32::from(disabled) | (u32::from(checked) << 1) | (u32::from(danger) << 2)
}

fn owned_menu(items: &[MenuItem]) -> Result<(Vec<ffi::MenuItemDesc>, Buffers)> {
    let mut buffers = Buffers::default();
    let mut rows = Vec::with_capacity(items.len());
    let mut explicit_ids = None;
    let mut separator_index = 0;
    for item in items {
        let id = item.id.as_deref();
        let generated;
        let id = if item.kind == MenuKind::Separator && id.is_none_or(|id| id.trim().is_empty()) {
            // The native flat menu format requires an ID even for a non-clickable separator.
            let taken = explicit_ids.get_or_insert_with(|| {
                items
                    .iter()
                    .filter_map(|item| item.id.as_deref())
                    .collect::<HashSet<_>>()
            });
            generated = loop {
                let candidate = format!("__jade_separator_{separator_index}");
                separator_index += 1;
                if !taken.contains(candidate.as_str()) {
                    break candidate;
                }
            };
            Some(generated.as_str())
        } else {
            id
        };
        let id = buffers.text(id)?;
        let parent_id = buffers.text(item.parent_id.as_deref())?;
        let label = buffers.text(Some(&item.label))?;
        let accelerator = buffers.text(item.accelerator.as_deref())?;
        let icon = buffers.icon(item.icon.as_ref())?;
        rows.push(ffi::MenuItemDesc {
            id,
            parent_id,
            label,
            accelerator,
            kind: item.kind.value(),
            flags: flags(item.disabled, item.checked, item.danger),
            icon,
        });
    }
    Ok((rows, buffers))
}

fn owned_context_menu(
    items: &[ContextMenuItem],
) -> Result<(Vec<ffi::ContextMenuItemDesc>, Buffers)> {
    let mut buffers = Buffers::default();
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let id = buffers.text(item.id.as_deref())?;
        let parent_id = buffers.text(item.parent_id.as_deref())?;
        let label = buffers.text(Some(&item.label))?;
        let accelerator = buffers.text(item.accelerator.as_deref())?;
        let role = buffers.text(item.role.as_deref())?;
        let icon = buffers.icon(item.icon.as_ref())?;
        rows.push(ffi::ContextMenuItemDesc {
            struct_size: size_of::<ffi::ContextMenuItemDesc>() as u32,
            id,
            parent_id,
            label,
            accelerator,
            role,
            kind: item.kind.value(),
            flags: flags(item.disabled, item.checked, item.danger),
            icon,
        });
    }
    Ok((rows, buffers))
}

pub(crate) fn popup(
    session: &Arc<Session>,
    window_id: u32,
    items: &[MenuItem],
    position: Option<MenuPosition>,
) -> Result<()> {
    if items.is_empty() {
        return Err(Error::message("A popup menu needs at least one item"));
    }
    let native = session.usable()?;
    let (rows, _buffers) = owned_menu(items)?;
    let position = position.map(|position| ffi::MenuPosition {
        x: position.x,
        y: position.y,
    });
    native.accepted(
        unsafe {
            (native.jade_menu_popup)(
                window_id,
                rows.as_ptr(),
                rows.len() as u32,
                position.as_ref().map_or(std::ptr::null(), |value| value),
            )
        },
        "jade_menu_popup",
    )
}

pub(crate) fn set_window(session: &Arc<Session>, window_id: u32, items: &[MenuItem]) -> Result<()> {
    let native = session.usable()?;
    let (rows, _buffers) = owned_menu(items)?;
    native.accepted(
        unsafe { (native.jade_window_set_menu)(window_id, rows.as_ptr(), rows.len() as u32) },
        "jade_window_set_menu",
    )
}

pub(crate) fn set_context(
    session: &Arc<Session>,
    webview_id: u32,
    items: &[ContextMenuItem],
) -> Result<()> {
    let native = session.usable()?;
    let (rows, _buffers) = owned_context_menu(items)?;
    native.accepted(
        unsafe {
            (native.jade_webview_set_context_menu)(webview_id, rows.as_ptr(), rows.len() as u32)
        },
        "jade_webview_set_context_menu",
    )
}

pub(crate) fn clear_context(session: &Arc<Session>, webview_id: u32) -> Result<()> {
    let native = session.usable()?;
    native.accepted(
        unsafe { (native.jade_webview_clear_context_menu)(webview_id) },
        "jade_webview_clear_context_menu",
    )
}

/// Static menu helpers matching the Python SDK's `Menu` object.
pub struct Menu;

impl Menu {
    pub fn popup(template: &Value, window_id: u32) -> Result<bool> {
        Self::popup_items(&items(template)?, window_id)
    }

    pub fn popup_at(template: &Value, window_id: u32, x: i32, y: i32) -> Result<bool> {
        Self::popup_items_at(&items(template)?, window_id, x, y)
    }

    pub fn set_window_menu(window_id: u32, template: &Value) -> Result<bool> {
        Self::set_window_menu_items(window_id, &items(template)?)
    }

    pub fn set_context_menu(webview_id: u32, template: &Value) -> Result<bool> {
        Self::set_context_menu_items(webview_id, &context_items(template)?)
    }

    pub fn clear_context_menu(webview_id: u32) -> Result<bool> {
        clear_context(&crate::app::global_session()?, webview_id)?;
        Ok(true)
    }

    pub fn popup_items(items: &[MenuItem], window_id: u32) -> Result<bool> {
        popup(&crate::app::global_session()?, window_id, items, None)?;
        Ok(true)
    }

    pub fn popup_items_at(items: &[MenuItem], window_id: u32, x: i32, y: i32) -> Result<bool> {
        popup(
            &crate::app::global_session()?,
            window_id,
            items,
            Some(MenuPosition { x, y }),
        )?;
        Ok(true)
    }

    pub fn set_window_menu_items(window_id: u32, items: &[MenuItem]) -> Result<bool> {
        set_window(&crate::app::global_session()?, window_id, items)?;
        Ok(true)
    }

    pub fn set_context_menu_items(webview_id: u32, items: &[ContextMenuItem]) -> Result<bool> {
        set_context(&crate::app::global_session()?, webview_id, items)?;
        Ok(true)
    }
}

pub(crate) fn items(template: &Value) -> Result<Vec<MenuItem>> {
    let values = template
        .as_array()
        .ok_or_else(|| Error::message("A menu template must be an array"))?;
    let mut rows = Vec::new();
    let mut generated = 0usize;
    for value in values {
        flatten_menu_item(value, None, &mut rows, &mut generated)?;
    }
    Ok(rows)
}

fn flatten_menu_item(
    value: &Value,
    parent: Option<&str>,
    rows: &mut Vec<MenuItem>,
    generated: &mut usize,
) -> Result<()> {
    let Some(object) = value.as_object() else {
        return Err(Error::message("A menu item must be an object"));
    };
    let kind_name = object
        .get("type")
        .or_else(|| object.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("normal");
    let children = object.get("children").and_then(Value::as_array);
    let kind = menu_kind(kind_name, children.is_some());
    if kind == MenuKind::Separator {
        rows.push(MenuItem {
            parent_id: parent.map(str::to_owned),
            kind,
            ..MenuItem::default()
        });
        return Ok(());
    }
    let id = object
        .get("id")
        .or_else(|| object.get("item_id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let id = match id {
        Some(id) => Some(id),
        None if children.is_some() => {
            *generated += 1;
            Some(format!("__menu_{generated}"))
        }
        None => None,
    };
    let parent_id = object
        .get("parent_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| parent.map(str::to_owned));
    let label = object
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let icon = menu_icon(object);
    rows.push(MenuItem {
        id: id.clone(),
        parent_id,
        label,
        accelerator: object
            .get("accelerator")
            .and_then(Value::as_str)
            .map(str::to_owned),
        kind,
        disabled: object
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        checked: object
            .get("checked")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        danger: object
            .get("danger")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        icon,
    });
    if let Some(children) = children {
        for child in children {
            flatten_menu_item(child, id.as_deref(), rows, generated)?;
        }
    }
    Ok(())
}

pub(crate) fn context_items(template: &Value) -> Result<Vec<ContextMenuItem>> {
    let values = template
        .as_array()
        .ok_or_else(|| Error::message("A context menu template must be an array"))?;
    let mut rows = Vec::new();
    let mut generated = 0usize;
    for value in values {
        flatten_context_item(value, None, &mut rows, &mut generated)?;
    }
    Ok(rows)
}

fn flatten_context_item(
    value: &Value,
    parent: Option<&str>,
    rows: &mut Vec<ContextMenuItem>,
    generated: &mut usize,
) -> Result<()> {
    let Some(object) = value.as_object() else {
        return Err(Error::message("A context menu item must be an object"));
    };
    let kind_name = object
        .get("type")
        .or_else(|| object.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("normal");
    let children = object.get("children").and_then(Value::as_array);
    let kind = menu_kind(kind_name, children.is_some());
    if kind == MenuKind::Separator {
        rows.push(ContextMenuItem {
            parent_id: parent.map(str::to_owned),
            kind,
            ..ContextMenuItem::default()
        });
        return Ok(());
    }
    let id = object
        .get("id")
        .or_else(|| object.get("item_id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let id = match id {
        Some(id) => Some(id),
        None if children.is_some() => {
            *generated += 1;
            Some(format!("__menu_{generated}"))
        }
        None => None,
    };
    let parent_id = object
        .get("parent_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| parent.map(str::to_owned));
    let label = object
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let role = object
        .get("role")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| (kind_name == "native" || kind_name == "role").then(|| label.clone()));
    let icon = menu_icon(object);
    rows.push(ContextMenuItem {
        id: id.clone(),
        parent_id,
        label,
        accelerator: object
            .get("accelerator")
            .and_then(Value::as_str)
            .map(str::to_owned),
        role,
        kind,
        disabled: object
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        checked: object
            .get("checked")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        danger: object
            .get("danger")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        icon,
    });
    if let Some(children) = children {
        for child in children {
            flatten_context_item(child, id.as_deref(), rows, generated)?;
        }
    }
    Ok(())
}

fn menu_kind(name: &str, has_children: bool) -> MenuKind {
    match name {
        "separator" => MenuKind::Separator,
        "submenu" | "group" => MenuKind::Submenu,
        "checkbox" => MenuKind::Checkbox,
        "radio" => MenuKind::Radio,
        _ if has_children => MenuKind::Submenu,
        _ => MenuKind::Command,
    }
}

fn menu_icon(object: &serde_json::Map<String, Value>) -> Option<MenuIcon> {
    let path = object
        .get("icon_path")
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let codepoint = object
        .get("icon_codepoint")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    if path.is_none() && codepoint == 0 {
        return None;
    }
    Some(MenuIcon {
        path,
        data: Vec::new(),
        codepoint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn separators_get_distinct_native_ids_without_rewriting_explicit_items() {
        let mut items = items(&serde_json::json!([
            {"id":"parent", "label":"Parent", "children":[{"type":"separator"}]},
            {"type":"separator"},
            {"id":"__jade_separator_0", "label":"Explicit"},
            {"type":"separator"},
        ]))
        .unwrap();
        items[4].id = Some("separator.explicit".into());
        let (rows, _buffers) = owned_menu(&items).unwrap();
        let read = |ptr| unsafe { CStr::from_ptr(ptr).to_str().unwrap() };
        let ids: Vec<_> = rows.iter().map(|row| read(row.id)).collect();
        assert_eq!(
            ids,
            [
                "parent",
                "__jade_separator_1",
                "__jade_separator_2",
                "__jade_separator_0",
                "separator.explicit"
            ]
        );
        assert_eq!(read(rows[1].parent_id), "parent");
        assert!(rows[2].parent_id.is_null());
    }
}
