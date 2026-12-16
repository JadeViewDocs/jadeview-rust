use crate::{Error, Result, app::Session};
use serde_json::Value;
use std::{ffi::CString, sync::Arc};

pub(crate) fn set(session: &Arc<Session>, file: &str, key: &str, value: &Value) -> Result<()> {
    let native = session.usable()?;
    let file = CString::new(file)?;
    let key = CString::new(key)?;
    let payload = CString::new(serde_json::to_string(value)?)?;
    let code = unsafe { (native.yaml_set)(file.as_ptr(), key.as_ptr(), payload.as_ptr()) };
    if code == 1 {
        Ok(())
    } else {
        Err(native.error("yaml_set"))
    }
}

pub(crate) fn get(session: &Arc<Session>, file: &str, key: &str) -> Result<Value> {
    let native = session.usable()?;
    let file = CString::new(file)?;
    let key = CString::new(key)?;
    let mut buffer = vec![0 as std::ffi::c_char; 4096];
    loop {
        let code = unsafe {
            (native.yaml_get)(
                file.as_ptr(),
                key.as_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
            )
        };
        match code {
            1 => {
                let text = crate::app::c_buffer(&buffer)?;
                if text.is_empty() {
                    return Ok(Value::Null);
                }
                return Ok(serde_json::from_str(text)
                    .unwrap_or_else(|_| Value::String(text.to_owned())));
            }
            0 => return Ok(Value::Null),
            needed if needed >= 2 => {
                let needed = needed as usize;
                if needed > 16 * 1024 * 1024 {
                    return Err(Error::message("Stored value exceeds the 16 MiB limit"));
                }
                buffer.resize(needed, 0);
            }
            _ => return Err(native.error("yaml_get")),
        }
    }
}

/// Static YAML storage helpers matching the Python SDK's `Storage` object.
pub struct Storage;

impl Storage {
    pub fn set(file: &str, key: &str, value: &Value) -> Result<bool> {
        set(&crate::app::global_session()?, file, key, value)?;
        Ok(true)
    }

    pub fn get(file: &str, key: &str) -> Result<Value> {
        get(&crate::app::global_session()?, file, key)
    }
}
