//! Office Open XML (DOCX, XLSX, PPTX) adapter backed by `zip`.
//!
//! Reads the ZIP container safely, optimizes embedded PNG and JPEG media parts
//! through injected [`Compressor`] ports without renaming them, and rewrites
//! the ZIP while copying unchanged entries verbatim.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::domain::{
    CompressionPolicy, Compressor, DomainError, Format, FormatDetector, SourceFile,
};
use crate::infrastructure::detection::{MagicByteDetector, detect_format};

/// Optimizer for DOCX, XLSX and PPTX containers.
pub struct OfficeCompressor<'a> {
    image_compressors: &'a [&'a dyn Compressor],
}

impl<'a> OfficeCompressor<'a> {
    /// Creates an Office compressor that delegates embedded image optimization
    /// to `image_compressors`.
    pub fn new(image_compressors: &'a [&'a dyn Compressor]) -> Self {
        Self { image_compressors }
    }
}

/// Returns the raw entry name as UTF-8, rejecting names that are not UTF-8.
fn entry_name(raw: &[u8]) -> Result<&str, DomainError> {
    std::str::from_utf8(raw)
        .map_err(|_| DomainError::InvalidFile("ZIP entry name is not valid UTF-8".into()))
}

fn is_media_part(name: &str, media_prefix: &str) -> bool {
    !name.ends_with('/') && name.starts_with(media_prefix)
}

impl Compressor for OfficeCompressor<'_> {
    fn supports(&self, format: Format) -> bool {
        format.is_office()
    }

    fn compress(
        &self,
        file: &SourceFile<'_>,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError> {
        let bytes = file.bytes();
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(map_zip_error)?;

        let media_prefix = match file.format() {
            Format::Docx => "word/media/",
            Format::Xlsx => "xl/media/",
            Format::Pptx => "ppt/media/",
            _ => return Ok(bytes.to_vec()),
        };

        // Pass 1: validate every entry's name, protection flags and declared size
        // without decompressing anything.
        // The `zip` crate indexes entries by name, so a repeated name silently
        // hides the earlier entry; reject such archives instead of rewriting them.
        if archive.has_duplicate_names() {
            return Err(DomainError::InvalidFile(
                "duplicate ZIP entry names in central directory".into(),
            ));
        }
        let mut seen_names = HashSet::with_capacity(archive.len());
        let mut total_declared: u64 = 0;
        let mut has_media = false;

        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).map_err(map_zip_error)?;
            if entry.encrypted() {
                return Err(DomainError::SignedOrEncryptedDocument);
            }
            let name = entry_name(entry.name_raw())?;
            validate_entry_name(name)?;
            if name
                .get(.."_xmlsignatures/".len())
                .is_some_and(|p| p.eq_ignore_ascii_case("_xmlsignatures/"))
            {
                return Err(DomainError::SignedOrEncryptedDocument);
            }
            if !seen_names.insert(name.to_owned()) {
                return Err(DomainError::InvalidFile(format!(
                    "duplicate ZIP entry: {name}"
                )));
            }
            total_declared = total_declared.saturating_add(entry.size());
            policy.check_decompressed_size(total_declared)?;
            has_media |= is_media_part(name, media_prefix);
        }

        // Pass 2: decompress every entry (bounded by the remaining budget) so the
        // limit also applies to the actual expanded bytes, which may exceed the
        // declared sizes, and optimize embedded PNG and JPEG media entries.
        let detector = MagicByteDetector;
        let mut total_read: u64 = 0;
        let mut optimized: HashMap<usize, Vec<u8>> = HashMap::new();

        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(map_zip_error)?;
            let is_media = is_media_part(entry_name(entry.name_raw())?, media_prefix);
            let remaining = policy.max_decompressed_bytes.saturating_sub(total_read);
            let cap = remaining.saturating_add(1);
            let mut raw = Vec::new();
            let read_len = if is_media {
                (&mut entry)
                    .take(cap)
                    .read_to_end(&mut raw)
                    .map_err(|e| DomainError::InvalidFile(format!("ZIP read error: {e}")))?
                    as u64
            } else {
                std::io::copy(&mut (&mut entry).take(cap), &mut std::io::sink())
                    .map_err(|e| DomainError::InvalidFile(format!("ZIP read error: {e}")))?
            };

            if read_len > remaining {
                return Err(DomainError::DecompressedSizeTooLarge {
                    size: total_read.saturating_add(read_len),
                    limit: policy.max_decompressed_bytes,
                });
            }
            total_read = total_read.saturating_add(read_len);

            if !is_media || !has_media {
                continue;
            }

            let Some(img_format @ (Format::Png | Format::Jpeg)) = detect_format(&raw) else {
                continue;
            };

            let embedded = SourceFile::new(&raw, img_format);
            match detector.inspect(&embedded) {
                Ok(inspection) => {
                    if inspection.protected {
                        continue;
                    }
                    if let Some((w, h)) = inspection.dimensions {
                        policy.check_image_dimensions(w, h)?;
                    }
                    if let Some(size) = inspection.decompressed_bytes {
                        policy.check_decompressed_size(size)?;
                    }
                }
                Err(
                    e @ (DomainError::ImageDimensionsTooLarge { .. }
                    | DomainError::DecompressedSizeTooLarge { .. }),
                ) => return Err(e),
                Err(_) => continue,
            }

            let Some(compressor) = self
                .image_compressors
                .iter()
                .find(|c| c.supports(img_format))
            else {
                continue;
            };

            match compressor.compress(&embedded, policy) {
                // Only keep a strictly smaller candidate that is still the same image format.
                Ok(candidate)
                    if candidate.len() < raw.len()
                        && detect_format(&candidate) == Some(img_format) =>
                {
                    optimized.insert(i, candidate);
                }
                Ok(_) => {}
                Err(
                    e @ (DomainError::ImageDimensionsTooLarge { .. }
                    | DomainError::DecompressedSizeTooLarge { .. }),
                ) => return Err(e),
                Err(_) => {}
            }
        }

        if optimized.is_empty() {
            return Ok(bytes.to_vec());
        }

        // Pass 3: rewrite the ZIP container in the original entry order, copying
        // unchanged entries verbatim and writing optimized media under their exact names.
        let mut out = Vec::with_capacity(bytes.len());
        {
            let mut writer = ZipWriter::new(Cursor::new(&mut out));
            for i in 0..archive.len() {
                if let Some(new_bytes) = optimized.remove(&i) {
                    let (name, method, last_modified, unix_mode) = {
                        let raw = archive.by_index_raw(i).map_err(map_zip_error)?;
                        (
                            entry_name(raw.name_raw())?.to_owned(),
                            raw.compression(),
                            raw.last_modified(),
                            raw.unix_mode(),
                        )
                    };
                    let out_method = match method {
                        CompressionMethod::Stored => CompressionMethod::Stored,
                        _ => CompressionMethod::Deflated,
                    };
                    let mut opts = SimpleFileOptions::default().compression_method(out_method);
                    if let Some(dt) = last_modified {
                        opts = opts.last_modified_time(dt);
                    }
                    if let Some(mode) = unix_mode {
                        opts = opts.unix_permissions(mode);
                    }
                    writer.start_file(name, opts).map_err(map_zip_error)?;
                    writer.write_all(&new_bytes).map_err(|e| {
                        DomainError::CompressionFailed(format!("ZIP write error: {e}"))
                    })?;
                } else {
                    let raw = archive.by_index_raw(i).map_err(map_zip_error)?;
                    writer.raw_copy_file(raw).map_err(map_zip_error)?;
                }
            }
            writer.finish().map_err(map_zip_error)?;
        }

        Ok(out)
    }
}

