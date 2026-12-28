//! Opt-in lossy compression with custom size and image dimension limits.
//!
//! Run with:
//! `cargo run --example lossy -- path/to/photo.jpg [quality] [output.jpg]`

use std::path::{Path, PathBuf};

use filecompact::{Mode, Options, compress};

fn default_output_path(input: &Path, quality: u8) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    match input.extension().and_then(|e| e.to_str()) {
        Some(ext) => input.with_file_name(format!("{stem}.q{quality}.{ext}")),
        None => input.with_file_name(format!("{stem}.q{quality}")),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let input_path = PathBuf::from(
        args.next()
            .ok_or("usage: lossy <input-file> [quality 1..=100] [output-file]")?,
    );
    let quality: u8 = match args.next() {
        Some(raw) => raw.parse()?,
        None => 75,
    };
    let output_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| default_output_path(&input_path, quality));

    let options = Options {
        mode: Mode::Lossy { quality },
        max_input_bytes: 25 * 1024 * 1024,
        max_decompressed_bytes: 256 * 1024 * 1024,
        max_width: 16_384,
        max_height: 16_384,
        max_pixels: 50_000_000,
    };

    let input = std::fs::read(&input_path)?;
    let output = compress(&input, &options)?;
    std::fs::write(&output_path, &output.data)?;

    let saved = output.original_size - output.compressed_size;
    let pct = if output.original_size > 0 {
        (saved as f64 / output.original_size as f64) * 100.0
    } else {
        0.0
    };
    println!(
        "{} (q={}): {} -> {} bytes (saved {} bytes / {:.1}%, changed: {}) -> {}",
        output.format,
        quality,
        output.original_size,
        output.compressed_size,
        saved,
        pct,
        output.changed,
        output_path.display()
    );
    Ok(())
}
