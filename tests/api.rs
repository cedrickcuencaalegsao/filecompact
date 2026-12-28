//! Integration tests for the public API.

use filecompact::{Error, Format, Mode, Options, compress};

// ---------------------------------------------------------------------------
// Fixture builders
// ---------------------------------------------------------------------------

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in bytes {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// A valid 8-bit RGB PNG whose pixel data is stored uncompressed, so it compresses well.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0); // filter: none
        for x in 0..width {
            raw.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 128]);
        }
    }
    // zlib stream made of stored deflate blocks.
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        z.push(u8::from(i + 1 == chunks.len()));
        let len = chunk.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(png_chunk(b"IHDR", &ihdr));
    out.extend(png_chunk(b"IDAT", &z));
    out.extend(png_chunk(b"IEND", &[]));
    out
}

/// PNG header only, claiming the given dimensions.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(png_chunk(b"IHDR", &ihdr));
    out
}

/// Minimal JPEG: SOI, APP0, SOF0 with dimensions, SOS.
fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00]);
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
    out
}

fn webp_container(chunk: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((payload.len() + 12) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(chunk);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn webp_lossy(width: u16, height: u16) -> Vec<u8> {
    let mut p = vec![0x00, 0x00, 0x00, 0x9D, 0x01, 0x2A];
    p.extend_from_slice(&width.to_le_bytes());
    p.extend_from_slice(&height.to_le_bytes());
    webp_container(b"VP8 ", &p)
}

fn webp_lossless(width: u32, height: u32) -> Vec<u8> {
    let bits = (width - 1) | ((height - 1) << 14);
    let mut p = vec![0x2F];
    p.extend_from_slice(&bits.to_le_bytes());
    webp_container(b"VP8L", &p)
}

fn webp_extended(width: u32, height: u32) -> Vec<u8> {
    let mut p = vec![0x10, 0, 0, 0];
    p.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    p.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    webp_container(b"VP8X", &p)
}

struct ZipSpec<'a> {
    name: &'a str,
    uncompressed: u32,
    flags: u16,
}

/// Builds a ZIP with stored (empty) entries and the given declared uncompressed sizes.
fn zip(entries: &[ZipSpec<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let offset = out.len() as u32;
        let name = e.name.as_bytes();
        // local header
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&[0; 4]); // time, date
        out.extend_from_slice(&0u32.to_le_bytes()); // crc
        out.extend_from_slice(&0u32.to_le_bytes()); // compressed size
        out.extend_from_slice(&e.uncompressed.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);

        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&e.flags.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&e.uncompressed.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 6]); // extra, comment, disk
        central.extend_from_slice(&[0; 2]); // internal attrs
        central.extend_from_slice(&[0; 4]); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend(central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn office(main_part: &str) -> Vec<u8> {
    zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 100,
            flags: 0,
        },
        ZipSpec {
            name: "_rels/.rels",
            uncompressed: 50,
            flags: 0,
        },
        ZipSpec {
            name: main_part,
            uncompressed: 200,
            flags: 0,
        },
    ])
}

fn docx() -> Vec<u8> {
    office("word/document.xml")
}

// ---------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------

#[test]
fn detects_every_format_from_contents() {
    let cases: Vec<(Vec<u8>, Format)> = vec![
        (png(2, 2), Format::Png),
        (jpeg(10, 10), Format::Jpeg),
        (webp_lossy(10, 10), Format::Webp),
        (webp_lossless(10, 10), Format::Webp),
        (webp_extended(10, 10), Format::Webp),
        (b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(), Format::Pdf),
        (office("word/document.xml"), Format::Docx),
        (office("xl/workbook.xml"), Format::Xlsx),
        (office("ppt/presentation.xml"), Format::Pptx),
    ];
    for (bytes, format) in cases {
        match compress(&bytes, &Options::default()) {
            Ok(out) => assert_eq!(out.format, format),
            // Detected, but compiled without this format's feature.
            Err(e) => {
                assert!(!format.is_enabled(), "{format} should be detected, got {e}");
                assert_eq!(e, Error::FormatDisabled(format));
            }
        }
    }
}

#[test]
fn rejects_unknown_empty_and_truncated_inputs() {
    let plain_zip = zip(&[ZipSpec {
        name: "readme.txt",
        uncompressed: 1,
        flags: 0,
    }]);
    let cases: Vec<&[u8]> = vec![
        b"",
        b"hello",
        b"\x89PNG",
        b"\x89PNG\r\n",
        b"\xFF\xD8",
        b"RIFF\0\0\0\0WAVE",
        b"%PDF",
        b"PK\x03\x04",
        &plain_zip,
    ];
    for bytes in cases {
        assert_eq!(
            compress(bytes, &Options::default()).unwrap_err(),
            Error::UnsupportedFormat,
            "input {bytes:?}"
        );
    }
}

