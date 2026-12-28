use super::error::DomainError;

/// How aggressively to compress. [`Mode::Lossless`] is the default.
///
/// # Examples
///
/// ```
/// use filecompact::{Mode, Options};
///
/// assert_eq!(Options::default().mode, Mode::Lossless);
///
/// let lossy = Options {
///     mode: Mode::Lossy { quality: 75 },
///     ..Options::default()
/// };
/// assert_eq!(lossy.mode, Mode::Lossy { quality: 75 });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    /// Shrink the file without altering its visual or document content.
    #[default]
    Lossless,
    /// Allow quality loss in exchange for smaller files.
    Lossy {
        /// Target quality from `1` (smallest) to `100` (highest quality).
        quality: u8,
    },
}

/// Lowest valid lossy quality.
pub const MIN_QUALITY: u8 = 1;
/// Highest valid lossy quality.
pub const MAX_QUALITY: u8 = 100;

/// The compression mode plus the safety limits applied to every input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionPolicy {
    pub mode: Mode,
    /// Largest accepted input, in bytes.
    pub max_input_bytes: u64,
    /// Largest accepted expanded size (declared ZIP contents, decoded image pixels), in bytes.
    pub max_decompressed_bytes: u64,
    /// Largest accepted image width, in pixels.
    pub max_width: u32,
    /// Largest accepted image height, in pixels.
    pub max_height: u32,
    /// Largest accepted image area, in pixels.
    pub max_pixels: u64,
}

impl Default for CompressionPolicy {
    fn default() -> Self {
        Self {
            mode: Mode::Lossless,
            max_input_bytes: 20 * 1024 * 1024,
            max_decompressed_bytes: 512 * 1024 * 1024,
            max_width: 32_768,
            max_height: 32_768,
            max_pixels: 100_000_000,
        }
    }
}

impl CompressionPolicy {
    /// Rejects contradictory or out-of-range settings.
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Mode::Lossy { quality } = self.mode
            && !(MIN_QUALITY..=MAX_QUALITY).contains(&quality)
        {
            return Err(DomainError::InvalidOptions(format!(
                "lossy quality must be between {MIN_QUALITY} and {MAX_QUALITY}, got {quality}"
            )));
        }
        if self.max_input_bytes == 0 {
            return Err(DomainError::InvalidOptions(
                "max_input_bytes must be greater than zero".into(),
            ));
        }
        if self.max_decompressed_bytes == 0 {
            return Err(DomainError::InvalidOptions(
                "max_decompressed_bytes must be greater than zero".into(),
            ));
        }
        if self.max_width == 0 || self.max_height == 0 || self.max_pixels == 0 {
            return Err(DomainError::InvalidOptions(
                "image dimension limits must be greater than zero".into(),
            ));
        }
        Ok(())
    }

    /// Rule 4: inputs over the size limit are rejected.
    pub fn check_input_size(&self, size: usize) -> Result<(), DomainError> {
        let size = size as u64;
        if size > self.max_input_bytes {
            return Err(DomainError::InputTooLarge {
                size,
                limit: self.max_input_bytes,
            });
        }
        Ok(())
    }

    /// Rejects expanded data over the decompressed size limit.
    pub fn check_decompressed_size(&self, size: u64) -> Result<(), DomainError> {
        if size > self.max_decompressed_bytes {
            return Err(DomainError::DecompressedSizeTooLarge {
                size,
                limit: self.max_decompressed_bytes,
            });
        }
        Ok(())
    }

    /// Rejects images over the width, height or total pixel limit.
    pub fn check_image_dimensions(&self, width: u32, height: u32) -> Result<(), DomainError> {
        let pixels = u64::from(width) * u64::from(height);
        if width > self.max_width || height > self.max_height || pixels > self.max_pixels {
            return Err(DomainError::ImageDimensionsTooLarge {
                width,
                height,
                max_width: self.max_width,
                max_height: self.max_height,
                max_pixels: self.max_pixels,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_lossless() {
        assert_eq!(CompressionPolicy::default().mode, Mode::Lossless);
        assert!(CompressionPolicy::default().validate().is_ok());
    }

    #[test]
    fn rejects_bad_quality() {
        for quality in [0, 101, 255] {
            let policy = CompressionPolicy {
                mode: Mode::Lossy { quality },
                ..Default::default()
            };
            assert!(matches!(
                policy.validate(),
                Err(DomainError::InvalidOptions(_))
            ));
        }
        let policy = CompressionPolicy {
            mode: Mode::Lossy { quality: 75 },
            ..Default::default()
        };
        assert!(policy.validate().is_ok());
    }

    #[test]
    fn rejects_zero_limits() {
        let policy = CompressionPolicy {
            max_pixels: 0,
            ..Default::default()
        };
        assert!(matches!(
            policy.validate(),
            Err(DomainError::InvalidOptions(_))
        ));
    }

    #[test]
    fn dimension_limits() {
        let policy = CompressionPolicy {
            max_width: 100,
            max_height: 100,
            max_pixels: 5_000,
            ..Default::default()
        };
        assert!(policy.check_image_dimensions(100, 50).is_ok());
        assert!(policy.check_image_dimensions(101, 10).is_err());
        assert!(policy.check_image_dimensions(10, 101).is_err());
        assert!(policy.check_image_dimensions(100, 51).is_err());
    }
}
