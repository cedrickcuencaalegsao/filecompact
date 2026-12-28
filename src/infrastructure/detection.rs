//! Content-based format detection and structural inspection.
//!
//! Everything here reads headers and container metadata only. Nothing is
//! decompressed, so inspecting a hostile file cannot itself exhaust memory.

use crate::domain::{DomainError, Format, FormatDetector, Inspection, SourceFile};

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const OLE_SIGNATURE: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

/// Detects PNG, JPEG, WebP, PDF and OOXML (DOCX, XLSX, PPTX) from magic bytes
/// and, for ZIP containers, from the entry names.
#[derive(Debug, Default, Clone, Copy)]
pub struct MagicByteDetector;

impl FormatDetector for MagicByteDetector {
    fn detect(&self, bytes: &[u8]) -> Option<Format> {
        detect_format(bytes)
    }

    fn is_protected_container(&self, bytes: &[u8]) -> bool {
        is_ole_compound_file(bytes)
    }

    fn inspect(&self, file: &SourceFile<'_>) -> Result<Inspection, DomainError> {
        let bytes = file.bytes();
        match file.format() {
            Format::Png => inspect_png(bytes),
            Format::Jpeg => inspect_jpeg(bytes),
            Format::Webp => inspect_webp(bytes),
            Format::Pdf => Ok(Inspection {
                protected: pdf_is_protected(bytes),
                ..Inspection::default()
            }),
            Format::Docx | Format::Xlsx | Format::Pptx => inspect_zip(bytes),
        }
    }
}

