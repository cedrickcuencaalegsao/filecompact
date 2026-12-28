//! PDF adapter backed by `lopdf` (MIT).
//!
//! Lossless mode recompresses streams with FlateDecode where that is smaller,
//! optimizes embedded JPEG images through the injected JPEG compressor, packs
//! objects into object streams and removes unused objects.
//!
//! Lossy mode additionally downsamples and re-encodes supported embedded
//! images: DCTDecode JPEG images (grayscale, RGB or CMYK) and 8-bit
//! FlateDecode/uncompressed grayscale or RGB images. Images with masks, decode
//! arrays, unusual color spaces or other encodings are left as they are.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, Stream};

use crate::domain::{CompressionPolicy, Compressor, DomainError, Format, Mode, SourceFile};
use crate::infrastructure::detection::detect_format;
use crate::infrastructure::image::jpeg;

/// Optimizer for PDF documents.
pub struct PdfCompressor<'a> {
    image_compressors: &'a [&'a dyn Compressor],
}

impl<'a> PdfCompressor<'a> {
    /// Creates a PDF compressor that delegates embedded JPEG optimization to
    /// `image_compressors`.
    pub fn new(image_compressors: &'a [&'a dyn Compressor]) -> Self {
        Self { image_compressors }
    }

    fn jpeg_compressor(&self) -> Option<&'a dyn Compressor> {
        self.image_compressors
            .iter()
            .copied()
            .find(|c| c.supports(Format::Jpeg))
    }
}

impl Compressor for PdfCompressor<'_> {
    fn supports(&self, format: Format) -> bool {
        format == Format::Pdf
    }

    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError> {
        let bytes = file.bytes();
        let limit = usize::try_from(policy.max_decompressed_bytes).unwrap_or(usize::MAX);
        let options = LoadOptions {
            max_decompressed_size: Some(limit),
            ..LoadOptions::default()
        };
        let mut doc = match Document::load_mem_with_options(bytes, options) {
            Ok(doc) => doc,
            // Cannot be parsed safely: keep the original, unless it looks protected.
            Err(e) => {
                return if is_protected_bytes(bytes) {
                    Err(DomainError::SignedOrEncryptedDocument)
                } else if is_memory_limit(&e) {
                    Err(too_large(policy))
                } else {
                    Ok(bytes.to_vec())
                };
            }
        };

        if doc.trailer.has(b"Encrypt")
            || doc.is_encrypted()
            || doc.was_encrypted()
            || is_signed(&doc)
            || is_protected_bytes(bytes)
        {
            return Err(DomainError::SignedOrEncryptedDocument);
        }
        if doc.catalog().is_err() {
            // Without a catalog the file is not a usable document; do not rewrite it.
            return Ok(bytes.to_vec());
        }

        let mut budget = Budget {
            used: 0,
            limit: policy.max_decompressed_bytes,
        };
        check_streams_and_images(&doc, policy, &mut budget)?;

        if let Mode::Lossy { quality } = policy.mode {
            optimize_images_lossy(&mut doc, quality, policy, &mut budget)?;
        }
        optimize_embedded_jpegs(&mut doc, self.jpeg_compressor(), policy);
        recompress_streams(&mut doc, &mut budget)?;

        doc.prune_objects();
        doc.renumber_objects();

        let mut best: Option<Vec<u8>> = None;
        let mut candidates = vec![SaveOptions::default()];
        if supports_object_streams(&doc) {
            candidates.push(SaveOptions {
                use_object_streams: true,
                use_xref_streams: true,
                ..SaveOptions::default()
            });
        }
        for options in candidates {
            let mut out = Vec::with_capacity(bytes.len());
            if doc.save_with_options(&mut out, options).is_ok()
                && out.starts_with(b"%PDF-")
                && best.as_ref().is_none_or(|b| out.len() < b.len())
            {
                best = Some(out);
            }
        }
        Ok(best.unwrap_or_else(|| bytes.to_vec()))
    }
}

