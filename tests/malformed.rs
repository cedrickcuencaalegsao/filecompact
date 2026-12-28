//! Real-world, malformed, and deterministic mutation-fuzzing tests across all 7 formats.

use std::io::Write;

use filecompact::{Error, Format, Mode, Options, compress};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

fn bounded_options(mode: Mode) -> Options {
    Options {
        mode,
        max_input_bytes: 2 * 1024 * 1024,
        max_decompressed_bytes: 16 * 1024 * 1024,
        max_width: 4096,
        max_height: 4096,
        max_pixels: 4_000_000,
    }
}

fn check_no_panic_and_invariants(input: &[u8], options: &Options, expected_format: Option<Format>) {
    if let Ok(out) = compress(input, options) {
        assert!(
            out.data.len() <= input.len(),
            "output ({}) exceeded input ({}) for {:?}",
            out.data.len(),
            input.len(),
            out.format
        );
        assert_eq!(out.compressed_size, out.data.len());
        assert_eq!(out.original_size, input.len());
        assert_eq!(out.changed, out.compressed_size < out.original_size);
        if let Some(fmt) = expected_format {
            assert_eq!(out.format, fmt);
        }
    }
}

fn build_zip(entries: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        for (name, data, method) in entries {
            let opts = SimpleFileOptions::default().compression_method(*method);
            writer.start_file(*name, opts).expect("start zip entry");
            writer.write_all(data).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    buf.into_inner()
}

fn realistic_docx() -> Vec<u8> {
    let png = include_bytes!("fixtures/photo.png");
    let jpg = include_bytes!("fixtures/meta.jpg");
    let content_types = br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
    let rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
    let doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:body></w:document>"#,
        "Quarterly report summary. ".repeat(40)
    );
    let styles_xml = br#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;
    build_zip(&[
        (
            "[Content_Types].xml",
            content_types,
            CompressionMethod::Stored,
        ),
        ("_rels/.rels", rels, CompressionMethod::Stored),
        (
            "word/document.xml",
            doc_xml.as_bytes(),
            CompressionMethod::Stored,
        ),
        ("word/styles.xml", styles_xml, CompressionMethod::Deflated),
        ("word/media/image1.png", png, CompressionMethod::Stored),
        ("word/media/image2.jpg", jpg, CompressionMethod::Stored),
    ])
}

fn realistic_xlsx() -> Vec<u8> {
    let png = include_bytes!("fixtures/alpha.png");
    let jpg = include_bytes!("fixtures/photo.jpg");
    let content_types = br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
</Types>"#;
    let workbook = br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#;
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{}</sheetData></worksheet>"#,
        r#"<row><c t="inlineStr"><is><t>12345.67</t></is></c></row>"#.repeat(50)
    );
    build_zip(&[
        (
            "[Content_Types].xml",
            content_types,
            CompressionMethod::Stored,
        ),
        ("xl/workbook.xml", workbook, CompressionMethod::Stored),
        (
            "xl/worksheets/sheet1.xml",
            sheet.as_bytes(),
            CompressionMethod::Stored,
        ),
        ("xl/media/chart.png", png, CompressionMethod::Stored),
        ("xl/media/photo.jpg", jpg, CompressionMethod::Stored),
    ])
}

fn realistic_pptx() -> Vec<u8> {
    let png = include_bytes!("fixtures/photo.png");
    let jpg = include_bytes!("fixtures/photo.jpg");
    let content_types = br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
</Types>"#;
    let pres = br#"<?xml version="1.0" encoding="UTF-8"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"/>"#;
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree>{}</p:spTree></p:cSld></p:sld>"#,
        "<p:sp><p:txBody><a:p><a:r><a:t>Slide bullet item</a:t></a:r></a:p></p:txBody></p:sp>"
            .repeat(30)
    );
    build_zip(&[
        (
            "[Content_Types].xml",
            content_types,
            CompressionMethod::Stored,
        ),
        ("ppt/presentation.xml", pres, CompressionMethod::Stored),
        (
            "ppt/slides/slide1.xml",
            slide.as_bytes(),
            CompressionMethod::Stored,
        ),
        ("ppt/media/slide_img.png", png, CompressionMethod::Stored),
        ("ppt/media/bg.jpg", jpg, CompressionMethod::Stored),
    ])
}

