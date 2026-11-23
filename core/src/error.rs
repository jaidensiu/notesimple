use std::fmt;

/// Errors cross the FFI as `{"err": {"code": ..., "message": ...}}`. Codes are stable API.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreError {
    pub code: &'static str,
    pub message: String,
}

impl CoreError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        CoreError { code, message: message.into() }
    }
    pub fn invalid(m: impl Into<String>) -> Self { Self::new("invalid", m) }
    pub fn not_found(m: impl Into<String>) -> Self { Self::new("not_found", m) }
    pub fn corrupt(m: impl Into<String>) -> Self { Self::new("corrupt", m) }
    pub fn pdf(m: impl Into<String>) -> Self { Self::new("pdf", m) }
    pub fn cancelled() -> Self { Self::new("cancelled", "operation cancelled") }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        // ENOSPC: surface as its own code so the UI can say "not enough storage"
        if e.raw_os_error() == Some(28) || e.kind() == std::io::ErrorKind::StorageFull {
            return CoreError::new("no_space", e.to_string());
        }
        if e.kind() == std::io::ErrorKind::NotFound {
            return CoreError::new("not_found", e.to_string());
        }
        CoreError::new("io", e.to_string())
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self { CoreError::new("corrupt", e.to_string()) }
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self { CoreError::new("index", e.to_string()) }
}

impl From<zip::result::ZipError> for CoreError {
    fn from(e: zip::result::ZipError) -> Self { CoreError::new("archive", e.to_string()) }
}

pub type Result<T> = std::result::Result<T, CoreError>;
