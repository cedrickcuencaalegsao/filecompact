use super::error::DomainError;
use super::format::Format;
use super::policy::CompressionPolicy;
use super::source_file::SourceFile;

/// What inspecting a file's structure reveals, without fully decoding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Inspection {
    /// Image width and height, for image formats.
    pub dimensions: Option<(u32, u32)>,
    /// Estimated or declared size of the expanded contents, in bytes.
    pub decompressed_bytes: Option<u64>,
    /// Whether the document is signed or encrypted.
    pub protected: bool,
}

/// Identifies a file's format from its contents.
pub trait FormatDetector {
    fn detect(&self, bytes: &[u8]) -> Option<Format>;

    /// Whether unrecognized `bytes` are a protected container, such as an
    /// encrypted Office document stored as an OLE compound file.
    fn is_protected_container(&self, _bytes: &[u8]) -> bool {
        false
    }

    /// Reads structural metadata used to enforce limits and protection rules.
    /// The default reports nothing, so no limit applies.
    fn inspect(&self, _file: &SourceFile<'_>) -> Result<Inspection, DomainError> {
        Ok(Inspection::default())
    }
}

/// Something that can shrink one format.
pub trait Compressor {
    fn supports(&self, format: Format) -> bool;

    /// Returns candidate bytes. They may be larger than the input; the domain
    /// discards them in that case.
    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError>;
}
