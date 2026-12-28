use super::format::Format;

/// Errors raised by the domain, the use case or an adapter.
///
/// Adapters convert third-party errors into these variants.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DomainError {
    /// The input is larger than `max_input_bytes`.
    InputTooLarge { size: u64, limit: u64 },
    /// The expanded contents are larger than `max_decompressed_bytes`.
    DecompressedSizeTooLarge { size: u64, limit: u64 },
    /// The image exceeds a width, height or pixel limit.
    ImageDimensionsTooLarge {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
        max_pixels: u64,
    },
    /// The contents are not a supported format.
    UnsupportedFormat,
    /// The format is known, but its Cargo feature is disabled.
    FormatDisabled(Format),
    /// The document is signed or encrypted and will not be rewritten.
    SignedOrEncryptedDocument,
    /// The file is truncated, malformed or corrupt.
    InvalidFile(String),
    /// The options are out of range or contradictory.
    InvalidOptions(String),
    /// Compression failed for another reason.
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
