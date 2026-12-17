use super::{Session, lock};
use crate::{Error, Result, ffi};
use serde_json::Value;
use std::{
    ffi::CStr,
    ptr::null_mut,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const ACCEPTED: u32 = 1;
const WAITING: u32 = 2;
const SUCCEEDED: u32 = 3;
const FAILED: u32 = 4;
const CANCELLED: u32 = 5;

/// An asynchronous JadeView operation with a 64-bit request ID.
///
/// Operations such as script evaluation use the default output, JSON.
/// Mounting an existing WebView returns `Request<()>`; success confirms
/// the mount, not completion of page navigation.
#[must_use = "Read or wait for the request result to confirm native success"]
pub struct Request<T = Value> {
    id: u64,
    session: Arc<Session>,
    operation: &'static str,
    decode: fn(Completion, &'static str) -> Result<T>,
    read: Mutex<bool>,
}

impl<T> Request<T> {
    fn new(
        session: &Arc<Session>,
        id: u64,
        operation: &'static str,
        decode: fn(Completion, &'static str) -> Result<T>,
    ) -> Result<Self> {
        if id == 0 {
            return Err(session
                .usable()
                .map_or_else(|error| error, |native| native.error(operation)));
        }
        Ok(Self {
            id,
            session: session.clone(),
            operation,
            decode,
            read: Mutex::new(false),
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// Return `None` while pending. Reading a terminal result consumes it;
    /// later reads of this request return an error.
    pub fn try_result(&self) -> Result<Option<T>> {
        let mut read = lock(&self.read);
        if *read {
            return Err(Error::message(
                "The JadeView request result was already read",
            ));
        }
        let native = self.session.usable()?;
        let mut raw = ffi::RequestResult {
            state: 0,
            error_code: 0,
            object_id: 0,
            message: null_mut(),
        };
        let status = unsafe { (native.get_request_result)(self.id, &mut raw) };
        if status != 0 {
            let error = native.error("get_request_result");
            if !raw.message.is_null() {
                unsafe { (native.free_request_result)(&mut raw) };
            }
            return Err(error);
        }
        let state = raw.state;
        let terminal = matches!(state, SUCCEEDED | FAILED | CANCELLED);
        let completed = terminal.then(|| Completion {
            state,
            error_code: raw.error_code,
            message: if raw.message.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(raw.message) }
                    .to_string_lossy()
                    .into_owned()
            },
        });
        unsafe { (native.free_request_result)(&mut raw) };
        if let Some(completed) = completed {
            unsafe { (native.release_request)(self.id) };
            *read = true;
            (self.decode)(completed, self.operation).map(Some)
        } else if matches!(state, ACCEPTED | WAITING) {
            Ok(None)
        } else {
            Err(Error::message(format!(
                "Unexpected JadeView request state {state}"
            )))
        }
    }

    /// Wait up to 35 seconds for a result. Call from application code or a
    /// worker thread, not from a native UI/IPC callback.
    pub fn wait(&self) -> Result<T> {
        self.wait_timeout(Duration::from_secs(35))
    }

    /// A timeout does not cancel the native operation; the result can still be
    /// read later. Do not issue a duplicate just because the wait expired.
    pub fn wait_timeout(&self, timeout: Duration) -> Result<T> {
        let started = Instant::now();
        loop {
            if let Some(result) = self.try_result()? {
                return Ok(result);
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(Error::message("Timed out waiting for WebView request"));
            }
            thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

impl Request<()> {
    pub(super) fn attachment(session: &Arc<Session>, id: u64) -> Result<Self> {
        Self::new(session, id, "add_webview_to_window", decode_attachment)
    }
}

pub(super) fn request(session: &Arc<Session>, id: u64, operation: &'static str) -> Result<Request> {
    Request::new(session, id, operation, decode_json)
}

struct Completion {
    state: u32,
    error_code: i32,
    message: String,
}

fn decode_json(value: Completion, _: &'static str) -> Result<Value> {
    if value.state == SUCCEEDED {
        Ok(serde_json::from_str(&value.message).unwrap_or(Value::String(value.message)))
    } else {
        Err(Error::message(if value.message.is_empty() {
            "WebView request failed".to_owned()
        } else {
            value.message
        }))
    }
}

fn decode_attachment(value: Completion, operation: &'static str) -> Result<()> {
    if value.state != SUCCEEDED {
        return Err(Error::Native {
            operation,
            code: value.error_code,
            message: if !value.message.is_empty() {
                value.message
            } else if value.state == CANCELLED {
                "WebView attachment was cancelled".into()
            } else {
                "WebView attachment failed".into()
            },
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completion(state: u32, error_code: i32, value: &str) -> Completion {
        Completion {
            state,
            error_code,
            message: value.into(),
        }
    }

    #[test]
    fn attachment_reports_native_failure_and_cancellation() {
        const OP: &str = "add_webview_to_window";
        assert!(decode_attachment(completion(SUCCEEDED, 0, ""), OP).is_ok());
        match decode_attachment(completion(FAILED, -14, "view is unavailable"), OP).unwrap_err() {
            Error::Native {
                operation,
                code,
                message,
            } => {
                assert_eq!(
                    (operation, code, message.as_str()),
                    (OP, -14, "view is unavailable")
                );
            }
            other => panic!("unexpected error {other}"),
        }
        assert!(decode_attachment(completion(CANCELLED, -14, ""), OP).is_err());
    }

    #[test]
    fn existing_request_outputs_remain_json_or_plain_text() {
        let decode = |value| decode_json(completion(SUCCEEDED, 0, value), "evaluate").unwrap();
        assert_eq!(decode("42"), serde_json::json!(42));
        assert_eq!(decode("a plain reply"), serde_json::json!("a plain reply"));
        assert_eq!(decode(""), serde_json::json!(""));
    }
}
