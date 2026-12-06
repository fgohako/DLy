use thiserror::Error;

#[derive(Debug, Error)]
pub enum DlyError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("SHA256 checksum missing for {tool} ({asset})")]
    ChecksumMissing { tool: String, asset: String },

    #[error("SHA256 checksum mismatch for {tool} ({asset}): expected {expected}, got {actual}")]
    ChecksumMismatch {
        tool: String,
        asset: String,
        expected: String,
        actual: String,
    },

    #[error("required binary '{tool}' is missing: {reason}")]
    BinaryMissing { tool: String, reason: String },

    #[error("binary '{tool}' is currently in use by an active job")]
    BinaryBusy { tool: String },

    #[error("archive extraction error: {0}")]
    Archive(String),

    #[error("invalid setting: {0}")]
    InvalidSetting(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("unsupported platform or architecture: {0}")]
    UnsupportedPlatform(String),

    #[error("DRM-protected media is not supported: {0}")]
    DrmProtected(String),

    #[error("CAPTCHA or anti-bot gate requires manual verification: {0}")]
    CaptchaRequired(String),

    #[error("unsupported URL: {0}")]
    UnsupportedUrl(String),

    #[error("extraction failed: {0}")]
    Extraction(String),

    #[error("operation cancelled")]
    Cancelled,
}

impl DlyError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "IO_ERROR",
            Self::Db(_) => "DB_ERROR",
            Self::Http(_) => "HTTP_ERROR",
            Self::Json(_) => "JSON_ERROR",
            Self::ChecksumMissing { .. } => "CHECKSUM_MISSING",
            Self::ChecksumMismatch { .. } => "CHECKSUM_MISMATCH",
            Self::BinaryMissing { .. } => "BINARY_MISSING",
            Self::BinaryBusy { .. } => "BINARY_BUSY",
            Self::Archive(_) => "ARCHIVE_ERROR",
            Self::InvalidSetting(_) => "INVALID_SETTING",
            Self::InvalidInput(_) => "INVALID_INPUT",
            Self::UnsupportedPlatform(_) => "UNSUPPORTED_PLATFORM",
            Self::DrmProtected(_) => "DRM_PROTECTED",
            Self::CaptchaRequired(_) => "CAPTCHA_REQUIRED",
            Self::UnsupportedUrl(_) => "UNSUPPORTED_URL",
            Self::Extraction(_) => "EXTRACTION_ERROR",
            Self::Cancelled => "CANCELLED",
        }
    }
}

pub type DlyResult<T> = Result<T, DlyError>;
