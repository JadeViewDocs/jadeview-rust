use crate::{Error, Result, app::Session};
use std::{ffi::CString, path::Path, sync::Arc};

/// A native system tray icon. Dropping it removes the icon.
pub struct Tray {
    id: u32,
    session: Arc<Session>,
}

impl Tray {
    pub fn new() -> Result<Self> {
        Self::create(crate::app::global_session()?)
    }

    pub(crate) fn create(session: Arc<Session>) -> Result<Self> {
        let native = session.usable()?;
        let id = unsafe { (native.tray_create)() };
        if id == 0 {
            return Err(native.error("tray_create"));
        }
        Ok(Self { id, session })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn set_tooltip(&self, text: &str) -> Result<&Self> {
        let native = self.session.usable()?;
        let text = CString::new(text)?;
        native.accepted(
            unsafe { (native.tray_set_tooltip)(self.id, text.as_ptr()) },
            "tray_set_tooltip",
        )?;
        Ok(self)
    }

    pub fn set_icon(&self, path: &Path) -> Result<&Self> {
        let native = self.session.usable()?;
        let path = path
            .to_str()
            .ok_or_else(|| Error::message("Tray icon paths must be valid UTF-8"))?;
        let path = CString::new(path)?;
        native.accepted(
            unsafe { (native.tray_set_icon_from_file)(self.id, path.as_ptr()) },
            "tray_set_icon_from_file",
        )?;
        Ok(self)
    }

    pub fn set_visible(&self, visible: bool) -> Result<&Self> {
        let native = self.session.usable()?;
        native.accepted(
            unsafe { (native.tray_set_visible)(self.id, i32::from(visible)) },
            "tray_set_visible",
        )?;
        Ok(self)
    }

    pub fn show(&self) -> Result<&Self> {
        self.set_visible(true)
    }

    pub fn hide(&self) -> Result<&Self> {
        self.set_visible(false)
    }

    pub fn destroy(&mut self) {
        if self.id == 0 {
            return;
        }
        if let Ok(native) = self.session.usable() {
            unsafe { (native.tray_destroy)(self.id) };
        }
        self.id = 0;
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.destroy();
    }
}