fn all_real_world_fixtures() -> Vec<(Format, &'static str, Vec<u8>)> {
    vec![
        (
            Format::Png,
            "photo.png",
            include_bytes!("fixtures/photo.png").to_vec(),
        ),
        (
            Format::Png,
            "alpha.png",
            include_bytes!("fixtures/alpha.png").to_vec(),
        ),
        (
            Format::Jpeg,
            "photo.jpg",
            include_bytes!("fixtures/photo.jpg").to_vec(),
        ),
        (
            Format::Jpeg,
            "meta.jpg",
            include_bytes!("fixtures/meta.jpg").to_vec(),
        ),
        (
            Format::Webp,
            "lossless.webp",
            include_bytes!("fixtures/lossless.webp").to_vec(),
        ),
        (
            Format::Webp,
            "lossy.webp",
            include_bytes!("fixtures/lossy.webp").to_vec(),
        ),
        (
            Format::Pdf,
            "plain.pdf",
            include_bytes!("fixtures/plain.pdf").to_vec(),
        ),
        (
            Format::Pdf,
            "unused.pdf",
            include_bytes!("fixtures/unused.pdf").to_vec(),
        ),
        (
            Format::Pdf,
            "jpeg_image.pdf",
            include_bytes!("fixtures/jpeg_image.pdf").to_vec(),
        ),
        (
            Format::Pdf,
            "raw_image.pdf",
            include_bytes!("fixtures/raw_image.pdf").to_vec(),
        ),
        (
            Format::Pdf,
            "indexed_image.pdf",
            include_bytes!("fixtures/indexed_image.pdf").to_vec(),
        ),
        (
            Format::Pdf,
            "masked_image.pdf",
            include_bytes!("fixtures/masked_image.pdf").to_vec(),
        ),
        (Format::Docx, "realistic.docx", realistic_docx()),
        (Format::Xlsx, "realistic.xlsx", realistic_xlsx()),
        (Format::Pptx, "realistic.pptx", realistic_pptx()),
    ]
}

#[test]
fn real_world_files_all_seven_formats() {
    let modes = [Mode::Lossless, Mode::Lossy { quality: 60 }];
    for (expected_format, name, bytes) in all_real_world_fixtures() {
        for mode in modes {
            let res = compress(&bytes, &bounded_options(mode));
            if expected_format.is_enabled() {
                let out = res
                    .unwrap_or_else(|e| panic!("{name} ({expected_format}, {mode:?}) failed: {e}"));
                assert_eq!(out.format, expected_format, "format mismatch on {name}");
                assert!(out.data.len() <= bytes.len(), "grew on {name} ({mode:?})");
                assert_eq!(out.compressed_size, out.data.len());
                assert_eq!(out.original_size, bytes.len());
                assert_eq!(out.changed, out.compressed_size < out.original_size);
            } else {
                assert_eq!(res, Err(Error::FormatDisabled(expected_format)));
            }
        }
    }
}

#[test]
fn empty_and_tiny_inputs_do_not_panic() {
    let modes = [Mode::Lossless, Mode::Lossy { quality: 60 }];
    for len in 0..=16 {
        let zeros = vec![0u8; len];
        let ones = vec![0xFFu8; len];
        for mode in modes {
            let opts = bounded_options(mode);
            assert_eq!(compress(&zeros, &opts), Err(Error::UnsupportedFormat));
            assert_eq!(compress(&ones, &opts), Err(Error::UnsupportedFormat));
        }
    }
}