#[test]
fn truncated_zip_is_not_detected_as_office() {
    let mut d = docx();
    d.truncate(d.len() - 10);
    assert_eq!(
        compress(&d, &Options::default()).unwrap_err(),
        Error::UnsupportedFormat
    );
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

#[test]
fn rejects_input_over_size_limit() {
    let input = png(4, 4);
    let options = Options {
        max_input_bytes: 10,
        ..Default::default()
    };
    assert_eq!(
        compress(&input, &options).unwrap_err(),
        Error::InputTooLarge {
            size: input.len() as u64,
            limit: 10
        }
    );
}

#[test]
fn rejects_zip_declaring_huge_uncompressed_size() {
    let bomb = zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 100,
            flags: 0,
        },
        ZipSpec {
            name: "word/document.xml",
            uncompressed: 0xFFFF_FFFE,
            flags: 0,
        },
    ]);
    let options = Options {
        max_decompressed_bytes: 1024 * 1024,
        ..Default::default()
    };
    match compress(&bomb, &options).unwrap_err() {
        Error::DecompressedSizeTooLarge { size, limit } => {
            assert_eq!(size, 0xFFFF_FFFE + 100);
            assert_eq!(limit, 1024 * 1024);
        }
        other => panic!("expected DecompressedSizeTooLarge, got {other:?}"),
    }
}

#[test]
fn rejects_zip_whose_entries_add_up_over_the_limit() {
    let bomb = zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 600,
            flags: 0,
        },
        ZipSpec {
            name: "xl/workbook.xml",
            uncompressed: 600,
            flags: 0,
        },
    ]);
    let options = Options {
        max_decompressed_bytes: 1000,
        ..Default::default()
    };
    assert!(matches!(
        compress(&bomb, &options).unwrap_err(),
        Error::DecompressedSizeTooLarge { size: 1200, .. }
    ));
}

#[test]
fn rejects_images_over_dimension_limits() {
    let wide = Options {
        max_width: 1000,
        ..Default::default()
    };
    let tall = Options {
        max_height: 1000,
        ..Default::default()
    };
    let pixels = Options {
        max_pixels: 1_000_000,
        ..Default::default()
    };

    let cases: Vec<(Vec<u8>, &Options)> = vec![
        (png_header(5000, 10), &wide),
        (png_header(10, 5000), &tall),
        (png_header(2000, 2000), &pixels),
        (jpeg(5000, 10), &wide),
        (jpeg(10, 5000), &tall),
        (jpeg(2000, 2000), &pixels),
        (webp_lossy(5000, 10), &wide),
        (webp_lossless(10, 5000), &tall),
        (webp_extended(2000, 2000), &pixels),
        (webp_extended(5000, 10), &wide),
        (webp_lossy(10, 5000), &tall),
    ];
    for (image, options) in &cases {
        let err = compress(image, options).unwrap_err();
        assert!(
            matches!(err, Error::ImageDimensionsTooLarge { .. }),
            "expected dimension error, got {err:?}"
        );
    }
}

#[test]
fn rejects_png_whose_decoded_size_exceeds_limit() {
    // 4000x4000 RGBA = 64 MB decoded, within dimension limits.
    let image = png_header(4000, 4000);
    let options = Options {
        max_decompressed_bytes: 1024 * 1024,
        ..Default::default()
    };
    assert!(matches!(
        compress(&image, &options).unwrap_err(),
        Error::DecompressedSizeTooLarge { .. }
    ));
}

#[test]
fn rejects_invalid_options() {
    for quality in [0, 101] {
        let options = Options {
            mode: Mode::Lossy { quality },
            ..Default::default()
        };
        assert!(matches!(
            compress(&png(2, 2), &options).unwrap_err(),
            Error::InvalidOptions(_)
        ));
    }
}

#[test]
fn rejects_corrupt_images() {
    // Valid signature and IHDR claiming a size, but no image data.
    let err = compress(&png_header(4, 4), &Options::default()).unwrap_err();
    if cfg!(feature = "png") {
        assert!(matches!(err, Error::InvalidFile(_)), "got {err:?}");
    }
    let truncated_jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00];
    assert!(matches!(
        compress(&truncated_jpeg, &Options::default()).unwrap_err(),
        Error::InvalidFile(_)
    ));
}

// ---------------------------------------------------------------------------
// Protected documents
// ---------------------------------------------------------------------------

#[test]
fn rejects_signed_and_encrypted_documents() {
    let encrypted_pdf = b"%PDF-1.7\ntrailer\n<< /Encrypt 5 0 R >>\n".to_vec();
    let signed_pdf = b"%PDF-1.7\n<< /Type /Sig /ByteRange [0 1 2 3] >>\n".to_vec();
    let encrypted_office = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1\0\0\0\0".to_vec();
    let encrypted_entry = zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 10,
            flags: 0,
        },
        ZipSpec {
            name: "word/document.xml",
            uncompressed: 10,
            flags: 1,
        },
    ]);
    let signed_docx = zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 10,
            flags: 0,
        },
        ZipSpec {
            name: "word/document.xml",
            uncompressed: 10,
            flags: 0,
        },
        ZipSpec {
            name: "_xmlsignatures/sig1.xml",
            uncompressed: 10,
            flags: 0,
        },
    ]);
    for doc in [
        encrypted_pdf,
        signed_pdf,
        encrypted_office,
        encrypted_entry,
        signed_docx,
    ] {
        assert_eq!(
            compress(&doc, &Options::default()).unwrap_err(),
            Error::SignedOrEncryptedDocument
        );
    }
}

