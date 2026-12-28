//! PNG adapter backed by `oxipng` (lossless).

use crate::domain::{CompressionPolicy, Compressor, DomainError, Format, Mode, SourceFile};

/// Lossless PNG optimizer.
#[derive(Debug, Default, Clone, Copy)]
pub struct PngCompressor;

impl Compressor for PngCompressor {
    fn supports(&self, format: Format) -> bool {
        format == Format::Png
    }

    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError> {
        if policy.mode != Mode::Lossless {
            // Lossy PNG (color reduction) is planned for a later milestone.
            // Returning the input unchanged keeps the output valid and never larger.
            return Ok(file.bytes().to_vec());
        }
        let options = oxipng::Options {
            max_decompressed_size: Some(
                usize::try_from(policy.max_decompressed_bytes).unwrap_or(usize::MAX),
            ),
            ..oxipng::Options::default()
        };
        match oxipng::optimize_from_memory(file.bytes(), &options) {
            Ok(bytes) => Ok(bytes),
            // Rewriting would invalidate a signature or manifest: keep the original.
            Err(oxipng::PngError::C2PAMetadataPreventsChanges)
            | Err(oxipng::PngError::ChunkPreventsChanges(_)) => Ok(file.bytes().to_vec()),
            Err(oxipng::PngError::InflatedDataTooLong(limit)) => {
                Err(DomainError::DecompressedSizeTooLarge {
                    size: (limit as u64).saturating_add(1),
                    limit: policy.max_decompressed_bytes,
                })
            }
            Err(e) => Err(DomainError::InvalidFile(format!("PNG error: {e}"))),
        }
    }
}
