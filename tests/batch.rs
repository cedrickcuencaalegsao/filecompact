//! Integration tests for the batch API.

use std::io::Write;

use filecompact::{Error, Format, MAX_BATCH_WORKERS, Mode, Options, compress, compress_batch};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/{name}")).expect("fixture")
}

/// Builds a small Office document (DOCX, XLSX or PPTX) with an embedded PNG.
fn office(main_part: &str, content_type: &str) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let types = format!(
        "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/{main_part}\" ContentType=\"{content_type}\"/></Types>"
    );
    for (name, data) in [
        ("[Content_Types].xml", types.as_bytes()),
        (
            main_part,
            &b"<root>batch batch batch batch batch</root>"[..],
        ),
        (
            "media/image1.png",
            &include_bytes!("fixtures/photo.png")[..],
        ),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn mixed_inputs() -> Vec<Vec<u8>> {
    let mut inputs = vec![
        fixture("photo.png"),
        fixture("alpha.png"),
        fixture("photo.jpg"),
        fixture("meta.jpg"),
        fixture("lossless.webp"),
        fixture("lossy.webp"),
        fixture("plain.pdf"),
        fixture("unused.pdf"),
        fixture("signed.pdf"),
        fixture("encrypted.pdf"),
        b"not a supported file".to_vec(),
        Vec::new(),
    ];
    inputs.push(office(
        "word/document.xml",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    ));
    inputs.push(office(
        "xl/workbook.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
    ));
    inputs.push(office(
        "ppt/presentation.xml",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
    ));
    // Repeat so there is more work than workers.
    let copies = inputs.clone();
    inputs.extend(copies);
    inputs
}

fn modes() -> Vec<Mode> {
    vec![Mode::Lossless, Mode::Lossy { quality: 60 }]
}

#[test]
fn batch_matches_compress_for_each_item_in_order() {
    let inputs = mixed_inputs();
    for mode in modes() {
        let options = Options {
            mode,
            ..Options::default()
        };
        let expected: Vec<_> = inputs.iter().map(|i| compress(i, &options)).collect();
        for workers in [0, 1, 2, 3, 8, 64, usize::MAX] {
            let actual = compress_batch(&inputs, &options, workers);
            assert_eq!(actual.len(), inputs.len(), "workers {workers}");
            assert_eq!(actual, expected, "{mode:?}, workers {workers}");
        }
    }
}

#[test]
fn batch_accepts_slices_and_owned_inputs() {
    let owned = mixed_inputs();
    let slices: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
    let options = Options::default();
    assert_eq!(
        compress_batch(&slices, &options, 4),
        compress_batch(&owned, &options, 4)
    );
}

#[test]
fn one_failure_does_not_stop_the_rest() {
    let inputs = mixed_inputs();
    let options = Options::default();
    let results = compress_batch(&inputs, &options, 4);

    let failures = results.iter().filter(|r| r.is_err()).count();
    let successes = results.iter().filter(|r| r.is_ok()).count();
    assert!(failures >= 4, "expected the bad inputs to fail");
    let expected_successes = inputs
        .iter()
        .filter(|i| compress(i, &Options::default()).is_ok())
        .count();
    assert_eq!(successes, expected_successes, "good inputs still succeed");
    if cfg!(feature = "png") {
        assert!(successes >= 4, "good inputs after failures still succeed");
    }

    // Every item reports exactly what compress() reports for it.
    for (index, (input, result)) in inputs.iter().zip(&results).enumerate() {
        assert_eq!(*result, compress(input, &options), "item {index}");
    }
    assert_eq!(results[10], Err(Error::UnsupportedFormat));
}

#[test]
fn invalid_options_are_reported_for_every_item() {
    let inputs = mixed_inputs();
    let options = Options {
        mode: Mode::Lossy { quality: 0 },
        ..Options::default()
    };
    let results = compress_batch(&inputs, &options, 3);
    assert_eq!(results.len(), inputs.len());
    for result in results {
        assert!(matches!(result, Err(Error::InvalidOptions(_))));
    }
}

#[test]
fn successful_results_keep_format_and_are_never_larger() {
    let inputs = mixed_inputs();
    for mode in modes() {
        let options = Options {
            mode,
            ..Options::default()
        };
        for (input, result) in inputs.iter().zip(compress_batch(&inputs, &options, 4)) {
            if let Ok(output) = result {
                assert!(output.compressed_size <= output.original_size);
                assert_eq!(output.original_size, input.len());
                assert_eq!(output.data.len(), output.compressed_size);
                assert_eq!(
                    output.changed,
                    output.compressed_size < output.original_size
                );
                if !output.changed {
                    assert_eq!(&output.data, input, "unchanged output is the input");
                }
                let again = compress(&output.data, &options).unwrap();
                assert_eq!(again.format, output.format, "format preserved");
            }
        }
    }
}

#[test]
fn unchanged_files_are_reported_as_unchanged() {
    // Compress each fixture once, then feed the outputs back in: a second
    // pass cannot always shrink further, and those come back unchanged.
    let options = Options::default();
    let first: Vec<Vec<u8>> = mixed_inputs()
        .iter()
        .filter_map(|i| compress(i, &options).ok().map(|o| o.data))
        .collect();
    let results = compress_batch(&first, &options, 4);
    let mut unchanged = 0;
    for (input, result) in first.iter().zip(&results) {
        let output = result.as_ref().expect("already-compressed input succeeds");
        if !output.changed {
            unchanged += 1;
            assert_eq!(&output.data, input);
            assert_eq!(output.compressed_size, output.original_size);
        }
    }
    if !first.is_empty() {
        assert!(unchanged > 0, "expected at least one unchanged file");
    }
}

#[test]
fn mixed_formats_are_each_detected() {
    let inputs = vec![
        fixture("photo.png"),
        fixture("photo.jpg"),
        fixture("lossless.webp"),
        fixture("plain.pdf"),
    ];
    let results = compress_batch(&inputs, &Options::default(), 4);
    let formats: Vec<_> = results
        .iter()
        .map(|r| r.as_ref().ok().map(|o| o.format))
        .collect();
    let expected = [Format::Png, Format::Jpeg, Format::Webp, Format::Pdf];
    for (got, want) in formats.iter().zip(expected) {
        if let Some(got) = got {
            assert_eq!(*got, want);
        } else {
            // Only possible when that format's Cargo feature is disabled.
            assert!(!want.is_enabled());
        }
    }
}

#[test]
fn empty_batch_returns_empty_results() {
    let inputs: Vec<Vec<u8>> = Vec::new();
    assert!(compress_batch(&inputs, &Options::default(), 0).is_empty());
    assert!(compress_batch(&inputs, &Options::default(), 8).is_empty());
}

#[test]
fn worker_cap_is_documented_constant() {
    assert_eq!(MAX_BATCH_WORKERS, 256);
    let inputs = mixed_inputs();
    let options = Options::default();
    let expected: Vec<_> = inputs.iter().map(|i| compress(i, &options)).collect();
    assert_eq!(
        compress_batch(&inputs, &options, MAX_BATCH_WORKERS + 1000),
        expected
    );
}
