//! WebP adapter backed by `webp-turbo` (pure Rust port of libwebp).
//!
//! Lossless mode re-encodes losslessly (pixel-exact). Lossy mode encodes with
//! the requested quality. ICC, EXIF and XMP metadata are carried over, and
//! animated WebP files are returned unchanged.

use crate::domain::{CompressionPolicy, Compressor, DomainError, Format, Mode, SourceFile};

/// WebP optimizer.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebpCompressor;

impl Compressor for WebpCompressor {
    fn supports(&self, format: Format) -> bool {
        format == Format::Webp
    }

    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError> {
        let bytes = file.bytes();
        let limits = webp_turbo::DecodeLimits::new(policy.max_pixels)
            .with_max_width(policy.max_width)
            .with_max_height(policy.max_height);

        let image = match webp_turbo::read(bytes, limits) {
            Ok(image) => image,
            // Not decodable (truncated or unsupported): keep the original bytes.
            Err(_) => return Ok(bytes.to_vec()),
        };
        if image.is_animated() {
            return Ok(bytes.to_vec());
        }

        let Ok(pixels) = image.to_rgba8(webp_turbo::AlphaOutput::Straight) else {
            // Header is readable but the pixel data is not: keep the original.
            return Ok(bytes.to_vec());
        };
        let (width, height) = (image.width(), image.height());

        let coding = match policy.mode {
            // Re-encoding a lossy image losslessly keeps its decoded pixels, but
            // usually grows the file; the domain discards it in that case.
            Mode::Lossless => webp_turbo::EncodeOptions::lossless(),
            Mode::Lossy { quality } => {
                webp_turbo::EncodeOptions::lossy(f32::from(quality.clamp(1, 100)))
            }
        };
        let mut options = coding;
        if let Some(icc) = image.icc_profile() {
            options = options.with_icc_profile(icc);
        }
        if let Some(exif) = image.exif() {
            options = options.with_exif(exif);
        }
        if let Some(xmp) = image.xmp() {
            options = options.with_xmp(xmp);
        }

        let Ok(encoded) = webp_turbo::encode_rgba8(&pixels, width, height, &options) else {
            return Ok(bytes.to_vec());
        };

        // In lossy mode also try a lossless re-encode and keep the smaller one.
        if matches!(policy.mode, Mode::Lossy { .. }) {
            let mut lossless = webp_turbo::EncodeOptions::lossless();
            if let Some(icc) = image.icc_profile() {
                lossless = lossless.with_icc_profile(icc);
            }
            if let Some(exif) = image.exif() {
                lossless = lossless.with_exif(exif);
            }
            if let Some(xmp) = image.xmp() {
                lossless = lossless.with_xmp(xmp);
            }
            if let Ok(candidate) = webp_turbo::encode_rgba8(&pixels, width, height, &lossless)
                && candidate.len() < encoded.len()
            {
                return Ok(candidate);
            }
        }
        Ok(encoded)
    }
}
