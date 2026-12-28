# filecompact

Make images and documents smaller without changing their format.

> **Status: in design.** Nothing is implemented or published yet. This README describes the intended behavior of version 0.1.

## Goals

- A `.png` stays a `.png`, and a `.docx` stays a `.docx`.
- The output is never larger than the input.
- Lossless by default. Lossy compression is opt-in.

## Planned formats

| Format           | Lossless (default)                      | Lossy (opt-in)                  |
| ---------------- | --------------------------------------- | ------------------------------- |
| PNG              | Optimize encoding                       | Reduce colors                   |
| JPEG             | Optimize without re-encoding pixels     | Lower quality                   |
| WebP             | Re-encode lossless files                | Lower quality                   |
| PDF              | Recompress streams, drop unused objects | Also downsample embedded images |
| DOCX, XLSX, PPTX | Re-zip and optimize embedded images     | Also lower image quality        |

## Planned usage

```rust
use filecompact::{compress, Mode, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::fs::read("report.pdf")?;

    let output = compress(&input, &Options::default())?;
    // For smaller files with some quality loss:
    // Options { mode: Mode::Lossy { quality: 75 }, ..Default::default() }

    std::fs::write("report.min.pdf", &output.data)?;
    println!("{} -> {} bytes", input.len(), output.data.len());
    Ok(())
}
```

## Cargo features

| Feature  | Enables                                      |
| -------- | -------------------------------------------- |
| `png`    | PNG                                          |
| `jpeg`   | JPEG                                         |
| `webp`   | WebP                                         |
| `pdf`    | PDF, including `png` and `jpeg`              |
| `office` | DOCX, XLSX, PPTX, including `png` and `jpeg` |

All features are enabled by default.

## Limitations

- Files that are already well compressed may not shrink. They are returned unchanged.
- Signed and encrypted PDFs are rejected, because rewriting them can break them.
- Images in unsupported encodings inside documents are left as they are.
- Inputs over the configured size limit are rejected to protect against decompression bombs.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