// ---------------------------------------------------------------------------
// Output guarantees
// ---------------------------------------------------------------------------

#[test]
fn output_is_never_larger_than_input_and_keeps_format() {
    let inputs = [
        png(16, 16),
        jpeg(10, 10),
        webp_lossless(10, 10),
        b"%PDF-1.7\n".to_vec(),
        docx(),
        office("xl/workbook.xml"),
        office("ppt/presentation.xml"),
    ];
    for input in inputs {
        let out = match compress(&input, &Options::default()) {
            Ok(out) => out,
            Err(Error::FormatDisabled(_)) => continue,
            Err(e) => panic!("unexpected error {e:?}"),
        };
        assert!(out.data.len() <= input.len());
        assert_eq!(out.original_size, input.len());
        assert_eq!(out.compressed_size, out.data.len());
        if !out.changed {
            assert_eq!(out.data, input);
        }
    }
}

#[cfg(feature = "png")]
#[test]
fn png_is_compressed_losslessly_end_to_end() {
    let input = png(64, 64);
    let out = compress(&input, &Options::default()).unwrap();
    assert_eq!(out.format, Format::Png);
    assert!(out.changed, "stored-block PNG should shrink");
    assert!(out.data.len() < input.len());
    assert!(out.data.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Compressing again never grows the file.
    let again = compress(&out.data, &Options::default()).unwrap();
    assert!(again.data.len() <= out.data.len());
}

#[cfg(not(feature = "png"))]
#[test]
fn png_reports_disabled_feature() {
    assert_eq!(
        compress(&png(4, 4), &Options::default()).unwrap_err(),
        Error::FormatDisabled(Format::Png)
    );
}

// ---------------------------------------------------------------------------
// Public API ergonomics (README example)
// ---------------------------------------------------------------------------

#[test]
fn readme_style_usage_compiles() {
    fn run(input: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let output = compress(input, &Options::default())?;
        let _lossy = Options {
            mode: Mode::Lossy { quality: 75 },
            ..Default::default()
        };
        Ok(output.data)
    }
    if cfg!(feature = "png") {
        assert!(!run(&png(8, 8)).unwrap().is_empty());
    } else {
        assert_eq!(
            run(&png(8, 8))
                .unwrap_err()
                .downcast::<Error>()
                .unwrap()
                .as_ref(),
            &Error::FormatDisabled(Format::Png)
        );
    }

    // Errors work as std errors.
    let err: Box<dyn std::error::Error> =
        compress(b"nope", &Options::default()).unwrap_err().into();
    assert_eq!(err.to_string(), "unsupported file format");
}

// ---------------------------------------------------------------------------
// Milestone 2: images
// ---------------------------------------------------------------------------

#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
fn lossy(quality: u8) -> Options {
    Options {
        mode: Mode::Lossy { quality },
        ..Default::default()
    }
}

#[cfg(feature = "jpeg")]
/// Walks JPEG marker segments before the first scan.
#[cfg(feature = "jpeg")]
fn jpeg_segments(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 2;
    while pos + 1 < bytes.len() {
        assert_eq!(bytes[pos], 0xFF);
        while bytes[pos] == 0xFF {
            pos += 1;
        }
        let marker = bytes[pos];
        pos += 1;
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            continue;
        }
        if matches!(marker, 0xD9 | 0xDA) {
            break;
        }
        let len = usize::from(u16::from_be_bytes([bytes[pos], bytes[pos + 1]]));
        out.push((marker, bytes[pos + 2..pos + len].to_vec()));
        pos += len;
    }
    out
}

#[cfg(feature = "jpeg")]
fn jpeg_exif(bytes: &[u8]) -> Option<Vec<u8>> {
    jpeg_segments(bytes)
        .into_iter()
        .find(|(m, d)| *m == 0xE1 && d.starts_with(b"Exif\0\0"))
        .map(|(_, d)| d)
}

#[cfg(feature = "jpeg")]
fn jpeg_icc(bytes: &[u8]) -> Option<Vec<u8>> {
    jpeg_segments(bytes)
        .into_iter()
        .find(|(m, d)| *m == 0xE2 && d.starts_with(b"ICC_PROFILE\0"))
        .map(|(_, d)| d)
}

