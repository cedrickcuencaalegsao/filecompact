use crate::domain::{
    CompressionPolicy, CompressionResult, Compressor, DomainError, FormatDetector, SourceFile,
};

/// The "compress a file" use case.
pub struct CompressFile<'a> {
    detector: &'a dyn FormatDetector,
    compressors: &'a [&'a dyn Compressor],
}

impl<'a> CompressFile<'a> {
    pub fn new(detector: &'a dyn FormatDetector, compressors: &'a [&'a dyn Compressor]) -> Self {
        Self {
            detector,
            compressors,
        }
    }

    pub fn execute(
        &self,
        input: &[u8],
        policy: &CompressionPolicy,
    ) -> Result<CompressionResult, DomainError> {
        // 1. Validate the policy and check the size limit.
        policy.validate()?;
        policy.check_input_size(input.len())?;

        // 2. Identify the format.
        let Some(format) = self.detector.detect(input) else {
            return Err(if self.detector.is_protected_container(input) {
                DomainError::SignedOrEncryptedDocument
            } else {
                DomainError::UnsupportedFormat
            });
        };
        let file = SourceFile::new(input, format);

        // 3. Enforce protection rules and structural limits.
        let inspection = self.detector.inspect(&file)?;
        if inspection.protected {
            return Err(DomainError::SignedOrEncryptedDocument);
        }
        if let Some((width, height)) = inspection.dimensions {
            policy.check_image_dimensions(width, height)?;
        }
        if let Some(size) = inspection.decompressed_bytes {
            policy.check_decompressed_size(size)?;
        }

        // 4. A known format whose feature is disabled is reported as such.
        if !format.is_enabled() {
            return Err(DomainError::FormatDisabled(format));
        }

        // 5. Select a compressor that supports it.
        let Some(compressor) = self.compressors.iter().find(|c| c.supports(format)) else {
            // Detected, enabled, but not implemented yet: return it unchanged.
            return Ok(CompressionResult::unchanged(input, format));
        };

        // 6. Compress, then let the domain keep the candidate only if smaller.
        let candidate = compressor.compress(&file, policy)?;
        Ok(CompressionResult::from_candidate(input, candidate, format))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Format, Inspection, Mode};

    struct FakeDetector {
        format: Option<Format>,
        inspection: Inspection,
    }

    impl FormatDetector for FakeDetector {
        fn detect(&self, _bytes: &[u8]) -> Option<Format> {
            self.format
        }
        fn inspect(&self, _file: &SourceFile<'_>) -> Result<Inspection, DomainError> {
            Ok(self.inspection)
        }
    }

    #[cfg(feature = "png")]
    struct FixedCompressor(Vec<u8>);

    #[cfg(feature = "png")]
    impl Compressor for FixedCompressor {
        fn supports(&self, format: Format) -> bool {
            format == Format::Png
        }
        fn compress(
            &self,
            _file: &SourceFile<'_>,
            _policy: &CompressionPolicy,
        ) -> Result<Vec<u8>, DomainError> {
            Ok(self.0.clone())
        }
    }

    fn detector(format: Option<Format>) -> FakeDetector {
        FakeDetector {
            format,
            inspection: Inspection::default(),
        }
    }

    #[cfg(feature = "png")]
    #[test]
    fn mock_compressor_returning_larger_bytes_yields_original() {
        let d = detector(Some(Format::Png));
        let bigger = FixedCompressor(b"this is much larger than input".to_vec());
        let compressors: [&dyn Compressor; 1] = [&bigger];
        let result = CompressFile::new(&d, &compressors)
            .execute(b"small", &CompressionPolicy::default())
            .unwrap();
        assert_eq!(result.data, b"small");
        assert!(!result.changed);
        assert_eq!(result.compressed_size, result.original_size);
    }

    #[cfg(feature = "png")]
    #[test]
    fn mock_compressor_returning_smaller_bytes_is_kept() {
        let d = detector(Some(Format::Png));
        let smaller = FixedCompressor(b"sm".to_vec());
        let compressors: [&dyn Compressor; 1] = [&smaller];
        let result = CompressFile::new(&d, &compressors)
            .execute(b"small", &CompressionPolicy::default())
            .unwrap();
        if Format::Png.is_enabled() {
            assert_eq!(result.data, b"sm");
            assert!(result.changed);
        }
    }

    #[test]
    fn unknown_format_is_rejected() {
        let d = detector(None);
        let err = CompressFile::new(&d, &[])
            .execute(b"???", &CompressionPolicy::default())
            .unwrap_err();
        assert_eq!(err, DomainError::UnsupportedFormat);
    }

    #[test]
    fn input_limit_is_checked_before_detection() {
        let d = detector(None);
        let policy = CompressionPolicy {
            max_input_bytes: 2,
            ..Default::default()
        };
        let err = CompressFile::new(&d, &[])
            .execute(b"abc", &policy)
            .unwrap_err();
        assert_eq!(err, DomainError::InputTooLarge { size: 3, limit: 2 });
    }

    #[test]
    fn invalid_policy_is_rejected() {
        let d = detector(Some(Format::Png));
        let policy = CompressionPolicy {
            mode: Mode::Lossy { quality: 0 },
            ..Default::default()
        };
        let err = CompressFile::new(&d, &[])
            .execute(b"abc", &policy)
            .unwrap_err();
        assert!(matches!(err, DomainError::InvalidOptions(_)));
    }

    #[test]
    fn protected_documents_are_rejected() {
        let d = FakeDetector {
            format: Some(Format::Pdf),
            inspection: Inspection {
                protected: true,
                ..Default::default()
            },
        };
        let err = CompressFile::new(&d, &[])
            .execute(b"%PDF-1.7", &CompressionPolicy::default())
            .unwrap_err();
        assert_eq!(err, DomainError::SignedOrEncryptedDocument);
    }

    #[test]
    fn inspected_limits_are_enforced() {
        let d = FakeDetector {
            format: Some(Format::Pdf),
            inspection: Inspection {
                decompressed_bytes: Some(1_000),
                ..Default::default()
            },
        };
        let policy = CompressionPolicy {
            max_decompressed_bytes: 999,
            ..Default::default()
        };
        let err = CompressFile::new(&d, &[])
            .execute(b"%PDF-1.7", &policy)
            .unwrap_err();
        assert_eq!(
            err,
            DomainError::DecompressedSizeTooLarge {
                size: 1_000,
                limit: 999
            }
        );

        let d = FakeDetector {
            format: Some(Format::Png),
            inspection: Inspection {
                dimensions: Some((10, 10)),
                ..Default::default()
            },
        };
        let policy = CompressionPolicy {
            max_pixels: 99,
            ..Default::default()
        };
        let err = CompressFile::new(&d, &[])
            .execute(b"png", &policy)
            .unwrap_err();
        assert!(matches!(err, DomainError::ImageDimensionsTooLarge { .. }));
    }
}
