#![no_main]

use filecompact::{Mode, Options, compress};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }

    // Use the first byte to select lossless vs lossy mode and quality.
    let selector = data[0];
    let payload = &data[1..];
    let mode = if selector & 1 == 0 {
        Mode::Lossless
    } else {
        let quality = (selector >> 1).clamp(1, 100);
        Mode::Lossy { quality }
    };

    let options = Options {
        mode,
        max_input_bytes: 1024 * 1024,
        max_decompressed_bytes: 16 * 1024 * 1024,
        max_width: 4096,
        max_height: 4096,
        max_pixels: 4_000_000,
    };

    if let Ok(out) = compress(payload, &options) {
        assert!(out.data.len() <= payload.len());
        assert_eq!(out.compressed_size, out.data.len());
        assert_eq!(out.original_size, payload.len());
        assert_eq!(out.changed, out.compressed_size < out.original_size);
    }
});
