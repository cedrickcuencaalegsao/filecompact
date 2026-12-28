//! Lossless compression for any supported image or document.
//!
//! Run with:
//! `cargo run --example shrink -- path/to/input.png [path/to/output.png]`

use std::path::{Path, PathBuf};

use filecompact::{Options, compress};

fn default_output_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    match input.extension().and_then(|e| e.to_str()) {
        Some(ext) => input.with_file_name(format!("{stem}.min.{ext}")),
        None => input.with_file_name(format!("{stem}.min")),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let input_path = PathBuf::from(
        args.next()
            .ok_or("usage: shrink <input-file> [output-file]")?,
    );
    let output_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| default_output_path(&input_path));

    let input = std::fs::read(&input_path)?;
    let output = compress(&input, &Options::default())?;
    std::fs::write(&output_path, &output.data)?;

    let saved = output.original_size - output.compressed_size;
    let pct = if output.original_size > 0 {
        (saved as f64 / output.original_size as f64) * 100.0
    } else {
        0.0
    };
    println!(
        "{}: {} -> {} bytes (saved {} bytes / {:.1}%, changed: {}) -> {}",
        output.format,
        output.original_size,
        output.compressed_size,
        saved,
        pct,
        output.changed,
        output_path.display()
    );
    Ok(())
}
