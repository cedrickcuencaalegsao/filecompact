# filecompact

Make images and documents smaller without changing their format.

## Goals

- A `.png` stays a `.png`, and a `.docx` stays a `.docx`.
- The output is never larger than the input.
- Lossless by default. Lossy compression is opt-in.
- Enforces input size, decompressed size, and image dimension limits.
- Signed and encrypted documents are rejected instead of broken.

## Supported formats

| Format           | Lossless (default)                      | Lossy (opt-in)                                  |
| ---------------- | --------------------------------------- | ----------------------------------------------- |
| PNG              | Optimize encoding (`oxipng`)            | Palette color reduction + lossless optimization |
| JPEG             | Optimize entropy coding                 | Re-encode at lower quality, keeping EXIF & ICC  |
| WebP             | Re-encode lossless WebP                 | Lower quality, keeping ICC, EXIF & XMP          |
| PDF              | Recompress streams, drop unused objects | Also downsample supported embedded images       |
| DOCX, XLSX, PPTX | Safely re-zip and optimize PNG/JPEG     | Also lower embedded PNG/JPEG quality            |

## Usage

Add `filecompact` to your `Cargo.toml`:

```toml
[dependencies]
filecompact = "1.0"
```

Compress any supported file from its bytes (format is detected from contents, not file extension):

```rust
use filecompact::{compress, Mode, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::fs::read("report.pdf")?;

    // Lossless by default:
    let output = compress(&input, &Options::default())?;

    // For smaller files with some quality loss:
    let lossy = Options {
        mode: Mode::Lossy { quality: 75 },
        ..Options::default()
    };
    let _smaller = compress(&input, &lossy)?;

    std::fs::write("report.min.pdf", &output.data)?;
    println!(
        "{}: {} -> {} bytes (changed: {})",
        output.format, output.original_size, output.compressed_size, output.changed
    );
    Ok(())
}
```

### Examples

- `cargo run --example shrink -- path/to/file.png [output.png]` — lossless compression for any supported format.
- `cargo run --example lossy -- path/to/photo.jpg [quality] [output.jpg]` — opt-in lossy compression with custom size and dimension limits.

## Cargo features

| Feature  | Enables                                      |
| -------- | -------------------------------------------- |
| `png`    | PNG                                          |
| `jpeg`   | JPEG                                         |
| `webp`   | WebP                                         |
| `pdf`    | PDF, including `png` and `jpeg`              |
| `office` | DOCX, XLSX, PPTX, including `png` and `jpeg` |

All features are enabled by default. To pick specific formats:

```toml
[dependencies]
filecompact = { version = "1.0", default-features = false, features = ["png", "jpeg"] }
```

## Safety & limitations

- Files that are already well compressed may not shrink; they are returned unchanged with `output.changed == false`.
- Signed and encrypted PDFs and Office documents are rejected with `Error::SignedOrEncryptedDocument`.
- Images in unsupported encodings or with masks inside documents are left untouched rather than corrupted.
- Inputs over `max_input_bytes` (default 20 MiB), `max_decompressed_bytes` (default 512 MiB), or image dimension/pixel limits are rejected to guard against decompression bombs.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
