use super::format::Format;

/// Errors returned by [`crate::compress`].
///
/// Third-party codec and parser errors are mapped into these variants so callers
/// never depend on internal adapter crates.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DomainError {
    /// The input is larger than [`crate::Options::max_input_bytes`].
    InputTooLarge {
        /// Actual input size, in bytes.
        size: u64,
        /// Configured maximum input size, in bytes.
        limit: u64,
    },
    /// The expanded contents are larger than [`crate::Options::max_decompressed_bytes`].
    DecompressedSizeTooLarge {
        /// Declared or observed expanded size, in bytes.
        size: u64,
        /// Configured maximum expanded size, in bytes.
        limit: u64,
    },
    /// The image exceeds a width, height, or pixel-count limit.
    ImageDimensionsTooLarge {
        /// Detected image width, in pixels.
        width: u32,
        /// Detected image height, in pixels.
        height: u32,
        /// Configured maximum width, in pixels.
        max_width: u32,
        /// Configured maximum height, in pixels.
        max_height: u32,
        /// Configured maximum total pixel area (`width * height`).
        max_pixels: u64,
    },
    /// The contents do not match any supported format.
    UnsupportedFormat,
    /// The format was recognized, but its Cargo feature is disabled.
    FormatDisabled(Format),
    /// The document is signed or encrypted and will not be rewritten.
    SignedOrEncryptedDocument,
    /// The file is truncated, malformed, or corrupt.
    InvalidFile(String),
    /// One or more fields in [`crate::Options`] are out of range or zero.
    InvalidOptions(String),
    /// Compression failed inside an encoder or rewriter.
    CompressionFailed(String),
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputTooLarge { size, limit } => {
                write!(f, "input is too large: {size} bytes (limit {limit} bytes)")
            }
            Self::DecompressedSizeTooLarge { size, limit } => write!(
                f,
                "decompressed size is too large: {size} bytes (limit {limit} bytes)"
            ),
            Self::ImageDimensionsTooLarge {
                width,
                height,
                max_width,
                max_height,
                max_pixels,
            } => write!(
                f,
                "image dimensions are too large: {width}x{height} (limits {max_width}x{max_height}, {max_pixels} pixels)"
            ),
            Self::UnsupportedFormat => f.write_str("unsupported file format"),
            Self::FormatDisabled(format) => {
                write!(f, "{format} support is disabled (enable its Cargo feature)")
            }
            Self::SignedOrEncryptedDocument => {
                f.write_str("signed or encrypted documents are not rewritten")
            }
            Self::InvalidFile(reason) => write!(f, "invalid or corrupt file: {reason}"),
            Self::InvalidOptions(reason) => write!(f, "invalid options: {reason}"),
            Self::CompressionFailed(reason) => write!(f, "compression failed: {reason}"),
        }
    }
}

impl std::error::Error for DomainError {}