#[test]
fn truncated_prefixes_of_all_formats_never_panic() {
    let modes = [Mode::Lossless, Mode::Lossy { quality: 60 }];
    for (format, _name, bytes) in all_real_world_fixtures() {
        let mut cut_points: Vec<usize> = (0..=64.min(bytes.len())).collect();
        for frac in [bytes.len() / 4, bytes.len() / 2, (bytes.len() * 3) / 4] {
            cut_points.push(frac);
        }
        for tail in [1usize, 2, 4, 8, 16] {
            if bytes.len() > tail {
                cut_points.push(bytes.len() - tail);
            }
        }
        cut_points.sort_unstable();
        cut_points.dedup();

        for cut in cut_points {
            let slice = &bytes[..cut];
            for mode in modes {
                check_no_panic_and_invariants(slice, &bounded_options(mode), None);
            }
        }
        let _ = format;
    }
}

#[test]
fn malformed_headers_and_targeted_corruptions_never_panic() {
    let mut cases: Vec<Vec<u8>> = vec![
        // Magic headers only
        b"\x89PNG\r\n\x1a\n".to_vec(),
        b"\xff\xd8\xff".to_vec(),
        b"\xff\xd8\xff\xd9".to_vec(),
        b"RIFF\x00\x00\x00\x00WEBP".to_vec(),
        b"%PDF-1.7\n".to_vec(),
        b"PK\x03\x04".to_vec(),
        // PNG with zero dimensions in IHDR
        [
            &b"\x89PNG\r\n\x1a\n"[..],
            &[0, 0, 0, 13],
            b"IHDR",
            &[0, 0, 0, 0, 0, 0, 0, 0, 8, 2, 0, 0, 0],
            &[0, 0, 0, 0],
        ]
        .concat(),
        // PNG with u32::MAX dimensions in IHDR
        [
            &b"\x89PNG\r\n\x1a\n"[..],
            &[0, 0, 0, 13],
            b"IHDR",
            &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 8, 2, 0, 0, 0],
            &[0, 0, 0, 0],
        ]
        .concat(),
        // JPEG with truncated SOF0 and garbage markers
        b"\xff\xd8\xff\xc0\x00\x11\x08\x00\x10\x00".to_vec(),
        b"\xff\xd8\xff\xe1\xff\xffEXIF_GARBAGE".to_vec(),
        // WebP with bogus VP8/VP8L/VP8X chunks
        b"RIFF\x20\x00\x00\x00WEBPVP8 \xff\xff\xff\xff\x00\x01\x02\x03".to_vec(),
        b"RIFF\x20\x00\x00\x00WEBPVP8L\x10\x00\x00\x00\x2f\x00\x00\x00\x00".to_vec(),
        b"RIFF\x20\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff"
            .to_vec(),
        // Corrupt PDFs: bad xref, bogus filter chain, deeply nested arrays
        b"%PDF-1.7\n1 0 obj\n<< /Length 999 /Filter [/FlateDecode /ASCII85Decode] >>\nstream\nnot-zlib\nendstream\nendobj\nxref\n0 2\n0000000000 65535 f \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n9999\n%%EOF"
            .to_vec(),
        [
            &b"%PDF-1.5\n1 0 obj\n"[..],
            &vec![b'['; 256],
            &vec![b']'; 256],
            &b"\nendobj\n%%EOF"[..],
        ]
        .concat(),
    ];

    // Corrupt Office ZIP with broken embedded PNG & JPEG
    cases.push(build_zip(&[
        (
            "[Content_Types].xml",
            b"<Types/>",
            CompressionMethod::Stored,
        ),
        (
            "word/document.xml",
            b"<not-valid-xml",
            CompressionMethod::Stored,
        ),
        (
            "word/media/broken.png",
            b"\x89PNG\r\n\x1a\nCORRUPT",
            CompressionMethod::Stored,
        ),
        (
            "word/media/broken.jpg",
            b"\xff\xd8\xff\xe0CORRUPT",
            CompressionMethod::Stored,
        ),
    ]));

    // Signed and encrypted PDFs
    cases.push(include_bytes!("fixtures/signed.pdf").to_vec());
    cases.push(include_bytes!("fixtures/signed_objstm.pdf").to_vec());
    cases.push(include_bytes!("fixtures/encrypted.pdf").to_vec());

    let modes = [Mode::Lossless, Mode::Lossy { quality: 60 }];
    for case in &cases {
        for mode in modes {
            check_no_panic_and_invariants(case, &bounded_options(mode), None);
        }
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn next_u8(&mut self) -> u8 {
        self.next_u64() as u8
    }
}