/// Rejects path-traversal, absolute, backslash or control-character ZIP entry names.
fn validate_entry_name(name: &str) -> Result<(), DomainError> {
    if name.is_empty() {
        return Err(DomainError::InvalidFile("empty ZIP entry name".into()));
    }
    if name.chars().any(char::is_control) || name.contains('\\') || name.starts_with('/') {
        return Err(DomainError::InvalidFile(format!(
            "unsafe ZIP entry name: {name:?}"
        )));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(DomainError::InvalidFile(format!(
            "unsafe ZIP entry name: {name:?}"
        )));
    }
    for segment in name.split('/') {
        if segment == ".." {
            return Err(DomainError::InvalidFile(format!(
                "path traversal in ZIP entry name: {name:?}"
            )));
        }
    }
    Ok(())
}

fn map_zip_error(err: ZipError) -> DomainError {
    match err {
        ZipError::UnsupportedArchive(msg) if msg.to_ascii_lowercase().contains("encrypt") => {
            DomainError::SignedOrEncryptedDocument
        }
        other => DomainError::InvalidFile(format!("ZIP error: {other}")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct CountingStub {
        format: Format,
        calls: Cell<usize>,
        replacement: Vec<u8>,
    }

    impl Compressor for CountingStub {
        fn supports(&self, format: Format) -> bool {
            format == self.format
        }

        fn compress(
            &self,
            _file: &SourceFile<'_>,
            _policy: &CompressionPolicy,
        ) -> Result<Vec<u8>, DomainError> {
            self.calls.set(self.calls.get() + 1);
            Ok(self.replacement.clone())
        }
    }

    fn minimal_png() -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0]);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&[0u8; 200]);
        out
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (name, data) in entries {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }

    #[test]
    fn delegates_embedded_png_to_injected_compressor() {
        let png_bytes = minimal_png();
        let docx = build_zip(&[
            ("[Content_Types].xml", b"<Types/>"),
            ("word/document.xml", b"<w:document/>"),
            ("word/media/image1.png", &png_bytes),
        ]);
        let stub = CountingStub {
            format: Format::Png,
            calls: Cell::new(0),
            replacement: b"\x89PNG\r\n\x1a\nsmall".to_vec(),
        };
        let images: [&dyn Compressor; 1] = [&stub];
        let office = OfficeCompressor::new(&images);
        let source = SourceFile::new(&docx, Format::Docx);
        let out = office
            .compress(&source, &CompressionPolicy::default())
            .unwrap();
        assert_eq!(stub.calls.get(), 1);
        assert!(out.len() < docx.len());

        let mut archive = ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut media = Vec::new();
        archive
            .by_name("word/media/image1.png")
            .unwrap()
            .read_to_end(&mut media)
            .unwrap();
        assert_eq!(media, stub.replacement);
    }

    #[test]
    fn rejects_unsafe_entry_names() {
        for bad in [
            "",
            "/etc/passwd",
            "word/../secret.xml",
            "../evil.png",
            "word\\media\\image1.png",
            "C:/temp/a.xml",
            "word/media/a\0.png",
        ] {
            assert!(
                validate_entry_name(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        for good in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/media/image1.png",
            "xl/media/photo.jpeg",
            "ppt/media/slide1.jpg",
        ] {
            assert!(
                validate_entry_name(good).is_ok(),
                "expected {good:?} to be accepted"
            );
        }
    }
}