// ---------------------------------------------------------------------------
// Protection
// ---------------------------------------------------------------------------

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The Milestone 1 byte scan: `/Encrypt`, or `/ByteRange` with `/Sig` or `/DocTimeStamp`.
fn is_protected_bytes(bytes: &[u8]) -> bool {
    contains(bytes, b"/Encrypt")
        || (contains(bytes, b"/ByteRange")
            && (contains(bytes, b"/Sig") || contains(bytes, b"/DocTimeStamp")))
}

fn dict_is_signature(dict: &Dictionary) -> bool {
    matches!(dict.get_type(), Ok(b"Sig") | Ok(b"DocTimeStamp"))
        || (dict.has(b"ByteRange") && dict.has(b"Contents"))
        || dict.has(b"ByteRange")
}

/// Looks through every parsed object, including those stored in object streams,
/// for signature dictionaries, signature fields and usage-rights signatures.
fn is_signed(doc: &Document) -> bool {
    doc.objects.values().any(|object| {
        let dict = match object {
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &stream.dict,
            _ => return false,
        };
        dict_is_signature(dict)
            || (matches!(dict.get(b"FT"), Ok(Object::Name(n)) if n == b"Sig") && dict.has(b"V"))
            || dict.has(b"Perms")
    }) || doc.trailer.has(b"ByteRange")
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

struct Budget {
    used: u64,
    limit: u64,
}

impl Budget {
    /// Remaining bytes, as a per-stream decode limit.
    fn remaining(&self) -> usize {
        usize::try_from(self.limit.saturating_sub(self.used)).unwrap_or(usize::MAX)
    }

    fn add(&mut self, size: u64) -> Result<(), DomainError> {
        self.used = self.used.saturating_add(size);
        if self.used > self.limit {
            return Err(DomainError::DecompressedSizeTooLarge {
                size: self.used,
                limit: self.limit,
            });
        }
        Ok(())
    }
}

fn too_large(policy: &CompressionPolicy) -> DomainError {
    DomainError::DecompressedSizeTooLarge {
        size: policy.max_decompressed_bytes.saturating_add(1),
        limit: policy.max_decompressed_bytes,
    }
}

fn is_memory_limit(err: &lopdf::Error) -> bool {
    matches!(
        err,
        lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. })
    )
}

fn is_image(stream: &Stream) -> bool {
    matches!(stream.dict.get(b"Subtype"), Ok(Object::Name(n)) if n == b"Image")
}