fn mutate(rng: &mut XorShift64, base: &[u8], other: &[u8]) -> Vec<u8> {
    let mut buf = base.to_vec();
    let ops = 1 + rng.next_usize(4);
    for _ in 0..ops {
        if buf.is_empty() {
            buf.push(rng.next_u8());
            continue;
        }
        match rng.next_usize(6) {
            // Single bit flip
            0 => {
                let idx = rng.next_usize(buf.len());
                buf[idx] ^= 1 << (rng.next_usize(8));
            }
            // Byte overwrite
            1 => {
                let idx = rng.next_usize(buf.len());
                buf[idx] = rng.next_u8();
            }
            // Overwrite short span with edge values (0x00, 0xFF, or random)
            2 => {
                let idx = rng.next_usize(buf.len());
                let span = (1 + rng.next_usize(8)).min(buf.len() - idx);
                let fill = match rng.next_usize(3) {
                    0 => 0x00,
                    1 => 0xFF,
                    _ => rng.next_u8(),
                };
                for b in &mut buf[idx..idx + span] {
                    *b = fill;
                }
            }
            // Truncate
            3 => {
                let new_len = rng.next_usize(buf.len());
                buf.truncate(new_len);
            }
            // Delete a small slice
            4 => {
                let start = rng.next_usize(buf.len());
                let del = (1 + rng.next_usize(16)).min(buf.len() - start);
                buf.drain(start..start + del);
            }
            // Splice chunk from another fixture
            _ => {
                if !other.is_empty() && buf.len() < 128 * 1024 {
                    let src_start = rng.next_usize(other.len());
                    let src_len = (1 + rng.next_usize(32)).min(other.len() - src_start);
                    let dst = rng.next_usize(buf.len() + 1);
                    buf.splice(
                        dst..dst,
                        other[src_start..src_start + src_len].iter().copied(),
                    );
                }
            }
        }
    }
    buf
}

#[test]
fn fuzz_parsers_deterministic() {
    let corpus: Vec<Vec<u8>> = all_real_world_fixtures()
        .into_iter()
        .map(|(_, _, b)| b)
        .collect();
    let prefixes: &[&[u8]] = &[
        b"",
        b"\x89PNG\r\n\x1a\n",
        b"\xff\xd8\xff",
        b"RIFF\x00\x00\x00\x00WEBP",
        b"%PDF-1.7\n",
        b"PK\x03\x04",
    ];

    let mut rng = XorShift64(0x5EED_F11E_C00C_1000);

    // 450 deterministic mutations across all 7 format fixtures
    for i in 0..450 {
        let base = &corpus[i % corpus.len()];
        let other = &corpus[rng.next_usize(corpus.len())];
        let mutated = mutate(&mut rng, base, other);
        let mode = if i % 2 == 0 {
            Mode::Lossless
        } else {
            let quality = 1 + (rng.next_usize(100) as u8);
            Mode::Lossy { quality }
        };
        check_no_panic_and_invariants(&mutated, &bounded_options(mode), None);
    }

    // 100 random byte slices with and without format magic prefixes
    for i in 0..100 {
        let prefix = prefixes[i % prefixes.len()];
        let tail_len = rng.next_usize(256);
        let mut data = Vec::with_capacity(prefix.len() + tail_len);
        data.extend_from_slice(prefix);
        for _ in 0..tail_len {
            data.push(rng.next_u8());
        }
        let mode = if i % 2 == 0 {
            Mode::Lossless
        } else {
            Mode::Lossy { quality: 60 }
        };
        check_no_panic_and_invariants(&data, &bounded_options(mode), None);
    }
}
