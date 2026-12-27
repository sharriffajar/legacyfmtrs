use std::fmt;

/// Result type used across `legacyfmtrs-core`.
pub type Result<T> = std::result::Result<T, Error>;

/// Structured error returned by demuxers, muxers, and scanners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Unexpected end of input while reading a field or payload.
    Truncated {
        context: &'static str,
        needed: usize,
        available: usize,
    },
    /// Invalid signature, magic bytes, or container header.
    InvalidSignature(&'static str),
    /// Malformed structure or unsupported field value.
    Malformed(&'static str),
    /// A numeric calculation overflowed.
    Overflow(&'static str),
    /// Input exceeded a configured safety limit (anti-OOM / anti-loop).
    LimitExceeded(&'static str),
    /// PreviousTagSize validation failed in FLV.
    PrevTagSizeMismatch { expected: u32, actual: u32 },
    /// Could not identify container format.
    UnknownFormat,
    /// Invalid input argument passed to a muxer.
    InvalidInput(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated {
                context,
                needed,
                available,
            } => write!(
                f,
                "truncated input in {context}: needed {needed} bytes, {available} available"
            ),
            Error::InvalidSignature(msg) => write!(f, "invalid signature: {msg}"),
            Error::Malformed(msg) => write!(f, "malformed container: {msg}"),
            Error::Overflow(msg) => write!(f, "arithmetic overflow: {msg}"),
            Error::LimitExceeded(msg) => write!(f, "limit exceeded: {msg}"),
            Error::PrevTagSizeMismatch { expected, actual } => write!(
                f,
                "FLV PreviousTagSize mismatch: expected {expected}, actual {actual}"
            ),
            Error::UnknownFormat => write!(f, "unknown container format"),
            Error::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
        }
    }
}

impl std::error::Error for Error {}
