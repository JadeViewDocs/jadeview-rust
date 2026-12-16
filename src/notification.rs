use crate::{Result, app::global_session, system};

/// Static notification helpers matching the Python SDK's `Notification` object.
pub struct Notification;

impl Notification {
    pub fn show(title: &str, body: &str) -> Result<bool> {
        system::notify(&global_session()?, title, body)?;
        Ok(true)
    }
}
