//! Integration tests for the streaming API.

use std::io::{self, Cursor, Read, Write};

use filecompact::{Error, Mode, Options, StreamError, compress, compress_stream};

const FIXTURES: &[&str] = &[
    "alpha.png",
    "photo.png",
    "meta.jpg",
    "photo.jpg",
    "lossless.webp",
    "lossy.webp",
    "plain.pdf",
    "unused.pdf",
    "raw_image.pdf",
    "jpeg_image.pdf",
    "indexed_image.pdf",
    "masked_image.pdf",
    "signed.pdf",
    "signed_objstm.pdf",
    "encrypted.pdf",
];

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/{name}")).expect("fixture")
}

/// A reader that returns at most `step` bytes per call and sometimes
/// reports an interruption, like a slow network stream.
struct ChoppyReader<'a> {
    data: &'a [u8],
    step: usize,
    calls: usize,
    read_total: usize,
}

impl Read for ChoppyReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls % 3 == 0 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = self.step.min(buf.len()).min(self.data.len());
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        self.read_total += n;
        Ok(n)
    }
}

/// A writer that accepts at most `step` bytes per call.
struct ChoppyWriter {
    data: Vec<u8>,
    step: usize,
    flushes: usize,
}

impl Write for ChoppyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.step.min(buf.len());
        self.data.extend_from_slice(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

fn office_docx() -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut buf = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut buf);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [
        (
            "[Content_Types].xml",
            &b"<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"png\" ContentType=\"image/png\"/></Types>"[..],
        ),
        ("word/document.xml", &b"<?xml version=\"1.0\"?><root>streaming</root>"[..]),
        ("word/media/image1.png", &include_bytes!("fixtures/photo.png")[..]),
        ("word/media/image2.jpeg", &include_bytes!("fixtures/photo.jpg")[..]),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    buf.into_inner()
}

fn modes() -> Vec<Mode> {
    vec![
        Mode::Lossless,
        Mode::Lossy { quality: 60 },
        Mode::Lossy { quality: 90 },
    ]
}

/// Checks that streaming gives the same result as `compress()`, or the same error.
fn assert_same(name: &str, input: &[u8], options: &Options) {
    let expected = compress(input, options);
    let mut out = Vec::new();
    let actual = compress_stream(Cursor::new(input), &mut out, options);
    match (expected, actual) {
        (Ok(expected), Ok(actual)) => {
            assert_eq!(out, expected.data, "{name}: bytes differ");
            assert_eq!(actual.format, expected.format, "{name}: format");
            assert_eq!(actual.original_size, expected.original_size, "{name}");
            assert_eq!(actual.compressed_size, expected.compressed_size, "{name}");
            assert_eq!(actual.changed, expected.changed, "{name}");
            assert!(actual.compressed_size <= actual.original_size, "{name}");
            assert_eq!(out.len(), actual.compressed_size, "{name}");
        }
        (Err(expected), Err(StreamError::Compression(actual))) => {
            assert_eq!(actual, expected, "{name}: error differs");
            assert!(out.is_empty(), "{name}: wrote output on error");
        }
        (expected, actual) => panic!("{name}: compress {expected:?}, stream {actual:?}"),
    }
}

#[test]
fn streaming_matches_compress_for_every_fixture_and_mode() {
    for name in FIXTURES {
        let input = fixture(name);
        for mode in modes() {
            let options = Options {
                mode,
                ..Options::default()
            };
            assert_same(&format!("{name} {mode:?}"), &input, &options);
        }
    }
}

#[test]
fn streaming_matches_compress_for_office_documents() {
    let input = office_docx();
    for mode in modes() {
        let options = Options {
            mode,
            ..Options::default()
        };
        assert_same(&format!("docx {mode:?}"), &input, &options);
    }
}

#[test]
fn streaming_matches_compress_for_unsupported_and_empty_input() {
    for input in [&b""[..], &b"not a supported file"[..], &b"%PDF"[..]] {
        assert_same("unsupported", input, &Options::default());
    }
}

