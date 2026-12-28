# filecompact Architecture

`filecompact` follows Domain-Driven Design (DDD) with ports and adapters. This document describes the target structure.

## Domain

The core problem: **make a file smaller while keeping its format and usability.**

### Ubiquitous language

| Term               | Meaning                                   |
| ------------------ | ----------------------------------------- |
| Source file        | The bytes given to the library            |
| Format             | The file type, detected from its contents |
| Compression policy | Lossless or lossy, plus size limits       |
| Compressor         | Something that can shrink one format      |
| Compression result | The output bytes and whether they changed |

### Business rules

1. The output keeps the input's format.
2. The output is never larger than the input.
3. Lossless is the default.
4. Inputs over the size limit are rejected.
5. Signed or encrypted documents are not rewritten.

## Layers

```
public API (lib.rs)
      |
      v
application ----> domain
                    ^
                    |
infrastructure -----+
```

| Layer          | Responsibility                               | May depend on         |
| -------------- | -------------------------------------------- | --------------------- |
| Domain         | Rules, types and ports                       | Standard library only |
| Application    | The "compress a file" use case               | Domain                |
| Infrastructure | Format detection and third-party libraries   | Domain                |
| Public API     | Connects the layers and exposes `compress()` | All layers            |

## Folder structure

```
src/
  lib.rs                      # public API and wiring
  domain/
    mod.rs
    format.rs                 # Format
    source_file.rs            # SourceFile
    policy.rs                 # CompressionPolicy, Mode
    result.rs                 # CompressionResult
    error.rs                  # DomainError
    ports.rs                  # Compressor, FormatDetector
  application/
    mod.rs
    compress_file.rs          # CompressFile use case
  infrastructure/
    mod.rs
    detection.rs              # magic byte detection
    image/
      png.rs                  # oxipng adapter
      jpeg.rs
      webp.rs
    document/
      office.rs
      pdf.rs
```

## Ports

The domain defines what it needs, and infrastructure implements it.

```rust
pub trait FormatDetector {
    fn detect(&self, bytes: &[u8]) -> Option<Format>;
}

pub trait Compressor {
    fn supports(&self, format: Format) -> bool;

    fn compress(
        &self,
        file: &SourceFile,
        policy: &CompressionPolicy,
    ) -> Result<Vec<u8>, DomainError>;
}
```

## Compression flow

1. The public API builds a `CompressionPolicy` from the caller's `Options`.
2. `CompressFile` checks the size limit.
3. The detector identifies the format.
4. The use case selects a compressor that supports it.
5. The compressor returns candidate bytes.
6. The domain keeps the candidate only if it is smaller.
7. The public API returns the result as `Output`.

Rules such as "never larger" live in the domain, so individual adapters cannot skip them.

## Errors

Adapters convert third-party errors into `DomainError`. The public API exposes its own `Error` type, so no dependency's types leak to users.

## Documents containing images

Office and PDF adapters receive image compressors through their constructors, using the `Compressor` port. They do not call `oxipng` or other image libraries directly.

## Adding a format

1. Add a variant to `Format`.
2. Teach the detector to recognize it.
3. Implement `Compressor` in `infrastructure/`.
4. Register it in `lib.rs`.
5. Add tests and a Cargo feature.

## Design decisions

- **One crate:** simpler to publish and maintain. Rust does not enforce layer boundaries between modules, so check them in code review.
- **Private layers:** only the public API is exported, so internals can change without breaking users.
- **No repositories or domain events:** the library stores nothing and processes one file per call.