/// Decodes every stream within the decompressed-size budget and checks the
/// dimensions of every image XObject.
fn check_streams_and_images(
    doc: &Document,
    policy: &CompressionPolicy,
    budget: &mut Budget,
) -> Result<(), DomainError> {
    for object in doc.objects.values() {
        let Object::Stream(stream) = object else {
            continue;
        };
        if is_image(stream) {
            let dim = |key: &[u8]| -> Option<u32> {
                let (_, value) = doc.dereference(stream.dict.get(key).ok()?).ok()?;
                u32::try_from(value.as_i64().ok()?).ok()
            };
            if let (Some(w), Some(h)) = (dim(b"Width"), dim(b"Height")) {
                policy.check_image_dimensions(w, h)?;
                let decoded = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
                policy.check_decompressed_size(decoded)?;
            }
        }
        match stream.decompressed_content_with_limit(budget.remaining().saturating_add(1)) {
            Ok(data) => budget.add(data.len() as u64)?,
            Err(e) if is_memory_limit(&e) => return Err(too_large(policy)),
            // Image codecs (DCT, JPX, CCITT, JBIG2) and corrupt streams are not decoded here.
            Err(_) => budget.add(stream.content.len() as u64)?,
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Lossless stream recompression
// ---------------------------------------------------------------------------

fn filters(stream: &Stream) -> Vec<Vec<u8>> {
    match stream.dict.get(b"Filter") {
        Ok(Object::Name(name)) => vec![name.clone()],
        Ok(Object::Array(items)) => items
            .iter()
            .filter_map(|o| o.as_name().ok().map(<[u8]>::to_vec))
            .collect(),
        Ok(_) => vec![b"?".to_vec()],
        Err(_) => Vec::new(),
    }
}

/// Streams whose bytes may be decoded and stored again with FlateDecode.
fn may_recompress(stream: &Stream) -> bool {
    if !stream.allows_compression {
        return false;
    }
    // Indirect lengths or decode parameters are shared objects; leave them alone.
    if matches!(stream.dict.get(b"Length"), Ok(Object::Reference(_)))
        || matches!(stream.dict.get(b"DecodeParms"), Ok(Object::Reference(_)))
        || stream.dict.get(b"DP").is_ok()
    {
        return false;
    }
    if matches!(stream.dict.get(b"DecodeParms"), Ok(Object::Array(_))) {
        return false;
    }
    let filters = filters(stream);
    if filters.is_empty() {
        return !stream.dict.has(b"Filter");
    }
    filters.iter().all(|f| {
        matches!(
            f.as_slice(),
            b"FlateDecode"
                | b"Fl"
                | b"LZWDecode"
                | b"LZW"
                | b"ASCII85Decode"
                | b"A85"
                | b"ASCIIHexDecode"
                | b"AHx"
                | b"RunLengthDecode"
                | b"RL"
        )
    })
}

fn recompress_streams(doc: &mut Document, budget: &mut Budget) -> Result<(), DomainError> {
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        let Some(Object::Stream(stream)) = doc.objects.get(&id) else {
            continue;
        };
        if !may_recompress(stream) {
            continue;
        }
        let original_len = stream.content.len();
        let Ok(plain) = stream.get_plain_content_with_limit(budget.remaining().saturating_add(1))
        else {
            continue;
        };
        let mut candidate = Stream::new(Dictionary::new(), plain);
        if candidate.compress().is_err() || !candidate.dict.has(b"Filter") {
            continue;
        }
        // Keep the new encoding only if it beats the stored bytes by more than
        // the dictionary overhead of adding /Filter /FlateDecode.
        if candidate.content.len() + 20 >= original_len {
            continue;
        }
        if let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) {
            stream.dict.remove(b"DecodeParms");
            stream.dict.set("Filter", "FlateDecode");
            stream.set_content(candidate.content);
        }
    }
    Ok(())
}

/// Optimizes DCTDecode JPEG image streams with the injected JPEG compressor,
/// using the caller's mode (lossless optimization, or lossy re-encoding).
fn optimize_embedded_jpegs(
    doc: &mut Document,
    compressor: Option<&dyn Compressor>,
    policy: &CompressionPolicy,
) {
    let Some(compressor) = compressor else {
        return;
    };
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        let Some(Object::Stream(stream)) = doc.objects.get(&id) else {
            continue;
        };
        if !is_image(stream) || filters(stream) != [b"DCTDecode".to_vec()] {
            continue;
        }
        if detect_format(&stream.content) != Some(Format::Jpeg) {
            continue;
        }
        let raw = stream.content.clone();
        let embedded = SourceFile::new(&raw, Format::Jpeg);
        if let Ok(candidate) = compressor.compress(&embedded, policy)
            && candidate.len() < raw.len()
            && detect_format(&candidate) == Some(Format::Jpeg)
            && jpeg::component_count(&candidate) == jpeg::component_count(&raw)
            && let Some(Object::Stream(stream)) = doc.objects.get_mut(&id)
        {
            stream.set_content(candidate);
        }
    }
}

fn supports_object_streams(doc: &Document) -> bool {
    let version = doc.version.trim_start_matches("%PDF-");
    let mut parts = version.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(1);
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(0);
    major > 1 || (major == 1 && minor >= 5)
}

// ---------------------------------------------------------------------------
// Lossy image downsampling
// ---------------------------------------------------------------------------

/// Scale factor applied to image dimensions in lossy mode: 0.5 at quality 1,
/// approaching 1.0 at quality 100.
fn lossy_scale(quality: u8) -> f64 {
    0.5 + 0.5 * f64::from(quality.clamp(1, 100)) / 100.0
}

