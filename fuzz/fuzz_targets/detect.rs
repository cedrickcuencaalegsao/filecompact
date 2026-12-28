#![no_main]

use filecompact::{Mode, Options, compress};
use libfuzzer_sys::fuzz_target;

// Exercises format detection, header/dimension parsing, and security checks
// across arbitrary inputs and known magic prefixes.
const PREFIXES: &[&[u8]] = &[
    b"",
    b"\x89PNG\r\n\x1a\n",
    b"\xff\xd8\xff",
    b"RIFF\x00\x00\x00\x00WEBP",
    b"%PDF-1.7\n",
    b"PK\x03\x04",
];

fuzz_target!(|data: &[u8]| {
    let options = Options {
        mode: Mode::Lossless,
        max_input_bytes: 256 * 1024,
        max_decompressed_bytes: 4 * 1024 * 1024,
        max_width: 2048,
        max_height: 2048,
        max_pixels: 1_000_000,
    };

    let _ = compress(data, &options);

    if let Some((&first, rest)) = data.split_first() {
        let prefix = PREFIXES[(first as usize) % PREFIXES.len()];
        if !prefix.is_empty() {
            let mut combined = Vec::with_capacity(prefix.len() + rest.len());
            combined.extend_from_slice(prefix);
            combined.extend_from_slice(rest);
            if let Ok(out) = compress(&combined, &options) {
                assert!(out.data.len() <= combined.len());
                assert_eq!(out.compressed_size, out.data.len());
            }
        }
    }
});
