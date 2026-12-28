//! PNG adapter backed by `oxipng` (lossless) and `color_quant` (lossy palette reduction).

use std::io::Cursor;

use crate::domain::{CompressionPolicy, Compressor, DomainError, Format, Mode, SourceFile};

/// PNG optimizer: lossless recompression, or lossy color reduction to a palette.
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
        match policy.mode {
            Mode::Lossless => optimize_lossless(file.bytes(), policy),
            Mode::Lossy { quality } => {
                // Validate the file (and the C2PA rule) with the lossless pass first.
                let lossless = optimize_lossless(file.bytes(), policy)?;
                if has_c2pa_manifest(file.bytes()) {
                    return Ok(lossless);
                }
                match reduce_colors(file.bytes(), quality, policy)? {
                    Some(quantized) => {
                        let quantized = optimize_lossless(&quantized, policy)?;
                        // Keep whichever is smaller; the domain still compares with the input.
                        Ok(if quantized.len() < lossless.len() {
                            quantized
                        } else {
                            lossless
                        })
                    }
                    // Animated PNGs are left to the lossless optimizer.
                    None => Ok(lossless),
                }
            }
        }
    }
}

fn optimize_lossless(bytes: &[u8], policy: &CompressionPolicy) -> Result<Vec<u8>, DomainError> {
    let options = oxipng::Options {
        max_decompressed_size: Some(
            usize::try_from(policy.max_decompressed_bytes).unwrap_or(usize::MAX),
        ),
        ..oxipng::Options::default()
    };
    match oxipng::optimize_from_memory(bytes, &options) {
        Ok(bytes) => Ok(bytes),
        // Rewriting would invalidate a signature or manifest: keep the original.
        Err(oxipng::PngError::C2PAMetadataPreventsChanges)
        | Err(oxipng::PngError::ChunkPreventsChanges(_)) => Ok(bytes.to_vec()),
        Err(oxipng::PngError::InflatedDataTooLong(limit)) => {
            Err(DomainError::DecompressedSizeTooLarge {
                size: (limit as u64).saturating_add(1),
                limit: policy.max_decompressed_bytes,
            })
        }
        Err(e) => Err(DomainError::InvalidFile(format!("PNG error: {e}"))),
    }
}

/// Walks the chunk list and reports a `caBX` chunk (a C2PA manifest).
fn has_c2pa_manifest(bytes: &[u8]) -> bool {
    let mut pos = 8usize;
    while let Some(header) = bytes.get(pos..pos + 8) {
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if &header[4..8] == b"caBX" {
            return true;
        }
        if &header[4..8] == b"IEND" {
            break;
        }
        pos = match pos.checked_add(12).and_then(|p| p.checked_add(len)) {
            Some(next) => next,
            None => break,
        };
    }
    false
}

/// Maps a quality of 1..=100 to a palette size of 16..=256 colors.
fn palette_size(quality: u8) -> usize {
    let q = usize::from(quality.clamp(1, 100));
    16 + (q - 1) * (256 - 16) / 99
}

/// Decodes the PNG to RGBA8 and re-encodes it as an indexed PNG.
/// Returns `Ok(None)` for animated PNGs, which are not rewritten.
fn reduce_colors(
    bytes: &[u8],
    quality: u8,
    policy: &CompressionPolicy,
) -> Result<Option<Vec<u8>>, DomainError> {
    let invalid = |e: png::DecodingError| DomainError::InvalidFile(format!("PNG error: {e}"));

    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_limits(png::Limits {
        bytes: usize::try_from(policy.max_decompressed_bytes).unwrap_or(usize::MAX),
    });
    let mut reader = decoder.read_info().map_err(invalid)?;
    if reader.info().is_animated() {
        return Ok(None);
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| DomainError::InvalidFile("PNG is too large to decode".into()))?;
    policy.check_decompressed_size(size as u64)?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(invalid)?;
    let (width, height) = (info.width, info.height);
    buf.truncate(info.buffer_size());

    let pixels = (width as usize) * (height as usize);
    let mut rgba = Vec::with_capacity(pixels * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(&buf),
        png::ColorType::Rgb => {
            for p in buf.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in &buf {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in buf.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        png::ColorType::Indexed => {
            return Err(DomainError::InvalidFile(
                "PNG palette was not expanded".into(),
            ));
        }
    }
    if rgba.len() != pixels * 4 || pixels == 0 {
        return Err(DomainError::InvalidFile(
            "PNG pixel data has an unexpected size".into(),
        ));
    }

    let colors = palette_size(quality);
    // samplefac 10 is the usual speed/quality trade-off (1 is slowest and best).
    let quantizer = color_quant::NeuQuant::new(10, colors, &rgba);
    let map = quantizer.color_map_rgba();
    let entries = map.len() / 4;
    if entries == 0 {
        return Err(DomainError::CompressionFailed("empty PNG palette".into()));
    }

    let mut palette = Vec::with_capacity(entries * 3);
    let mut transparency = Vec::with_capacity(entries);
    for entry in map.as_chunks::<4>().0 {
        palette.extend_from_slice(&entry[..3]);
        transparency.push(entry[3]);
    }
    // Drop trailing opaque alpha entries.
    while transparency.last() == Some(&255) {
        transparency.pop();
    }

    let mut indices = Vec::with_capacity(pixels);
    for p in rgba.as_chunks::<4>().0 {
        let mut index = quantizer.index_of(p);
        if index >= entries {
            index = entries - 1;
        }
        indices.push(index as u8);
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(palette);
        if !transparency.is_empty() {
            encoder.set_trns(transparency);
        }
        let mut writer = encoder
            .write_header()
            .map_err(|e| DomainError::CompressionFailed(format!("PNG error: {e}")))?;
        writer
            .write_image_data(&indices)
            .map_err(|e| DomainError::CompressionFailed(format!("PNG error: {e}")))?;
    }
    Ok(Some(out))
}