fn scaled(value: u32, scale: f64) -> u32 {
    ((f64::from(value) * scale).round() as u32).max(1)
}

/// Resolves the color space to a name and, for ICCBased, its component count.
fn color_space(doc: &Document, dict: &Dictionary) -> Option<(Vec<u8>, Option<i64>)> {
    let (_, cs) = doc.dereference(dict.get(b"ColorSpace").ok()?).ok()?;
    match cs {
        Object::Name(name) => Some((name.clone(), None)),
        Object::Array(items) => {
            let first = items.first()?.as_name().ok()?.to_vec();
            if first == b"ICCBased" {
                let (_, profile) = doc.dereference(items.get(1)?).ok()?;
                let n = profile
                    .as_stream()
                    .ok()?
                    .dict
                    .get(b"N")
                    .ok()?
                    .as_i64()
                    .ok()?;
                Some((first, Some(n)))
            } else {
                Some((first, None))
            }
        }
        _ => None,
    }
}

fn channels_for(doc: &Document, dict: &Dictionary) -> Option<u8> {
    let (name, n) = color_space(doc, dict)?;
    match (name.as_slice(), n) {
        (b"DeviceGray" | b"CalGray", _) | (b"ICCBased", Some(1)) => Some(1),
        (b"DeviceRGB" | b"CalRGB", _) | (b"ICCBased", Some(3)) => Some(3),
        (b"DeviceCMYK", _) | (b"ICCBased", Some(4)) => Some(4),
        _ => None,
    }
}

/// Images that other objects use as a soft mask or stencil mask.
fn mask_targets(doc: &Document) -> HashSet<ObjectId> {
    let mut ids = HashSet::new();
    for object in doc.objects.values() {
        let dict = match object {
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        for key in [b"SMask".as_slice(), b"Mask".as_slice()] {
            if let Ok(Object::Reference(id)) = dict.get(key) {
                ids.insert(*id);
            }
        }
    }
    ids
}

fn int_entry(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<i64> {
    let (_, value) = doc.dereference(dict.get(key).ok()?).ok()?;
    value.as_i64().ok()
}

/// Whether the image has features that make resampling unsafe.
fn has_unsupported_features(
    doc: &Document,
    id: ObjectId,
    dict: &Dictionary,
    masks: &HashSet<ObjectId>,
) -> bool {
    masks.contains(&id)
        || dict.has(b"SMask")
        || dict.has(b"Mask")
        || dict.has(b"Decode")
        || dict.has(b"SMaskInData")
        || matches!(dict.get(b"ImageMask"), Ok(Object::Boolean(true)))
        || int_entry(doc, dict, b"BitsPerComponent") != Some(8)
}

/// Box-filter downscale of interleaved 8-bit samples.
fn downscale(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    channels: usize,
) -> Option<Vec<u8>> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || dw > sw || dh > sh {
        return None;
    }
    if src.len() != sw.checked_mul(sh)?.checked_mul(channels)? {
        return None;
    }
    let mut out = vec![0u8; dw * dh * channels];
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = (((dy + 1) * sh).div_ceil(dh)).max(y0 + 1).min(sh);
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = (((dx + 1) * sw).div_ceil(dw)).max(x0 + 1).min(sw);
            let count = ((y1 - y0) * (x1 - x0)) as u32;
            for c in 0..channels {
                let mut sum = 0u32;
                for y in y0..y1 {
                    let row = (y * sw + x0) * channels + c;
                    for x in 0..(x1 - x0) {
                        sum += u32::from(src[row + x * channels]);
                    }
                }
                out[(dy * dw + dx) * channels + c] = ((sum + count / 2) / count) as u8;
            }
        }
    }
    Some(out)
}