#[test]
fn streaming_reads_and_writes_in_small_pieces() {
    for name in ["photo.png", "photo.jpg", "lossless.webp", "plain.pdf"] {
        let input = fixture(name);
        // With the format's feature disabled, both calls report the same error.
        let Ok(expected) = compress(&input, &Options::default()) else {
            assert_same(name, &input, &Options::default());
            continue;
        };
        let mut reader = ChoppyReader {
            data: &input,
            step: 7,
            calls: 0,
            read_total: 0,
        };
        let mut writer = ChoppyWriter {
            data: Vec::new(),
            step: 5,
            flushes: 0,
        };
        let result = compress_stream(&mut reader, &mut writer, &Options::default()).unwrap();
        assert_eq!(reader.read_total, input.len(), "{name}");
        assert_eq!(writer.data, expected.data, "{name}");
        assert_eq!(result.compressed_size, expected.compressed_size, "{name}");
        assert_eq!(writer.flushes, 1, "{name}");
    }
}

#[test]
fn streaming_enforces_input_limit_while_reading() {
    let input = fixture("photo.png");
    let options = Options {
        max_input_bytes: 1000,
        ..Options::default()
    };
    let mut reader = ChoppyReader {
        data: &input,
        step: 64,
        calls: 0,
        read_total: 0,
    };
    let mut out = Vec::new();
    let err = compress_stream(&mut reader, &mut out, &options).unwrap_err();
    match err {
        StreamError::Compression(Error::InputTooLarge { size, limit }) => {
            assert_eq!(limit, 1000);
            assert!(size > 1000);
        }
        other => panic!("expected InputTooLarge, got {other:?}"),
    }
    // Reading stopped just past the limit instead of consuming the whole file.
    assert!(reader.read_total <= 1000 + 64, "read {}", reader.read_total);
    assert!(out.is_empty());

    // Exactly at the limit is accepted, and matches compress().
    let exact = Options {
        max_input_bytes: input.len() as u64,
        ..Options::default()
    };
    assert_same("exact limit", &input, &exact);
    let under = Options {
        max_input_bytes: input.len() as u64 - 1,
        ..Options::default()
    };
    let mut out = Vec::new();
    assert!(matches!(
        compress_stream(input.as_slice(), &mut out, &under),
        Err(StreamError::Compression(Error::InputTooLarge { .. }))
    ));
}

#[test]
fn streaming_stops_reading_an_endless_reader() {
    struct Endless(usize);
    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0 += buf.len();
            buf.fill(0);
            Ok(buf.len())
        }
    }
    let options = Options {
        max_input_bytes: 100_000,
        ..Options::default()
    };
    let mut reader = Endless(0);
    let err = compress_stream(&mut reader, Vec::new(), &options).unwrap_err();
    assert!(matches!(
        err,
        StreamError::Compression(Error::InputTooLarge { .. })
    ));
    assert!(reader.0 <= 100_000 + 1, "read {}", reader.0);
}

#[test]
fn streaming_enforces_decompressed_size_and_dimension_limits() {
    let png = fixture("photo.png");
    let pdf = fixture("raw_image.pdf");
    let docx = office_docx();
    let cases = [
        Options {
            max_decompressed_bytes: 1000,
            ..Options::default()
        },
        Options {
            max_width: 1,
            ..Options::default()
        },
        Options {
            max_height: 1,
            ..Options::default()
        },
        Options {
            max_pixels: 1,
            ..Options::default()
        },
    ];
    for (i, options) in cases.iter().enumerate() {
        for (name, input) in [("png", &png), ("pdf", &pdf), ("docx", &docx)] {
            let expected = compress(input, options);
            assert!(expected.is_err(), "{name} case {i} should be rejected");
            assert_same(&format!("{name} case {i}"), input, options);
        }
    }
}

#[test]
fn streaming_rejects_invalid_options_before_reading() {
    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            panic!("must not read with invalid options");
        }
    }
    let options = Options {
        mode: Mode::Lossy { quality: 0 },
        ..Options::default()
    };
    assert!(matches!(
        compress_stream(NeverRead, Vec::new(), &options),
        Err(StreamError::Compression(Error::InvalidOptions(_)))
    ));
}

#[test]
fn streaming_reports_io_errors() {
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }
    let err = compress_stream(FailingReader, Vec::new(), &Options::default()).unwrap_err();
    assert!(matches!(&err, StreamError::Io(e) if e.to_string() == "read failed"));
    assert!(std::error::Error::source(&err).is_some());

    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("write failed"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let input = fixture("photo.png");
    let err = compress_stream(input.as_slice(), FailingWriter, &Options::default()).unwrap_err();
    if compress(&input, &Options::default()).is_ok() {
        assert!(matches!(err, StreamError::Io(_)), "{err:?}");
    } else {
        // Compression fails before anything is written.
        assert!(matches!(err, StreamError::Compression(_)), "{err:?}");
    }
}
