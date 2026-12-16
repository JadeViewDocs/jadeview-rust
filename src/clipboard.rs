use crate::{Result, app::global_session};

/// Static text clipboard helpers matching the Python SDK's `Clipboard` object.
pub struct Clipboard;

impl Clipboard {
    pub fn read_text() -> Result<String> {
        global_session()?.clipboard_read_text()
    }

    pub fn write_text(text: &str) -> Result<bool> {
        global_session()?.clipboard_write_text(text)?;
        Ok(true)
    }
}
