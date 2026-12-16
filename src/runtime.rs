use crate::{Error, Result, ffi::Native};
use std::ffi::{CStr, c_char};

/// Version of the JadeView library built into this process.
#[derive(Clone, Debug)]
pub struct Runtime {
    version: String,
}

impl Runtime {
    pub fn linked() -> Result<Self> {
        Self::from_native(&Native::linked()?)
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn build(&self) -> Option<&str> {
        self.version.split('.').nth(3)
    }

    pub(crate) fn from_native(native: &Native) -> Result<Self> {
        let mut buffer = [0 as c_char; 96];
        native.accepted(
            unsafe { (native.jadeview_version)(buffer.as_mut_ptr(), buffer.len()) },
            "jadeview_version",
        )?;
        let bytes =
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer.len()) };
        let version = CStr::from_bytes_until_nul(bytes)
            .ok()
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| Error::message("Invalid linked JadeView version"))?;
        let expected = env!("JADEVIEW_LINKED_RELEASE");
        if !expected.is_empty() && expected != version {
            return Err(Error::message(format!(
                "Expected JadeView {expected}, linked library is {version}"
            )));
        }
        Ok(Self {
            version: version.into(),
        })
    }
}
