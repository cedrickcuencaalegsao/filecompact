//! JPEG adapter backed by `smallpeg` (pure Rust, no dependencies).
//!
//! Lossless mode rewrites only the entropy coding (optimized Huffman tables and
//! progressive scans) and keeps every DCT coefficient and metadata segment.
//! Lossy mode decodes and re-encodes at the requested quality, carrying the
//! original EXIF and ICC profile over to the new file.

use crate::domain::{CompressionPolicy, Compressor, DomainError, Format, Mode, SourceFile};

/// JPEG optimizer.
#[derive(Debug, Default, Clone, Copy)]
pub struct JpegCompressor;

impl Compressor for JpegCompressor {
    fn supports(&self, format: Format) -> bool {
        format == Format::Jpeg
    }

    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError> {
        let bytes = file.bytes();
        let limits = smallpeg::Limits::default().max_pixels(policy.max_pixels);
        match policy.mode {
            Mode::Lossless => {
                // `None` means the file is of a kind that cannot be safely
                // rewritten losslessly (or is malformed): keep the original.
                Ok(smallpeg::optimize_jpeg_with(bytes, &limits).unwrap_or_else(|| bytes.to_vec()))
            }
            Mode::Lossy { quality } => {
                let lossless =
                    smallpeg::optimize_jpeg_with(bytes, &limits).unwrap_or_else(|| bytes.to_vec());
                match reencode_lossy(bytes, quality, &limits)? {
                    Some(lossy) if lossy.len() < lossless.len() => Ok(lossy),
                    _ => Ok(lossless),
                }
            }
        }
    }
}

/// Decodes and re-encodes at `quality`, preserving EXIF and ICC.
/// Returns `Ok(None)` when the file cannot be decoded by `smallpeg`.
fn reencode_lossy(
    bytes: &[u8],
    quality: u8,
    limits: &smallpeg::Limits,
) -> Result<Option<Vec<u8>>, DomainError> {
    let Some(info) = smallpeg::jpeg_info(bytes) else {
        return Ok(None);
    };
    if info.width == 0 || info.height == 0 || info.width > 65535 || info.height > 65535 {
        return Ok(None);
    }

    let mut encoder = smallpeg::Encoder::new(quality.clamp(1, 100));
    if let Some(icc) = smallpeg::jpeg_icc_profile(bytes) {
        encoder = encoder.icc_profile(&icc);
    }
    if let Some(exif) = exif_tiff(bytes) {
        encoder = encoder.exif(exif);
    }

    let expected = |channels: usize| info.width as usize * info.height as usize * channels;

    if info.components == 4 {
        let Some(image) = smallpeg::decode_cmyk_with(bytes, limits) else {
            return Ok(None);
        };
        if image.pixels.len() != expected(4) {
            return Ok(None);
        }
        return Ok(Some(encoder.encode_cmyk(
            &image.pixels,
            image.width,
            image.height,
            image.adobe,
        )));
    }

    let Some(image) = smallpeg::decode_jpeg_with(bytes, limits) else {
        return Ok(None);
    };
    match image.channels {
        1 if image.pixels.len() == expected(1) => Ok(Some(encoder.encode_gray(
            &image.pixels,
            image.width,
            image.height,
        ))),
        3 if image.pixels.len() == expected(3) => Ok(Some(encoder.encode_rgb(
            &image.pixels,
            image.width,
            image.height,
        ))),
        _ => Ok(None),
    }
}

/// Returns the TIFF payload of the EXIF APP1 segment (without the `Exif\0\0`
/// identifier), if the file has one before its first scan.
fn exif_tiff(bytes: &[u8]) -> Option<&[u8]> {
    for segment in segments(bytes) {
        if segment.marker == 0xE1 && segment.data.starts_with(b"Exif\0\0") {
            return Some(&segment.data[6..]);
        }
    }
    None
}

struct Segment<'a> {
    marker: u8,
    data: &'a [u8],
}

/// Iterates marker segments from SOI up to (not including) the first scan.
fn segments(bytes: &[u8]) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut pos = 2usize;
    while pos + 1 < bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else { break };
        pos += 1;
        match marker {
            0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => break,
            _ => {}
        }
        let Some(len) = bytes
            .get(pos..pos + 2)
            .map(|s| usize::from(u16::from_be_bytes([s[0], s[1]])))
        else {
            break;
        };
        if len < 2 {
            break;
        }
        let Some(data) = bytes.get(pos + 2..pos + len) else {
            break;
        };
        out.push(Segment { marker, data });
        pos += len;
    }
    out
}