/// EXIF orientation from a TIFF-formatted EXIF payload (after `Exif\0\0`).
#[cfg(feature = "jpeg")]
fn exif_orientation(exif: &[u8]) -> Option<u16> {
    let tiff = &exif[6..];
    let le = &tiff[..2] == b"II";
    let u16_at = |at: usize| {
        let b = [tiff[at], tiff[at + 1]];
        if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    };
    let u32_at = |at: usize| {
        let b = [tiff[at], tiff[at + 1], tiff[at + 2], tiff[at + 3]];
        if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    let ifd = u32_at(4) as usize;
    let count = usize::from(u16_at(ifd));
    (0..count).find_map(|i| {
        let entry = ifd + 2 + i * 12;
        (u16_at(entry) == 0x0112).then(|| u16_at(entry + 8))
    })
}

#[cfg(feature = "png")]
fn png_color_type(bytes: &[u8]) -> u8 {
    bytes[25]
}

#[cfg(feature = "png")]
#[test]
fn png_lossy_reduces_colors_and_beats_lossless() {
    for input in [
        include_bytes!("fixtures/photo.png").as_slice(),
        include_bytes!("fixtures/alpha.png").as_slice(),
    ] {
        let lossless = compress(input, &Options::default()).unwrap();
        let lossy_out = compress(input, &lossy(60)).unwrap();
        assert_eq!(lossy_out.format, Format::Png);
        assert!(lossy_out.data.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(lossy_out.data.len() <= input.len());
        assert!(
            lossy_out.data.len() <= lossless.data.len(),
            "lossy {} > lossless {}",
            lossy_out.data.len(),
            lossless.data.len()
        );
        assert!(
            lossy_out.data.len() < lossless.data.len(),
            "colorful PNG should shrink more with lossy color reduction"
        );
        // Output is a paletted (indexed) PNG.
        assert_eq!(png_color_type(&lossy_out.data), 3);

        // Lower quality gives a smaller or equal file.
        let low = compress(input, &lossy(10)).unwrap();
        let high = compress(input, &lossy(95)).unwrap();
        assert!(low.data.len() <= high.data.len());
        assert!(high.data.len() <= input.len());
    }
}

#[cfg(feature = "png")]
#[test]
fn png_lossy_output_is_decodable_and_never_larger() {
    let input = png(32, 32);
    let out = compress(&input, &lossy(50)).unwrap();
    assert!(out.data.len() <= input.len());
    assert!(out.data.starts_with(b"\x89PNG\r\n\x1a\n"));
    // Compressing the result again stays valid and never grows.
    let again = compress(&out.data, &lossy(50)).unwrap();
    assert!(again.data.len() <= out.data.len());
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_lossless_shrinks_and_keeps_exif_and_icc() {
    let input = include_bytes!("fixtures/meta.jpg").as_slice();
    assert_eq!(exif_orientation(&jpeg_exif(input).unwrap()), Some(6));
    let out = compress(input, &Options::default()).unwrap();
    assert_eq!(out.format, Format::Jpeg);
    assert!(out.data.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(
        out.changed,
        "baseline JPEG with default Huffman tables should shrink"
    );
    assert!(out.data.len() < input.len());
    assert_eq!(
        jpeg_exif(&out.data),
        jpeg_exif(input),
        "EXIF must be preserved"
    );
    assert_eq!(exif_orientation(&jpeg_exif(&out.data).unwrap()), Some(6));
    assert_eq!(
        jpeg_icc(&out.data),
        jpeg_icc(input),
        "ICC profile must be preserved"
    );

    let again = compress(&out.data, &Options::default()).unwrap();
    assert!(again.data.len() <= out.data.len());
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_lossy_quality_shrinks_and_keeps_exif_and_icc() {
    let input = include_bytes!("fixtures/meta.jpg").as_slice();
    let lossless = compress(input, &Options::default()).unwrap();
    let mut previous = input.len();
    for quality in [90, 60, 30, 5] {
        let out = compress(input, &lossy(quality)).unwrap();
        assert_eq!(out.format, Format::Jpeg);
        assert!(out.data.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(out.data.ends_with(&[0xFF, 0xD9]));
        assert!(out.data.len() <= input.len());
        assert!(out.data.len() <= lossless.data.len());
        assert!(
            out.data.len() <= previous,
            "quality {quality}: {} > previous {previous}",
            out.data.len()
        );
        previous = out.data.len();
        assert_eq!(
            jpeg_exif(&out.data),
            jpeg_exif(input),
            "EXIF must be preserved"
        );
        assert_eq!(exif_orientation(&jpeg_exif(&out.data).unwrap()), Some(6));
        assert_eq!(
            jpeg_icc(&out.data),
            jpeg_icc(input),
            "ICC profile must be preserved"
        );
    }
    let low = compress(input, &lossy(5)).unwrap();
    assert!(low.data.len() < lossless.data.len());
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_without_metadata_stays_valid() {
    let input = include_bytes!("fixtures/photo.jpg").as_slice();
    for options in [Options::default(), lossy(50)] {
        let out = compress(input, &options).unwrap();
        assert!(out.data.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(out.data.len() <= input.len());
        // Whatever metadata the input carries is carried over unchanged.
        assert_eq!(jpeg_exif(&out.data), jpeg_exif(input));
        assert_eq!(jpeg_icc(&out.data), jpeg_icc(input));
    }
}

#[cfg(feature = "webp")]
#[test]
fn webp_lossless_and_lossy() {
    for input in [
        include_bytes!("fixtures/lossy.webp").as_slice(),
        include_bytes!("fixtures/lossless.webp").as_slice(),
    ] {
        let lossless = compress(input, &Options::default()).unwrap();
        assert_eq!(lossless.format, Format::Webp);
        assert_eq!(&lossless.data[..4], b"RIFF");
        assert_eq!(&lossless.data[8..12], b"WEBP");
        assert!(lossless.data.len() <= input.len());

        let high = compress(input, &lossy(80)).unwrap();
        let low = compress(input, &lossy(10)).unwrap();
        for out in [&high, &low] {
            assert_eq!(out.format, Format::Webp);
            assert_eq!(&out.data[..4], b"RIFF");
            assert_eq!(&out.data[8..12], b"WEBP");
            assert!(out.data.len() <= input.len());
        }
        assert!(low.data.len() <= high.data.len());
    }

    // A large lossless WebP shrinks substantially in lossy mode.
    let input = include_bytes!("fixtures/lossless.webp").as_slice();
    let low = compress(input, &lossy(40)).unwrap();
    assert!(low.changed);
    assert!(low.data.len() < input.len() / 2);

    // Lossy re-encoding at a lower quality shrinks a lossy WebP.
    let input = include_bytes!("fixtures/lossy.webp").as_slice();
    let low = compress(input, &lossy(20)).unwrap();
    assert!(low.changed);
    assert!(low.data.len() < input.len());
}

#[cfg(not(feature = "jpeg"))]
#[test]
fn jpeg_reports_disabled_feature() {
    assert_eq!(
        compress(include_bytes!("fixtures/photo.jpg"), &Options::default()).unwrap_err(),
        Error::FormatDisabled(Format::Jpeg)
    );
}

#[cfg(not(feature = "webp"))]
#[test]
fn webp_reports_disabled_feature() {
    assert_eq!(
        compress(include_bytes!("fixtures/lossy.webp"), &Options::default()).unwrap_err(),
        Error::FormatDisabled(Format::Webp)
    );
}

// ---------------------------------------------------------------------------
// Milestone 3: Office documents
// ---------------------------------------------------------------------------

/// Builds a ZIP archive with stored (uncompressed) entries and correct CRCs.
/// Each entry is (name, data, general-purpose flags).
fn stored_zip_flagged(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data, flags) in entries {
        let offset = out.len() as u32;
        let name = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;

        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&[0; 4]); // time, date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 6]); // extra, comment, disk
        central.extend_from_slice(&[0; 2]); // internal attrs
        central.extend_from_slice(&[0; 4]); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend(central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let flagged: Vec<(&str, &[u8], u16)> = entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice(), 0))
        .collect();
    stored_zip_flagged(&flagged)
}

const FIXTURE_PNG: &[u8] = include_bytes!("fixtures/photo.png");
const FIXTURE_JPG: &[u8] = include_bytes!("fixtures/photo.jpg");

/// (format, main part, media directory) for each Office format.
const OFFICE_KINDS: [(Format, &str, &str); 3] = [
    (Format::Docx, "word/document.xml", "word/media/"),
    (Format::Xlsx, "xl/workbook.xml", "xl/media/"),
    (Format::Pptx, "ppt/presentation.xml", "ppt/media/"),
];

fn entry(name: &str, data: &[u8]) -> (String, Vec<u8>) {
    (name.to_owned(), data.to_vec())
}

/// A minimal OOXML package with an embedded PNG and JPEG, plus extra entries.
fn office_parts(
    main_part: &str,
    media_dir: &str,
    extra: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    let (dir, file) = main_part.rsplit_once('/').unwrap();
    let mut parts = vec![
        entry(
            "[Content_Types].xml",
            b"<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/></Types>",
        ),
        entry(
            "_rels/.rels",
            b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>",
        ),
        entry(main_part, b"<?xml version=\"1.0\"?><root>filecompact office fixture</root>"),
        entry(&format!("{dir}/_rels/{file}.rels"), b"<?xml version=\"1.0\"?><Relationships/>"),
        entry(&format!("{media_dir}image1.png"), FIXTURE_PNG),
        entry(&format!("{media_dir}image2.jpeg"), FIXTURE_JPG),
    ];
    parts.extend_from_slice(extra);
    parts
}

fn office_with_images(main_part: &str, media_dir: &str, extra: &[(String, Vec<u8>)]) -> Vec<u8> {
    stored_zip(&office_parts(main_part, media_dir, extra))
}

#[cfg(feature = "office")]
/// Reads every entry of a ZIP archive as (name, decompressed bytes), checking CRCs.
fn read_zip_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("valid ZIP");
    (0..archive.len())
        .map(|i| {
            let mut e = archive.by_index(i).expect("readable entry");
            let name = e.name().expect("utf-8 name").into_owned();
            let mut data = Vec::new();
            e.read_to_end(&mut data).expect("entry CRC ok");
            (name, data)
        })
        .collect()
}

#[cfg(feature = "office")]
#[test]
fn office_lossless_and_lossy_shrink_embedded_images_in_place() {
    for (format, main_part, media_dir) in OFFICE_KINDS {
        let input = office_with_images(main_part, media_dir, &[]);
        let before = read_zip_entries(&input);
        assert_eq!(before.len(), 6);
        for mode in [Mode::Lossless, Mode::Lossy { quality: 60 }] {
            let out = compress(
                &input,
                &Options {
                    mode,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(out.format, format, "{format:?} {mode:?}");
            assert!(out.changed, "{format:?} {mode:?} should shrink");
            assert!(out.data.len() < input.len(), "{format:?} {mode:?}");
            assert_eq!(out.compressed_size, out.data.len());
            assert_eq!(out.original_size, input.len());

            let after = read_zip_entries(&out.data);
            let names_before: Vec<_> = before.iter().map(|(n, _)| n.clone()).collect();
            let names_after: Vec<_> = after.iter().map(|(n, _)| n.clone()).collect();
            assert_eq!(names_before, names_after, "entry names and order preserved");

            let png_name = format!("{media_dir}image1.png");
            let jpg_name = format!("{media_dir}image2.jpeg");
            for ((name, old), (_, new)) in before.iter().zip(after.iter()) {
                if *name == png_name {
                    assert!(new.len() < old.len(), "{name} should be smaller");
                    assert!(new.starts_with(b"\x89PNG\r\n\x1a\n"), "{name} stays PNG");
                } else if *name == jpg_name {
                    assert!(new.len() < old.len(), "{name} should be smaller");
                    assert!(new.starts_with(b"\xff\xd8"), "{name} stays JPEG");
                } else {
                    assert_eq!(old, new, "non-image part {name} must be preserved");
                }
            }

            // Compressing the output again never grows it and keeps the format.
            let again = compress(&out.data, &Options::default()).unwrap();
            assert!(again.data.len() <= out.data.len());
            assert_eq!(again.format, format);
        }
    }
}

#[cfg(feature = "office")]
#[test]
fn office_without_compressible_media_is_returned_unchanged() {
    for (format, main_part, _) in OFFICE_KINDS {
        let input = stored_zip(&[
            entry("[Content_Types].xml", b"<Types/>"),
            entry(main_part, b"<root/>"),
        ]);
        let out = compress(&input, &Options::default()).unwrap();
        assert_eq!(out.format, format);
        assert!(!out.changed);
        assert_eq!(out.data, input);
    }
}

#[cfg(feature = "office")]
#[test]
fn office_rejects_signed_and_encrypted_packages() {
    for (_, main_part, media_dir) in OFFICE_KINDS {
        let signed = office_with_images(
            main_part,
            media_dir,
            &[entry("_xmlsignatures/sig1.xml", b"<Signature/>")],
        );
        assert_eq!(
            compress(&signed, &Options::default()).unwrap_err(),
            Error::SignedOrEncryptedDocument
        );

        let mut parts = office_parts(main_part, media_dir, &[]);
        let mut flagged: Vec<(&str, &[u8], u16)> = parts
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice(), 0))
            .collect();
        // Mark the embedded PNG entry as encrypted (general purpose bit 0).
        let png_index = flagged
            .iter()
            .position(|(n, _, _)| n.starts_with(media_dir))
            .unwrap();
        flagged[png_index].2 = 1;
        let encrypted = stored_zip_flagged(&flagged);
        parts.clear();
        assert_eq!(
            compress(&encrypted, &Options::default()).unwrap_err(),
            Error::SignedOrEncryptedDocument
        );
    }
    let ole = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1\0\0\0\0".to_vec();
    assert_eq!(
        compress(&ole, &Options::default()).unwrap_err(),
        Error::SignedOrEncryptedDocument
    );
}

#[cfg(feature = "office")]
#[test]
fn office_rejects_path_traversal_and_unsafe_entry_names() {
    for (_, main_part, media_dir) in OFFICE_KINDS {
        for bad in [
            "../evil.png",
            "word/../../evil.xml",
            "/etc/passwd",
            "word\\media\\image1.png",
            "C:/temp/a.xml",
        ] {
            let input = office_with_images(main_part, media_dir, &[entry(bad, b"payload")]);
            match compress(&input, &Options::default()) {
                Err(Error::InvalidFile(_)) => {}
                other => panic!("{bad:?} in {main_part}: expected InvalidFile, got {other:?}"),
            }
        }
    }
}

#[cfg(feature = "office")]
#[test]
fn office_rejects_duplicate_entry_names() {
    for (_, main_part, media_dir) in OFFICE_KINDS {
        let dup = entry(&format!("{media_dir}image1.png"), FIXTURE_PNG);
        let input = office_with_images(main_part, media_dir, &[dup]);
        match compress(&input, &Options::default()) {
            Err(Error::InvalidFile(msg)) => assert!(msg.contains("duplicate"), "{msg}"),
            other => panic!("expected duplicate rejection, got {other:?}"),
        }
    }
}

#[cfg(feature = "office")]
#[test]
fn office_enforces_decompressed_size_limit() {
    for (_, main_part, media_dir) in OFFICE_KINDS {
        let input = office_with_images(main_part, media_dir, &[]);
        let total: u64 = read_zip_entries(&input)
            .iter()
            .map(|(_, d)| d.len() as u64)
            .sum();
        let options = Options {
            max_decompressed_bytes: total - 1,
            ..Default::default()
        };
        match compress(&input, &options) {
            Err(Error::DecompressedSizeTooLarge { size, limit }) => {
                assert_eq!(size, total);
                assert_eq!(limit, total - 1);
            }
            other => panic!("expected DecompressedSizeTooLarge, got {other:?}"),
        }
        let ok = Options {
            max_decompressed_bytes: total,
            ..Default::default()
        };
        assert!(compress(&input, &ok).unwrap().changed);
    }
}

#[cfg(feature = "office")]
#[test]
fn office_rejects_zip_bomb_with_declared_huge_size() {
    let bomb = zip(&[
        ZipSpec {
            name: "[Content_Types].xml",
            uncompressed: 10,
            flags: 0,
        },
        ZipSpec {
            name: "ppt/presentation.xml",
            uncompressed: 10,
            flags: 0,
        },
        ZipSpec {
            name: "ppt/media/image1.png",
            uncompressed: 0xFFFF_FFF0,
            flags: 0,
        },
    ]);
    assert!(matches!(
        compress(&bomb, &Options::default()).unwrap_err(),
        Error::DecompressedSizeTooLarge { .. }
    ));
}

#[cfg(not(feature = "office"))]
#[test]
fn office_reports_disabled_feature() {
    for (format, main_part, media_dir) in OFFICE_KINDS {
        let input = office_with_images(main_part, media_dir, &[]);
        assert_eq!(
            compress(&input, &Options::default()).unwrap_err(),
            Error::FormatDisabled(format)
        );
    }
}

// ---------------------------------------------------------------------------
// PDF (Milestone 4)
// ---------------------------------------------------------------------------

#[cfg(feature = "pdf")]
fn pdf_fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/{name}")).unwrap()
}

#[cfg(feature = "pdf")]
fn lossy_pdf(quality: u8) -> Options {
    Options {
        mode: Mode::Lossy { quality },
        ..Default::default()
    }
}

/// Image XObjects of the first page as (width, height, has soft mask).
#[cfg(feature = "pdf")]
fn pdf_images(bytes: &[u8]) -> Vec<(i64, i64, bool)> {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let mut out = Vec::new();
    for object in doc.objects.values() {
        if let lopdf::Object::Stream(stream) = object
            && matches!(stream.dict.get(b"Subtype"), Ok(lopdf::Object::Name(n)) if n == b"Image")
            && !matches!(stream.dict.get(b"ColorSpace"), Ok(lopdf::Object::Name(n)) if n == b"DeviceGray")
        {
            out.push((
                stream.dict.get(b"Width").unwrap().as_i64().unwrap(),
                stream.dict.get(b"Height").unwrap().as_i64().unwrap(),
                stream.dict.has(b"SMask"),
            ));
        }
    }
    out
}

#[cfg(feature = "pdf")]
fn pdf_object_count(bytes: &[u8]) -> usize {
    lopdf::Document::load_mem(bytes).unwrap().objects.len()
}

#[cfg(feature = "pdf")]
fn pdf_text(bytes: &[u8]) -> String {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    doc.extract_text(&pages).unwrap()
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_lossless_recompresses_streams_and_keeps_content() {
    let input = pdf_fixture("plain.pdf");
    let out = compress(&input, &Options::default()).unwrap();
    assert_eq!(out.format, Format::Pdf);
    assert!(out.changed, "uncompressed content stream should shrink");
    assert!(out.data.len() < input.len());
    assert!(out.data.starts_with(b"%PDF-"));
    assert_eq!(pdf_text(&out.data), pdf_text(&input));
    assert!(pdf_text(&out.data).contains("Line 0 of repeated text"));

    // Compressing again never grows the file.
    let again = compress(&out.data, &Options::default()).unwrap();
    assert!(again.data.len() <= out.data.len());
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_removes_unused_objects() {
    let input = pdf_fixture("unused.pdf");
    let plain = pdf_fixture("plain.pdf");
    let out = compress(&input, &Options::default()).unwrap();
    assert!(out.changed);
    assert!(pdf_object_count(&out.data) < pdf_object_count(&input));
    // The unused objects held most of the file.
    assert!(out.data.len() < input.len() / 4);
    assert!(out.data.len() <= plain.len());
    assert!(!out.data.windows(4).any(|w| w == b"Junk"));
    assert_eq!(pdf_text(&out.data), pdf_text(&input));
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_rejects_signed_and_encrypted_files() {
    for name in ["signed.pdf", "signed_objstm.pdf", "encrypted.pdf"] {
        let input = pdf_fixture(name);
        for options in [Options::default(), lossy_pdf(50)] {
            assert_eq!(
                compress(&input, &options).unwrap_err(),
                Error::SignedOrEncryptedDocument,
                "{name}"
            );
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_lossless_keeps_image_dimensions() {
    for name in [
        "jpeg_image.pdf",
        "raw_image.pdf",
        "masked_image.pdf",
        "indexed_image.pdf",
    ] {
        let input = pdf_fixture(name);
        let out = compress(&input, &Options::default()).unwrap();
        assert_eq!(out.format, Format::Pdf);
        assert!(out.data.len() <= input.len());
        assert_eq!(pdf_images(&out.data), pdf_images(&input), "{name}");
        assert_eq!(pdf_text(&out.data), pdf_text(&input), "{name}");
    }
    // The uncompressed raw image stream gets FlateDecode.
    let raw = pdf_fixture("raw_image.pdf");
    let out = compress(&raw, &Options::default()).unwrap();
    assert!(out.changed);
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_lossy_downsamples_supported_images() {
    for (name, original) in [
        ("jpeg_image.pdf", (800, 600)),
        ("raw_image.pdf", (400, 300)),
    ] {
        let input = pdf_fixture(name);
        let lossless = compress(&input, &Options::default()).unwrap();
        let lossy = compress(&input, &lossy_pdf(40)).unwrap();
        assert_eq!(lossy.format, Format::Pdf);
        assert!(lossy.data.starts_with(b"%PDF-"));
        assert!(lossy.data.len() < lossless.data.len(), "{name}");
        let images = pdf_images(&lossy.data);
        assert_eq!(images.len(), 1, "{name}");
        let (w, h, _) = images[0];
        assert!(w < original.0 && h < original.1, "{name}: {w}x{h}");
        // Aspect ratio is kept.
        assert_eq!(w * original.1, h * original.0, "{name}: {w}x{h}");
        assert_eq!(pdf_text(&lossy.data), pdf_text(&input), "{name}");
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_lossy_skips_masked_and_indexed_images() {
    for name in ["masked_image.pdf", "indexed_image.pdf"] {
        let input = pdf_fixture(name);
        let lossless = compress(&input, &Options::default()).unwrap();
        let lossy = compress(&input, &lossy_pdf(20)).unwrap();
        assert_eq!(pdf_images(&lossy.data), pdf_images(&input), "{name}");
        assert_eq!(lossy.data, lossless.data, "{name}");
    }
    let masked = compress(&pdf_fixture("masked_image.pdf"), &lossy_pdf(20)).unwrap();
    assert!(pdf_images(&masked.data)[0].2, "soft mask kept");
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_output_is_never_larger_and_stays_pdf() {
    for name in [
        "plain.pdf",
        "unused.pdf",
        "jpeg_image.pdf",
        "raw_image.pdf",
        "masked_image.pdf",
        "indexed_image.pdf",
    ] {
        let input = pdf_fixture(name);
        for options in [Options::default(), lossy_pdf(10), lossy_pdf(95)] {
            let out = compress(&input, &options).unwrap();
            assert_eq!(out.format, Format::Pdf);
            assert!(out.data.len() <= input.len(), "{name}");
            assert!(out.data.starts_with(b"%PDF-"), "{name}");
            lopdf::Document::load_mem(&out.data).unwrap();
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_malformed_files_do_not_panic() {
    let good = pdf_fixture("jpeg_image.pdf");
    let mut cases: Vec<Vec<u8>> = vec![
        b"%PDF-1.7\n".to_vec(),
        b"%PDF-1.4\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n".to_vec(),
        b"%PDF-".to_vec(),
    ];
    for cut in [10, 100, good.len() / 2, good.len() - 20] {
        cases.push(good[..cut].to_vec());
    }
    let mut corrupt = good.clone();
    for i in (0..corrupt.len()).step_by(97) {
        corrupt[i] ^= 0xFF;
    }
    cases.push(corrupt);
    for case in cases {
        for options in [Options::default(), lossy_pdf(50)] {
            if let Ok(out) = compress(&case, &options) {
                assert!(out.data.len() <= case.len());
                assert_eq!(out.format, Format::Pdf);
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_enforces_decompressed_size_and_dimension_limits() {
    let input = pdf_fixture("raw_image.pdf");
    let options = Options {
        max_decompressed_bytes: 10_000,
        ..Default::default()
    };
    assert!(matches!(
        compress(&input, &options).unwrap_err(),
        Error::DecompressedSizeTooLarge { .. }
    ));

    let options = Options {
        max_width: 100,
        ..Default::default()
    };
    assert!(matches!(
        compress(&input, &options).unwrap_err(),
        Error::ImageDimensionsTooLarge { .. }
    ));
}

#[cfg(not(feature = "pdf"))]
#[test]
fn pdf_reports_disabled_feature() {
    let input = std::fs::read("tests/fixtures/plain.pdf").unwrap();
    assert_eq!(
        compress(&input, &Options::default()).unwrap_err(),
        Error::FormatDisabled(Format::Pdf)
    );
}