/// Returns the format of `bytes`, or `None` if it is not recognized.
pub fn detect_format(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(PNG_SIGNATURE) {
        return Some(Format::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Format::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(Format::Webp);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(Format::Pdf);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return detect_ooxml(bytes);
    }
    None
}

// ---------------------------------------------------------------------------
// Byte helpers
// ---------------------------------------------------------------------------

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn le_u16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn le_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le_u24(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(u32::from(s[0]) | (u32::from(s[1]) << 8) | (u32::from(s[2]) << 16))
}

fn le_u64(b: &[u8], at: usize) -> Option<u64> {
    let s = b.get(at..at + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn invalid(reason: &str) -> DomainError {
    DomainError::InvalidFile(reason.to_string())
}

fn image_inspection(
    width: u32,
    height: u32,
    bytes_per_pixel: u64,
) -> Result<Inspection, DomainError> {
    if width == 0 || height == 0 {
        return Err(invalid("image has a zero dimension"));
    }
    let decompressed = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(bytes_per_pixel);
    Ok(Inspection {
        dimensions: Some((width, height)),
        decompressed_bytes: Some(decompressed),
        protected: false,
    })
}

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

fn inspect_png(bytes: &[u8]) -> Result<Inspection, DomainError> {
    // signature (8) + length (4) + "IHDR" (4) + data (13) + crc (4)
    if bytes.len() < 33 {
        return Err(invalid("truncated PNG header"));
    }
    if be_u32(bytes, 8) != Some(13) || &bytes[12..16] != b"IHDR" {
        return Err(invalid("PNG does not start with an IHDR chunk"));
    }
    let width = be_u32(bytes, 16).unwrap_or(0);
    let height = be_u32(bytes, 20).unwrap_or(0);
    let bit_depth = bytes[24];
    let color_type = bytes[25];
    let channels: u64 = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(invalid("PNG has an invalid color type")),
    };
    if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16) {
        return Err(invalid("PNG has an invalid bit depth"));
    }
    // Decoded size, rounded up to whole bytes per sample, plus one filter byte per row.
    let bits_per_pixel = channels * u64::from(bit_depth);
    let row_bytes = (u64::from(width) * bits_per_pixel).div_ceil(8) + 1;
    let decoded = row_bytes.saturating_mul(u64::from(height));
    let mut inspection = image_inspection(width, height, 1)?;
    inspection.decompressed_bytes = Some(decoded);
    Ok(inspection)
}

// ---------------------------------------------------------------------------
// JPEG
// ---------------------------------------------------------------------------

fn inspect_jpeg(bytes: &[u8]) -> Result<Inspection, DomainError> {
    let mut pos = 2; // skip SOI
    loop {
        // Find the next marker: 0xFF followed by a non-0xFF, non-0x00 byte.
        if *bytes.get(pos).ok_or_else(|| invalid("truncated JPEG"))? != 0xFF {
            return Err(invalid("JPEG marker expected"));
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *bytes.get(pos).ok_or_else(|| invalid("truncated JPEG"))?;
        pos += 1;
        match marker {
            0x00 => return Err(invalid("JPEG marker expected")),
            0x01 | 0xD0..=0xD8 => continue, // standalone markers
            0xD9 | 0xDA => return Err(invalid("JPEG has no frame header")),
            // SOF0..SOF15, excluding DHT (C4), JPG (C8) and DAC (CC).
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                let height = be_u16(bytes, pos + 3).ok_or_else(|| invalid("truncated JPEG"))?;
                let width = be_u16(bytes, pos + 5).ok_or_else(|| invalid("truncated JPEG"))?;
                let components = *bytes
                    .get(pos + 7)
                    .ok_or_else(|| invalid("truncated JPEG"))?;
                let components = u64::from(components.clamp(1, 4));
                return image_inspection(u32::from(width), u32::from(height), components);
            }
            _ => {
                let len = be_u16(bytes, pos).ok_or_else(|| invalid("truncated JPEG"))?;
                if len < 2 {
                    return Err(invalid("JPEG segment has an invalid length"));
                }
                pos += usize::from(len);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// WebP
// ---------------------------------------------------------------------------

fn inspect_webp(bytes: &[u8]) -> Result<Inspection, DomainError> {
    if bytes.len() < 20 {
        return Err(invalid("truncated WebP header"));
    }
    let chunk = &bytes[12..16];
    let data = &bytes[20..];
    match chunk {
        b"VP8 " => {
            // 3-byte frame tag, 3-byte start code 9D 01 2A, then 14-bit width and height.
            if data.len() < 10 {
                return Err(invalid("truncated WebP VP8 header"));
            }
            if data[3..6] != [0x9D, 0x01, 0x2A] {
                return Err(invalid("WebP VP8 start code missing"));
            }
            let width = u32::from(le_u16(data, 6).unwrap_or(0) & 0x3FFF);
            let height = u32::from(le_u16(data, 8).unwrap_or(0) & 0x3FFF);
            image_inspection(width, height, 3)
        }
        b"VP8L" => {
            // 1-byte signature 0x2F, then 14-bit (width - 1) and (height - 1).
            if data.len() < 5 {
                return Err(invalid("truncated WebP VP8L header"));
            }
            if data[0] != 0x2F {
                return Err(invalid("WebP VP8L signature missing"));
            }
            let bits = le_u32(data, 1).unwrap_or(0);
            let width = (bits & 0x3FFF) + 1;
            let height = ((bits >> 14) & 0x3FFF) + 1;
            image_inspection(width, height, 4)
        }
        b"VP8X" => {
            // flags (4), then 24-bit (canvas width - 1) and (canvas height - 1).
            if data.len() < 10 {
                return Err(invalid("truncated WebP VP8X header"));
            }
            let width = le_u24(data, 4).unwrap_or(0) + 1;
            let height = le_u24(data, 7).unwrap_or(0) + 1;
            image_inspection(width, height, 4)
        }
        _ => Err(invalid("unknown WebP chunk type")),
    }
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Conservative check: an `/Encrypt` entry means encrypted; a signature
/// dictionary (`/ByteRange` together with `/Sig` or `/DocTimeStamp`) means signed.
fn pdf_is_protected(bytes: &[u8]) -> bool {
    if contains(bytes, b"/Encrypt") {
        return true;
    }
    contains(bytes, b"/ByteRange")
        && (contains(bytes, b"/Sig") || contains(bytes, b"/DocTimeStamp"))
}

// ---------------------------------------------------------------------------
// ZIP / OOXML
// ---------------------------------------------------------------------------

const EOCD_SIG: u32 = 0x0605_4B50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4B50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4B50;
const CENTRAL_SIG: u32 = 0x0201_4B50;
const MAX_ENTRIES: u64 = 1_000_000;

struct ZipEntry<'a> {
    name: &'a [u8],
    flags: u16,
    uncompressed_size: u64,
}

struct CentralDirectory {
    offset: usize,
    size: usize,
    entries: u64,
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let lowest = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    (lowest..=bytes.len() - 22).rev().find(|&at| {
        le_u32(bytes, at) == Some(EOCD_SIG)
            && le_u16(bytes, at + 20).is_some_and(|len| at + 22 + usize::from(len) == bytes.len())
    })
}

fn central_directory(bytes: &[u8]) -> Result<CentralDirectory, DomainError> {
    let eocd = find_eocd(bytes).ok_or_else(|| invalid("ZIP end of central directory not found"))?;
    let entries = u64::from(le_u16(bytes, eocd + 10).unwrap_or(0));
    let size = u64::from(le_u32(bytes, eocd + 12).unwrap_or(0));
    let offset = u64::from(le_u32(bytes, eocd + 16).unwrap_or(0));

    let (entries, size, offset) =
        if entries == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
            // ZIP64: locator sits right before the EOCD.
            let locator = eocd
                .checked_sub(20)
                .filter(|&at| le_u32(bytes, at) == Some(ZIP64_LOCATOR_SIG))
                .ok_or_else(|| invalid("ZIP64 locator not found"))?;
            let record =
                le_u64(bytes, locator + 8).ok_or_else(|| invalid("truncated ZIP64 locator"))?;
            let record =
                usize::try_from(record).map_err(|_| invalid("ZIP64 offset out of range"))?;
            if le_u32(bytes, record) != Some(ZIP64_EOCD_SIG) {
                return Err(invalid("ZIP64 end of central directory not found"));
            }
            (
                le_u64(bytes, record + 32).unwrap_or(0),
                le_u64(bytes, record + 40).unwrap_or(0),
                le_u64(bytes, record + 48).unwrap_or(0),
            )
        } else {
            (entries, size, offset)
        };

    if entries > MAX_ENTRIES {
        return Err(invalid("ZIP has too many entries"));
    }
    let offset = usize::try_from(offset).map_err(|_| invalid("ZIP offset out of range"))?;
    let size = usize::try_from(size).map_err(|_| invalid("ZIP size out of range"))?;
    let end = offset
        .checked_add(size)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| invalid("ZIP central directory is out of bounds"))?;
    let _ = end;
    Ok(CentralDirectory {
        offset,
        size,
        entries,
    })
}

/// Walks the central directory, calling `visit` for each entry.
fn walk_central_directory<'a>(
    bytes: &'a [u8],
    visit: &mut dyn FnMut(ZipEntry<'a>) -> Result<(), DomainError>,
) -> Result<(), DomainError> {
    let cd = central_directory(bytes)?;
    let cd_end = cd.offset + cd.size;
    let mut pos = cd.offset;
    for _ in 0..cd.entries {
        if pos + 46 > cd_end || le_u32(bytes, pos) != Some(CENTRAL_SIG) {
            return Err(invalid("ZIP central directory is malformed"));
        }
        let flags = le_u16(bytes, pos + 8).unwrap_or(0);
        let mut uncompressed = u64::from(le_u32(bytes, pos + 24).unwrap_or(0));
        let compressed = le_u32(bytes, pos + 20).unwrap_or(0);
        let name_len = usize::from(le_u16(bytes, pos + 28).unwrap_or(0));
        let extra_len = usize::from(le_u16(bytes, pos + 30).unwrap_or(0));
        let comment_len = usize::from(le_u16(bytes, pos + 32).unwrap_or(0));
        let name_start = pos + 46;
        let extra_start = name_start + name_len;
        let next = extra_start + extra_len + comment_len;
        if next > cd_end {
            return Err(invalid("ZIP central directory entry is truncated"));
        }
        let name = &bytes[name_start..extra_start];

        if uncompressed == 0xFFFF_FFFF {
            // ZIP64 extended information extra field: uncompressed size comes first.
            let extra = &bytes[extra_start..extra_start + extra_len];
            let mut at = 0;
            let mut found = false;
            while at + 4 <= extra.len() {
                let id = le_u16(extra, at).unwrap_or(0);
                let len = usize::from(le_u16(extra, at + 2).unwrap_or(0));
                let body = at + 4;
                if body + len > extra.len() {
                    break;
                }
                if id == 0x0001 {
                    if len < 8 {
                        return Err(invalid("ZIP64 extra field is truncated"));
                    }
                    uncompressed = le_u64(extra, body).unwrap_or(0);
                    found = true;
                    break;
                }
                at = body + len;
            }
            let _ = compressed;
            if !found {
                return Err(invalid("ZIP64 size is missing"));
            }
        }

        visit(ZipEntry {
            name,
            flags,
            uncompressed_size: uncompressed,
        })?;
        pos = next;
    }
    Ok(())
}

fn detect_ooxml(bytes: &[u8]) -> Option<Format> {
    let mut word = false;
    let mut xl = false;
    let mut ppt = false;
    let mut content_types = false;
    walk_central_directory(bytes, &mut |entry| {
        match entry.name {
            b"word/document.xml" => word = true,
            b"xl/workbook.xml" => xl = true,
            b"ppt/presentation.xml" => ppt = true,
            b"[Content_Types].xml" => content_types = true,
            _ => {}
        }
        Ok(())
    })
    .ok()?;
    if !content_types {
        return None;
    }
    match (word, xl, ppt) {
        (true, false, false) => Some(Format::Docx),
        (false, true, false) => Some(Format::Xlsx),
        (false, false, true) => Some(Format::Pptx),
        _ => None,
    }
}

fn inspect_zip(bytes: &[u8]) -> Result<Inspection, DomainError> {
    let mut total: u64 = 0;
    let mut protected = false;
    walk_central_directory(bytes, &mut |entry| {
        // General purpose bit 0: the entry is encrypted.
        if entry.flags & 0x0001 != 0 {
            protected = true;
        }
        // Digital signature parts used by OPC package signing.
        if entry.name.starts_with(b"_xmlsignatures/") {
            protected = true;
        }
        total = total.saturating_add(entry.uncompressed_size);
        Ok(())
    })?;
    // Encrypted OOXML files are wrapped in an OLE container, which is not a ZIP,
    // so they never reach here; the OLE check lives in `is_ole_compound_file`.
    Ok(Inspection {
        dimensions: None,
        decompressed_bytes: Some(total),
        protected,
    })
}

/// Whether `bytes` is an OLE compound file, the container used for encrypted
/// Office documents (and legacy .doc/.xls/.ppt).
pub fn is_ole_compound_file(bytes: &[u8]) -> bool {
    bytes.starts_with(OLE_SIGNATURE)
}