fn optimize_images_lossy(
    doc: &mut Document,
    quality: u8,
    policy: &CompressionPolicy,
    budget: &mut Budget,
) -> Result<(), DomainError> {
    let masks = mask_targets(doc);
    let scale = lossy_scale(quality);
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        let Some(Object::Stream(stream)) = doc.objects.get(&id) else {
            continue;
        };
        if !is_image(stream) || has_unsupported_features(doc, id, &stream.dict, &masks) {
            continue;
        }
        let Some(channels) = channels_for(doc, &stream.dict) else {
            continue;
        };
        let (Some(w), Some(h)) = (
            int_entry(doc, &stream.dict, b"Width").and_then(|v| u32::try_from(v).ok()),
            int_entry(doc, &stream.dict, b"Height").and_then(|v| u32::try_from(v).ok()),
        ) else {
            continue;
        };
        if w == 0 || h == 0 {
            continue;
        }
        let (dw, dh) = (scaled(w, scale), scaled(h, scale));
        if dw == w && dh == h {
            continue;
        }
        let filter = filters(stream);
        let replacement = if filter == [b"DCTDecode".to_vec()] {
            downsample_jpeg(stream, channels, (w, h), (dw, dh), quality, policy)
        } else if (filter.is_empty() && !stream.dict.has(b"Filter"))
            || filter == [b"FlateDecode".to_vec()]
        {
            if channels == 4 || stream.dict.has(b"DecodeParms") {
                None
            } else {
                downsample_raw(stream, channels, (w, h), (dw, dh), budget)?
            }
        } else {
            None
        };
        if let Some((content, flate)) = replacement
            && content.len()
                < doc
                    .objects
                    .get(&id)
                    .and_then(|o| o.as_stream().ok())
                    .map_or(0, |s| s.content.len())
            && let Some(Object::Stream(stream)) = doc.objects.get_mut(&id)
        {
            stream.dict.set("Width", i64::from(dw));
            stream.dict.set("Height", i64::from(dh));
            if flate {
                stream.dict.set("Filter", "FlateDecode");
            }
            stream.set_content(content);
        }
    }
    Ok(())
}

fn downsample_jpeg(
    stream: &Stream,
    channels: u8,
    (w, h): (u32, u32),
    (dw, dh): (u32, u32),
    quality: u8,
    policy: &CompressionPolicy,
) -> Option<(Vec<u8>, bool)> {
    let raw = &stream.content;
    if detect_format(raw) != Some(Format::Jpeg) || jpeg::has_exif_orientation(raw) {
        return None;
    }
    // RGB JPEG data stored as CMYK-style direct samples, or with a Decode array, is
    // handled by the caller's feature check; mismatched component counts are not.
    if jpeg::component_count(raw) != Some(channels) {
        return None;
    }
    let decoded = jpeg::decode_samples(raw, policy.max_pixels)?;
    if decoded.width != w || decoded.height != h || decoded.channels != channels {
        return None;
    }
    let small = downscale(
        &decoded.pixels,
        w as usize,
        h as usize,
        dw as usize,
        dh as usize,
        usize::from(channels),
    )?;
    let encoded = jpeg::encode_samples(&small, dw, dh, channels, quality, raw)?;
    Some((encoded, false))
}

fn downsample_raw(
    stream: &Stream,
    channels: u8,
    (w, h): (u32, u32),
    (dw, dh): (u32, u32),
    budget: &mut Budget,
) -> Result<Option<(Vec<u8>, bool)>, DomainError> {
    let plain = match stream.get_plain_content_with_limit(budget.remaining().saturating_add(1)) {
        Ok(plain) => plain,
        Err(e) if is_memory_limit(&e) => {
            return Err(DomainError::DecompressedSizeTooLarge {
                size: budget.limit.saturating_add(1),
                limit: budget.limit,
            });
        }
        Err(_) => return Ok(None),
    };
    let Some(small) = downscale(
        &plain,
        w as usize,
        h as usize,
        dw as usize,
        dh as usize,
        usize::from(channels),
    ) else {
        return Ok(None);
    };
    let mut candidate = Stream::new(Dictionary::new(), small.clone());
    if candidate.compress().is_ok() && candidate.dict.has(b"Filter") {
        Ok(Some((candidate.content, true)))
    } else {
        Ok(Some((small, false)))
    }
}
