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

## Command-line tool

The `filecompact` binary compresses one file and writes the result to a new file:

```sh
cargo install --path .          # or: cargo build --release
filecompact report.pdf          # writes report.min.pdf
filecompact photo.jpg out.jpg   # writes to a chosen path
filecompact photo.jpg --lossy --quality 60
```

```text
Usage: filecompact [OPTIONS] <INPUT> [OUTPUT]
```

| Option | Meaning |
| --- | --- |
| `-o, --output <PATH>` | Write the result to `PATH` (same as the second positional argument) |
| `--in-place` | Overwrite the input file with the result |
| `--force` | Replace an existing output file (never the input) |
| `--lossy` | Use lossy compression (quality 75 unless `--quality` is set) |
| `--quality <1-100>` | Lossy quality; implies `--lossy` |
| `--max-input-bytes <BYTES>` | Largest accepted input (default 20971520) |
| `--max-decompressed-bytes <BYTES>` | Largest accepted expanded size (default 536870912) |
| `--max-width <PIXELS>` | Largest accepted image width (default 32768) |
| `--max-height <PIXELS>` | Largest accepted image height (default 32768) |
| `--max-pixels <PIXELS>` | Largest accepted image area (default 100000000) |
| `-h, --help` | Print help |
| `-V, --version` | Print the version |

By default the result goes to a new file with `.min` inserted before the extension (`report.pdf` becomes `report.min.pdf`; a file without an extension gets `.min` added). The input is never overwritten unless `--in-place` is given, and an existing output file is never replaced unless `--force` is given. `--force` does not allow overwriting the input.

After writing, the tool prints the original size, the new size, and whether the file changed, for example:

```text
report.pdf: 120000 -> 90000 bytes (changed: true) -> report.min.pdf
```

If the file cannot be made smaller, the original bytes are written and `changed: false` is printed.

Exit codes: `0` on success, `1` if the file could not be read, compressed, or written, or writing was refused, and `2` for invalid command-line usage.

## Streaming API

`compress_stream` reads from any `std::io::Read` and writes to any `std::io::Write`, so the caller does not have to load the file into a `Vec` first:

```rust,no_run
use std::fs::File;
use std::io::BufWriter;

use filecompact::{StreamOutput, compress_stream, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = File::open("report.pdf")?;
    let output = BufWriter::new(File::create("report.min.pdf")?);
    let result: StreamOutput = compress_stream(input, output, &Options::default())?;
    println!(
        "{}: {} -> {} bytes (changed: {})",
        result.format, result.original_size, result.compressed_size, result.changed
    );
    Ok(())
}
```

It follows the same rules as `compress()`: the output keeps the input's format, is never larger than the input, and is lossless unless `Mode::Lossy` is set. For the same bytes and options it writes exactly what `compress()` returns. `StreamOutput` reports the format and sizes; the bytes themselves go to the writer.

**Buffering:** this is not incremental compression. Every supported format needs the whole file before it can be compressed, so the input is read in 64 KiB chunks and buffered, compressed with the same pipeline as `compress()`, and the result is written in 64 KiB chunks.

| Format           | Streaming behavior                  |
| ---------------- | ----------------------------------- |
| PNG              | Buffered: the whole file is needed  |
| JPEG             | Buffered: the whole file is needed  |
| WebP             | Buffered: the whole file is needed  |
| PDF              | Buffered: the whole file is needed  |
| DOCX, XLSX, PPTX | Buffered: the whole file is needed  |

Memory stays bounded by `max_input_bytes`: reading stops as soon as the input passes the limit, even if the reader never ends. The decompressed size and image dimension limits are enforced exactly as for `compress()`. Nothing is written if compression fails. Read and write failures are returned as `StreamError::Io`; every other failure is `StreamError::Compression` with the same `Error` that `compress()` would return.

## Batch API

`compress_batch` compresses many in-memory inputs in parallel and returns one result per input, in the same order:

```rust
use filecompact::{compress_batch, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let inputs: Vec<Vec<u8>> = ["a.png", "b.jpg", "c.pdf"]
        .iter()
        .map(std::fs::read)
        .collect::<Result<_, _>>()?;

    // Use up to 4 worker threads (the calling thread counts as one).
    let results = compress_batch(&inputs, &Options::default(), 4);

    for (name, result) in ["a.png", "b.jpg", "c.pdf"].iter().zip(&results) {
        match result {
            Ok(output) => {
                std::fs::write(format!("{name}.min"), &output.data)?;
                println!(
                    "{name}: {} -> {} bytes (changed: {})",
                    output.original_size, output.compressed_size, output.changed
                );
            }
            Err(err) => eprintln!("{name}: {err}"),
        }
    }
    Ok(())
}
```

Each input goes through the same pipeline as `compress()`, so each successful result keeps that input's format, is never larger than that input, and is lossless unless `Mode::Lossy` is set. For the same bytes and options, each result equals what `compress()` returns.

Every item gets its own result: `Ok(Output)` or the `Error` that `compress()` would return for that input. One file's failure never stops the others. An empty input list returns an empty list.

**Workers:** `workers` is the number of threads that share the work, counting the calling thread. `0` is treated as `1`, so the batch runs on the calling thread only. The count is also capped at the number of inputs and at `MAX_BATCH_WORKERS` (256), so a batch never starts an unbounded number of threads. Inputs are handed out to workers one at a time, so a slow file does not leave other workers idle. The call returns only after every worker has finished.

The batch API works on in-memory inputs (`&[u8]`, `Vec<u8>`, or anything else that implements `AsRef<[u8]> + Sync`). Reading and writing files stays with the caller. The command-line tool still compresses one file at a time.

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
